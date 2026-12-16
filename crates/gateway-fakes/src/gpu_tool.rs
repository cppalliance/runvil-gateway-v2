//! The fake graphics tool (`fake-gpu-tool`): a stand-in for `nvidia-smi`,
//! `hipinfo` and `rocminfo`, so no real graphics tool
//! ever runs in a test.
//!
//! A test copies the built program into a test folder under the tool's
//! name ([`install`]: `nvidia-smi.exe`, `hipinfo.exe`) and writes beside it
//! `<name>.json` ([`ToolConfig`]; `<name>` is the copy's file name without
//! `.exe`). Each run first appends its arguments, as one JSON list, to
//! `<name>.runs.jsonl` ([`runs`]), then answers with the first [`Answer`]
//! whose `args` are exactly the run's arguments, or that has no `args`: it
//! waits `delay_ms`, prints `output` on standard output and ends with
//! `exit_code`. With no answer that fits, or no settings file, it prints
//! nothing and ends with 1.

use std::ffi::OsString;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::FakeError;

/// The fake tool's settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ToolConfig {
    /// The answers, checked in order.
    pub answers: Vec<Answer>,
}

/// One answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Answer {
    /// The arguments this answer is for; any arguments when left out.
    pub args: Option<Vec<String>>,
    /// What it prints on standard output.
    pub output: String,
    /// Its exit code.
    pub exit_code: u8,
    /// How long it waits first, in milliseconds.
    pub delay_ms: u64,
}

impl Answer {
    /// Prints `output` and ends with 0 when run with exactly `args`.
    #[must_use]
    pub fn for_args(args: &[&str], output: &str) -> Self {
        Self {
            args: Some(args.iter().map(|arg| (*arg).to_owned()).collect()),
            output: output.to_owned(),
            ..Self::default()
        }
    }
}

/// `tool` with its extension replaced by `ending` (`nvidia-smi.exe` gives
/// `nvidia-smi<ending>`).
fn beside(tool: &Path, ending: &str) -> PathBuf {
    let stem = tool
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    tool.with_file_name(format!("{stem}{ending}"))
}

/// Copies the built fake `exe` into `dir` as `name` (with `.exe` added on
/// Windows) and writes its settings; returns the copy's path.
///
/// # Errors
///
/// When the program cannot be copied or the settings written.
pub fn install(
    exe: &Path,
    dir: &Path,
    name: &str,
    config: &ToolConfig,
) -> Result<PathBuf, FakeError> {
    let tool = dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    std::fs::copy(exe, &tool).map_err(|source| FakeError::Io {
        action: "copy the fake graphics tool to",
        path: tool.clone(),
        source,
    })?;
    crate::write_json(&beside(&tool, ".json"), config)?;
    Ok(tool)
}

/// The arguments of each run of the copy at `tool` so far, in order.
///
/// # Errors
///
/// When the record cannot be read.
pub fn runs(tool: &Path) -> Result<Vec<Vec<String>>, FakeError> {
    let path = beside(tool, ".runs.jsonl");
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => {
            return Err(FakeError::Io {
                action: "read",
                path,
                source,
            });
        }
    };
    text.lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            serde_json::from_str(line).map_err(|source| FakeError::Json {
                path: path.clone(),
                source,
            })
        })
        .collect()
}

/// The program's entry point; `args` is its command line without its name.
pub fn main(args: impl Iterator<Item = OsString>) -> ExitCode {
    let args: Vec<String> = args.map(|arg| arg.to_string_lossy().into_owned()).collect();
    let Ok(tool) = std::env::current_exe() else {
        return ExitCode::from(2);
    };
    if let Ok(line) = serde_json::to_string(&args) {
        let record = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(beside(&tool, ".runs.jsonl"));
        if let Ok(mut file) = record {
            let _ = writeln!(file, "{line}");
        }
    }
    let config: ToolConfig =
        crate::read_json_or_default(&beside(&tool, ".json")).unwrap_or_default();
    let Some(answer) = config
        .answers
        .into_iter()
        .find(|answer| answer.args.as_ref().is_none_or(|wanted| *wanted == args))
    else {
        return ExitCode::from(1);
    };
    std::thread::sleep(Duration::from_millis(answer.delay_ms));
    let mut out = std::io::stdout();
    let _ = out.write_all(answer.output.as_bytes());
    let _ = out.flush();
    ExitCode::from(answer.exit_code)
}
