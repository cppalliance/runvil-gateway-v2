//! Finding an up-to-date `runvil-gateway` executable.
//!
//! Test-runner executable paths are used when supplied. Otherwise, the
//! first time a test process asks, the test support builds
//! the executable (the `dev` profile, the one with debug assertions) and
//! takes its path from Cargo's own report, so the executable is never stale
//! or missing and no folder layout is guessed, whether the tests run under
//! `cargo nextest` or `cargo test`. Cargo does nothing when it is already up
//! to date. Then it checks the executable has the test safeguard:
//! started with a home folder outside the temporary folder, it must refuse
//! with a `test safeguard` message. An executable without it is never used.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::Duration;

use crate::HarnessError;
use crate::launch::{Finished, run_program};

/// How long the safeguard probe may run before it is stopped and the
/// executable rejected: short, so a broken safeguard has little time.
const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

/// The workspace root, two folders above this crate.
fn workspace_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .ancestors()
        .nth(2)
        .map_or_else(|| manifest.to_path_buf(), Path::to_path_buf)
}

/// The text of the JSON string field `field` in a one-line Cargo message,
/// with its escapes worked out; `None` when it is missing or not a string.
fn json_string(message: &str, field: &str) -> Option<String> {
    let key = format!("\"{field}\":\"");
    let start = message.find(&key)? + key.len();
    let mut text = String::new();
    let mut chars = message[start..].chars();
    loop {
        match chars.next()? {
            '"' => return Some(text),
            '\\' => text.push(match chars.next()? {
                'n' => '\n',
                't' => '\t',
                'r' => '\r',
                'b' => '\u{8}',
                'f' => '\u{c}',
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    u32::from_str_radix(&hex, 16)
                        .ok()
                        .and_then(char::from_u32)
                        .unwrap_or('\u{fffd}')
                }
                other => other,
            }),
            c => text.push(c),
        }
    }
}

/// The path in a Cargo JSON message's `"executable":"..."` field, if any.
#[cfg(test)]
fn executable_in(message: &str) -> Option<PathBuf> {
    json_string(message, "executable").map(PathBuf::from)
}

/// The message for a failed build: the compiler's messages (from Cargo's
/// JSON report on standard output), then Cargo's own standard error.
fn build_failure(bin: &str, stdout: &str, stderr: &str) -> String {
    let compiler: Vec<String> = stdout
        .lines()
        .filter(|line| line.contains("\"reason\":\"compiler-message\""))
        .filter_map(|line| json_string(line, "rendered"))
        .collect();
    format!(
        "cargo build of {bin} failed:\n{}{}",
        compiler.concat(),
        stderr.trim()
    )
}

/// Accepts only an existing absolute path advertised by the test runner.
fn runner_executable(path: OsString, bin: &str) -> Result<PathBuf, HarnessError> {
    let path = PathBuf::from(path);
    if path.is_absolute() && path.is_file() {
        Ok(path)
    } else {
        Err(HarnessError::Executable(format!(
            "test runner reported {bin} at {}; required an existing absolute executable path",
            path.display()
        )))
    }
}

/// Selects only the requested binary from a workspace build's artifacts.
fn binary_artifact(message: &str, bin: &str) -> Option<PathBuf> {
    let value: serde_json::Value = serde_json::from_str(message).ok()?;
    if value["reason"] != "compiler-artifact"
        || value["target"]["name"] != bin
        || !value["target"]["kind"]
            .as_array()?
            .iter()
            .any(|kind| kind == "bin")
        || value["profile"]["test"] != false
    {
        return None;
    }
    value["executable"].as_str().map(PathBuf::from)
}

/// Uses the runner's built binary when available. Under nextest, fallback
/// compilation uses its whole-workspace test feature selection, so parallel
/// test processes do not alternate incompatible dependency feature sets.
fn build(package: &str, bin: &str) -> Result<PathBuf, HarnessError> {
    for prefix in ["NEXTEST_BIN_EXE_", "CARGO_BIN_EXE_"] {
        if let Some(path) = std::env::var_os(format!("{prefix}{bin}")) {
            return runner_executable(path, bin);
        }
    }
    let mut command = Command::new(env!("CARGO"));
    if std::env::var_os("NEXTEST").is_some() {
        command.args([
            "test",
            "--no-run",
            "--locked",
            "--workspace",
            "--all-features",
        ]);
    } else {
        command.args(["build", "--locked", "--package", package, "--bin", bin]);
    }
    let output = command
        .args(["--quiet", "--message-format", "json"])
        .current_dir(workspace_root())
        .stdin(Stdio::null())
        .output()
        .map_err(|error| HarnessError::Executable(format!("cannot run cargo build: {error}")))?;
    if !output.status.success() {
        return Err(HarnessError::Executable(build_failure(
            bin,
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        )));
    }
    let messages = String::from_utf8_lossy(&output.stdout);
    match messages
        .lines()
        .filter_map(|line| binary_artifact(line, bin))
        .next_back()
    {
        Some(path) => runner_executable(path.into_os_string(), bin),
        None => Err(HarnessError::Executable(format!(
            "cargo build did not report where {bin} is"
        ))),
    }
}

