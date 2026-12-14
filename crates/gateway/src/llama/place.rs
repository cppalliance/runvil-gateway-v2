//! Trying a new build, putting it in place safely and repairing an
//! interrupted install (S-13.13, S-13.14, S-13.15).

use crate::llama::find as record;
use crate::llama::find::PROGRAM;
use gateway_platform::{retried_io, run_with_limit};
use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// How long a new build's `--version` may take (S-13.13).
pub(crate) const VERSION_LIMIT: Duration = Duration::from_secs(60);

/// How long the output of a finished `--version` is still waited for.
const OUTPUT_GRACE: Duration = Duration::from_secs(5);

/// The install folder and its working folders (S-13.2).
#[derive(Debug, Clone)]
pub(crate) struct Folders {
    /// `llama.cpp`, the install.
    pub(crate) install: PathBuf,
    /// `llama.cpp.download`.
    pub(crate) download: PathBuf,
    /// `llama.cpp.staging`.
    pub(crate) staging: PathBuf,
    /// `llama.cpp.rollback`.
    pub(crate) rollback: PathBuf,
}

/// The shallowest `llama-server` program under `folder`, searched breadth
/// first with folders in name order (S-13.13).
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

/// Runs `program --version`, allowed `limit`; `Ok` when it ends
/// successfully in time (S-13.13).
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

/// Puts the tried build in `folders.staging` in place (S-13.14): an old
/// rollback folder is removed, the current install moved aside to it, the
/// staging folder renamed to the install, then the rollback folder removed.
/// If the second rename fails the old install is put back.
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

/// What the repair of an interrupted install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Repair {
    /// Nothing needed doing.
    Nothing,
    /// The rollback folder was renamed back to the install.
    Restored,
    /// It should have been, but the rename failed: why.
    Failed(String),
}

/// When the install folder is missing but the rollback folder holds an
/// install record, renames the rollback folder back (S-13.15).
pub(crate) fn repair(folders: &Folders) -> Repair {
    if folders.install.exists() || record::read(&folders.rollback).is_none() {
        return Repair::Nothing;
    }
    match retried_io(|| fs::rename(&folders.rollback, &folders.install)) {
        Ok(()) => Repair::Restored,
        Err(error) => Repair::Failed(error.to_string()),
    }
}

#[cfg(test)]
#[path = "place-tests.rs"]
mod tests;
