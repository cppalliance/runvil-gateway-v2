//! Smoke-testing (`--version`), atomic staging-to-install swap with rollback,
//! and interrupted-install recovery.

use crate::find::{self as record, PROGRAM};
use gateway_platform::{retried_io, run_with_limit};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

pub(crate) const VERSION_LIMIT: Duration = Duration::from_secs(60);
const OUTPUT_GRACE: Duration = Duration::from_secs(5);

/// Managed `llama.cpp` install directory alongside its download, staging, and
/// rollback working directories.
#[derive(Debug, Clone)]
pub struct Folders {
    /// Active `llama.cpp` installation directory.
    pub install: PathBuf,
    /// Temporary archive download directory (`llama.cpp.download`).
    pub download: PathBuf,
    /// Unpack and `--version` trial directory (`llama.cpp.staging`).
    pub staging: PathBuf,
    /// Previous installation backup directory (`llama.cpp.rollback`).
    pub rollback: PathBuf,
}

pub(crate) fn program_in(folder: &Path) -> Option<PathBuf> {
    let mut queue = VecDeque::from([folder.to_path_buf()]);
    while let Some(current) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        let mut folders = Vec::new();
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && entry.file_name() == PROGRAM {
                return Some(entry.path());
            }
        }
        queue.extend(folders);
    }
    None
}

pub(crate) fn try_version(program: &Path, limit: Duration) -> Result<(), String> {
    let failed = |status: &str, output: &str| {
        format!("the new llama-server failed to start ({status}): {output}")
    };
    let mut command = Command::new(program);
    command.arg("--version");
    match run_with_limit(command, limit, OUTPUT_GRACE) {
        Ok((status, _)) if status.success() => Ok(()),
        Ok((status, output)) => Err(failed(&status.to_string(), &output)),
        Err(error) => Err(failed(&error.to_string(), error.process_output())),
    }
}

pub(crate) fn put_in_place(folders: &Folders) -> Result<(), String> {
    if folders.rollback.exists() {
        retried_io(|| fs::remove_dir_all(&folders.rollback)).map_err(|error| {
            format!(
                "moving the old build aside ({error}); is a llama-server from it still running?"
            )
        })?;
    }
    let had_install = folders.install.exists();
    if had_install {
        retried_io(|| fs::rename(&folders.install, &folders.rollback)).map_err(|error| {
            format!(
                "moving the old build aside ({error}); is a llama-server from it still running?"
            )
        })?;
    }
    if let Err(error) = retried_io(|| fs::rename(&folders.staging, &folders.install)) {
        if had_install
            && let Err(back) = retried_io(|| fs::rename(&folders.rollback, &folders.install))
        {
            tracing::error!(
                "cannot put the old llama.cpp build back from {} ({back})",
                folders.rollback.display()
            );
        }
        return Err(format!(
            "putting the new build in place at {} ({error})",
            folders.install.display()
        ));
    }
    if had_install && let Err(error) = retried_io(|| fs::remove_dir_all(&folders.rollback)) {
        tracing::warn!(
            "cannot remove the old llama.cpp build at {} ({error})",
            folders.rollback.display()
        );
    }
    Ok(())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Repair {
    Nothing,
    Restored,
    Failed(String),
}

pub(crate) fn repair(folders: &Folders) -> Repair {
    if folders.install.exists() || record::read(&folders.rollback).is_none() {
        return Repair::Nothing;
    }
    match retried_io(|| fs::rename(&folders.rollback, &folders.install)) {
        Ok(()) => Repair::Restored,
        Err(error) => Repair::Failed(error.to_string()),
    }
}

/// Restores `folders.rollback` into `folders.install` if `install` is missing
/// and `rollback` holds a valid `runvil-llama.json` record.
///
/// Returns `Ok(true)` when a rollback was restored, `Ok(false)` when nothing
/// needed repair, or `Err(LlamaError::Install)` if restoring failed.
///
/// # Errors
/// Returns [`crate::LlamaError::Install`] if renaming `rollback` back to
/// `install` fails.
pub fn repair_install(folders: &Folders) -> Result<bool, crate::LlamaError> {
    match repair(folders) {
        Repair::Nothing => Ok(false),
        Repair::Restored => Ok(true),
        Repair::Failed(message) => Err(crate::LlamaError::Install { message }),
    }
}

#[cfg(test)]
#[path = "place-tests.rs"]
mod tests;