/// Starts `exe` with its home in the build's own `tmp` folder (beside the
/// profile folder), which is outside the computer's temporary folder but
/// harmless, and expects the safeguard to refuse.
fn probe(exe: &Path) -> Result<(), HarnessError> {
    let target_dir = exe.ancestors().nth(2).unwrap_or(exe);
    let home = target_dir
        .join("tmp")
        .join("gateway-conformance-probe")
        .join("home");
    let temp = std::env::temp_dir();
    let mut command = Command::new(exe);
    command.env_clear();
    for name in ["SystemRoot", "SystemDrive", "windir"] {
        if let Some(value) = std::env::var_os(name) {
            command.env(name, value);
        }
    }
    for name in ["USERPROFILE", "HOME"] {
        command.env(name, &home);
    }
    for name in ["TMP", "TEMP", "TMPDIR"] {
        command.env(name, &temp);
    }
    let Finished { status, stderr, .. } = run_program(command, PROBE_TIMEOUT)?;
    if !status.success() && stderr.starts_with("test safeguard") {
        return Ok(());
    }
    Err(HarnessError::Executable(format!(
        "{} started with its home at {}, outside the temporary folder {}, without the test safeguard refusing ({status}); it must be a test build (with debug assertions), so it is not used",
        exe.display(),
        home.display(),
        temp.display()
    )))
}

/// The up-to-date `runvil-gateway` executable, built and checked once per
/// test process.
///
/// # Errors
///
/// When it cannot be built, or has no test safeguard.
pub fn gateway_exe() -> Result<PathBuf, HarnessError> {
    static FOUND: OnceLock<Result<PathBuf, String>> = OnceLock::new();
    FOUND
        .get_or_init(|| {
            let found =
                build("gateway", "runvil-gateway").and_then(|exe| probe(&exe).map(|()| exe));
            found.map_err(|error| error.to_string())
        })
        .clone()
        .map_err(HarnessError::Executable)
}

/// The up-to-date fake program `bin` of `gateway-fakes` (`fake-github`,
/// `fake-llama-server`), built once per test process.
///
/// # Errors
///
/// When it cannot be built.
pub fn fake_exe(bin: &str) -> Result<PathBuf, HarnessError> {
    static FOUND: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());
    let mut found = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, exe)) = found.iter().find(|(name, _)| name == bin) {
        return Ok(exe.clone());
    }
    let exe = build("gateway-fakes", bin)?;
    found.push((bin.to_owned(), exe.clone()));
    Ok(exe)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::{binary_artifact, build_failure, executable_in, runner_executable};

    #[test]
    fn workspace_artifacts_select_only_the_requested_non_test_binary() {
        let mut artifact = serde_json::json!({
            "reason": "compiler-artifact", "target": {"name": "runvil-gateway", "kind": ["bin"]},
            "profile": {"test": false}, "executable": "/build/runvil-gateway"
        });
        assert_eq!(
            binary_artifact(&artifact.to_string(), "runvil-gateway"),
            Some(PathBuf::from("/build/runvil-gateway"))
        );
        assert!(binary_artifact(&artifact.to_string(), "fake-hf").is_none());
        artifact["profile"]["test"] = serde_json::json!(true);
        assert!(binary_artifact(&artifact.to_string(), "runvil-gateway").is_none());
        assert!(binary_artifact("not JSON", "runvil-gateway").is_none());
    }

    #[test]
    fn runner_paths_must_be_absolute_files() {
        let executable = std::env::current_exe().unwrap();
        assert_eq!(
            runner_executable(executable.clone().into_os_string(), "test").unwrap(),
            executable
        );
        assert!(runner_executable("relative-binary".into(), "test").is_err());
        assert!(runner_executable(std::env::temp_dir().into_os_string(), "test").is_err());
    }

    #[test]
    fn executable_paths_are_read_from_cargo_messages() {
        let message =
            r#"{"reason":"compiler-artifact","executable":"C:\\a \"b\"\\c.exe","fresh":true}"#;
        assert_eq!(
            executable_in(message),
            Some(PathBuf::from(r#"C:\a "b"\c.exe"#))
        );
        assert_eq!(executable_in(r#"{"executable":null}"#), None);
        assert_eq!(
            executable_in(r#"{"executable":"\u00e9"}"#),
            Some(PathBuf::from("\u{e9}"))
        );
    }

    #[test]
    fn failure_messages_include_the_compiler_output() {
        let stdout = concat!(
            r#"{"reason":"compiler-artifact","executable":null}"#,
            "\n",
            r#"{"reason":"compiler-message","message":{"rendered":"error[E0425]: cannot find value `x`\n --> src\\main.rs:3:5\n","level":"error"}}"#,
            "\n",
            r#"{"reason":"build-finished","success":false}"#,
        );
        let text = build_failure(
            "runvil-gateway",
            stdout,
            "error: could not compile `gateway`",
        );
        assert!(
            text.contains("error[E0425]: cannot find value `x`\n --> src\\main.rs:3:5"),
            "{text}"
        );
        assert!(text.contains("could not compile `gateway`"), "{text}");
    }
}
