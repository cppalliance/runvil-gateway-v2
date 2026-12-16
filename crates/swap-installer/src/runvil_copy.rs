//! The copy of the `.runvil` folder offered before each swap (question 4;
//! the owner's yes): the new Gateway may change
//! files there that Workshop's own Gateway may not accept after switching
//! back.
//!
//! The copy goes beside `.runvil` as `.runvil-backup-<stamp>`, made first
//! as `<that name>.incomplete` and renamed once whole, so a copy that
//! stopped half-way is never taken for a finished one. Downloaded models are
//! left out, as the `.cmd` file leaves them out: every folder named
//! `models`, and `*.gguf` and `*.part` files. Links are not followed. It
//! never overwrites anything (every file and folder it makes is new), and
//! the `.runvil` folder itself is only read.

use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

/// The start of every copy's name.
pub const PREFIX: &str = ".runvil-backup-";

/// Added to a copy's name while it is made.
pub const INCOMPLETE: &str = ".incomplete";

/// Folders left out, at any depth (names compared ignoring case).
const LEFT_OUT_FOLDERS: [&str; 1] = ["models"];

/// File endings left out (compared ignoring case).
const LEFT_OUT_ENDINGS: [&str; 2] = [".gguf", ".part"];

/// Copies `dot_runvil` beside itself as `.runvil-backup-<stamp>` (or
/// `-2`, `-3` and so on when that is taken), and returns the copy.
///
/// # Errors
///
/// What failed, as a sentence ending in a full stop, and where the part
/// copied is, when there is one.
pub fn make(dot_runvil: &Path, stamp: &str) -> Result<PathBuf, String> {
    let parent = dot_runvil
        .parent()
        .ok_or_else(|| format!("{} has no folder around it.", dot_runvil.display()))?;
    let (finished, partial) = free_names(parent, stamp)?;
    fs::create_dir(&partial)
        .map_err(|error| format!("{} cannot be made ({error}).", partial.display()))?;
    if let Err(problem) = copy_tree(dot_runvil, &partial) {
        return Err(format!(
            "{problem}. The part copied is in {}; you can delete it.",
            partial.display()
        ));
    }
    if fs::symlink_metadata(&finished).is_ok() {
        return Err(format!(
            "{} appeared while the copy was made. The whole copy is in {}.",
            finished.display(),
            partial.display()
        ));
    }
    fs::rename(&partial, &finished).map_err(|error| {
        format!(
            "{} cannot be renamed to {} ({error}). The whole copy is in {}.",
            partial.display(),
            finished.display(),
            partial.display()
        )
    })?;
    Ok(finished)
}

/// The first free pair of names for a copy and its incomplete form.
fn free_names(parent: &Path, stamp: &str) -> Result<(PathBuf, PathBuf), String> {
    (1..100)
        .map(|count| {
            let name = if count == 1 {
                format!("{PREFIX}{stamp}")
            } else {
                format!("{PREFIX}{stamp}-{count}")
            };
            (
                parent.join(&name),
                parent.join(format!("{name}{INCOMPLETE}")),
            )
        })
        .find(|(finished, partial)| {
            fs::symlink_metadata(finished).is_err() && fs::symlink_metadata(partial).is_err()
        })
        .ok_or_else(|| format!("every name for the copy in {} is taken.", parent.display()))
}

/// Copies what is in `from` into the new, empty folder `to`, leaving out
/// models and links.
fn copy_tree(from: &Path, to: &Path) -> Result<(), String> {
    let cannot_read =
        |path: &Path, error: io::Error| format!("{} cannot be read ({error})", path.display());
    let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
    while let Some((source, target)) = pending.pop() {
        let entries = fs::read_dir(&source).map_err(|error| cannot_read(&source, error))?;
        for entry in entries {
            let entry = entry.map_err(|error| cannot_read(&source, error))?;
            let path = entry.path();
            let kind = entry
                .file_type()
                .map_err(|error| cannot_read(&path, error))?;
            let name = entry.file_name();
            let lower = name.to_string_lossy().to_ascii_lowercase();
            let into = target.join(&name);
            if kind.is_symlink() {
                continue;
            }
            if kind.is_dir() {
                if LEFT_OUT_FOLDERS.contains(&lower.as_str()) {
                    continue;
                }
                fs::create_dir(&into)
                    .map_err(|error| format!("{} cannot be made ({error})", into.display()))?;
                pending.push((path, into));
            } else if !LEFT_OUT_ENDINGS
                .iter()
                .any(|ending| lower.ends_with(ending))
            {
                copy_file(&path, &into)?;
            }
        }
    }
    Ok(())
}

/// Copies the file `from` to `to`, which must not be there yet.
fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    let mut source =
        File::open(from).map_err(|error| format!("{} cannot be read ({error})", from.display()))?;
    let mut target = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)
        .map_err(|error| format!("{} cannot be written ({error})", to.display()))?;
    io::copy(&mut source, &mut target)
        .map_err(|error| format!("{} cannot be copied ({error})", from.display()))?;
    Ok(())
}

/// The newest finished copy beside `dot_runvil` (the last changed; the
/// name breaks a tie), when there is one.
#[must_use]
pub fn newest(dot_runvil: &Path) -> Option<PathBuf> {
    let parent = dot_runvil.parent()?;
    fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(PREFIX)
                && !name.ends_with(INCOMPLETE)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .filter_map(|entry| {
            let changed = entry.metadata().ok()?.modified().ok()?;
            Some((changed, entry.file_name(), entry.path()))
        })
        .max()
        .map(|(_, _, path)| path)
}
