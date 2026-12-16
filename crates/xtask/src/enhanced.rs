//! Runs the focused enhanced checks through their Python entry point.

use std::ffi::OsString;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

/// Finds Python and preserves the check runner's success or failure.
pub(crate) fn run(root: &Path, arguments: impl Iterator<Item = OsString>) -> ExitCode {
    let mut arguments: Vec<_> = arguments.collect();
    if arguments.is_empty() {
        arguments.push(OsString::from("--all"));
    }
    let candidates: &[(&str, &[&str])] = if cfg!(windows) {
        &[("py", &["-3"]), ("python", &[]), ("python3", &[])]
    } else {
        &[("python3", &[]), ("python", &[])]
    };
    for (program, prefix) in candidates {
        let found = Command::new(program)
            .args(*prefix)
            .args(["-c", "import sys; sys.exit(sys.version_info < (3, 9))"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        if found {
            return match Command::new(program)
                .args(*prefix)
                .arg(root.join("crates/gateway/check-robustness.py"))
                .args(arguments)
                .status()
            {
                Ok(status) => {
                    if status.success() {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::from(
                            status
                                .code()
                                .and_then(|code| u8::try_from(code).ok())
                                .unwrap_or(1),
                        )
                    }
                }
                Err(error) => {
                    eprintln!("enhanced checks could not start: {error}");
                    ExitCode::FAILURE
                }
            };
        }
    }
    eprintln!(
        "enhanced checks require Python 3.9 or later; no compatible Python was found on PATH. Install Python 3, then retry `cargo xtask test-enhanced`."
    );
    ExitCode::FAILURE
}
