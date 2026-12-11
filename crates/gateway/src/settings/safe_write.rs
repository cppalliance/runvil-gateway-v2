//! S-2.33: every settings file the Gateway writes is first written whole to
//! a temporary file in the same folder and synced, then renamed over the
//! old file in one step ([`replace`]), so a crash or a power cut leaves the
//! old file or the new one, never half of one. A failed write or rename
//! leaves the old file and no temporary file. On Windows the rename is
//! `MoveFileExW` with replace and write-through; on Linux and macOS the
//! folder is synced after it, so the rename itself is on disk.
//!
//! The temporary file's name ends in 16 random hexadecimal digits from the
//! system's random source, so no other program can guess it ahead, and it
//! is made new: a file or link already at that name makes the write fail
//! rather than be followed, and is left as it is. The saved keys' copies
//! are made readable by their owner only from the start
//! ([`replace_private`]).
//!
//! Where a rename cannot replace a file, the old file is first moved aside
//! under a backup name and put back if the new one cannot be put in place
//! (S-2.33, as S-2.9 says for `gateway.toml`). The operating system's
//! rename replaces in one step on Windows too (OVERNIGHT-DECISIONS.md 103),
//! so that path is taken only through a [`Mover`] that says it cannot
//! replace, which tests give.
//!
//! A file that must never replace one that is there (the first-run files,
//! C-12.1; `secret.key`, S-2.13) is linked into place instead
//! ([`create_new`], [`link_new`]).

use rand::TryRng as _;
use std::ffi::OsString;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
/// How a finished temporary file is put in place.
pub(crate) trait Mover {
    /// Renames `from` to `to`.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Whether [`Mover::rename`] replaces a file already at `to` in one
    /// step.
    fn replaces(&self) -> bool;
}

/// The operating system's rename, which replaces a file in one step.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SystemRename;

impl Mover for SystemRename {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        system_rename(from, to)
    }

    fn replaces(&self) -> bool {
        true
    }
}

/// Windows: `MoveFileExW` replacing any file at `to`, returning only once
/// the move is on disk.
#[cfg(windows)]
fn system_rename(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt as _;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let wide =
        |path: &Path| -> Vec<u16> { path.as_os_str().encode_wide().chain(Some(0)).collect() };
    let (from, to) = (wide(from), wide(to));
    #[expect(
        unsafe_code,
        reason = "MoveFileExW renames the finished file over the old one"
    )]
    // SAFETY: both names end with a nul and live through the call.
    let moved = unsafe {
        MoveFileExW(
            from.as_ptr(),
            to.as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )
    };
    if moved == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Linux and macOS: the rename, then the folder synced so it is on disk.
#[cfg(not(windows))]
fn system_rename(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    let folder = to
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    File::open(folder)?.sync_all()
}

/// `<name>.<16 random hexadecimal digits>.<ending>` beside `path`.
fn beside(path: &Path, ending: &str) -> io::Result<PathBuf> {
    let mut bytes = [0u8; 8];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| io::Error::other(format!("cannot make a random name: {error}")))?;
    let mut name = path.file_name().map_or_else(OsString::new, OsString::from);
    name.push(format!(
        ".{}.{ending}",
        crate::settings::store::hex_encode(&bytes)
    ));
    Ok(path.with_file_name(name))
}

/// A temporary file name beside `path`, for a new copy of it, that no
/// other program can guess.
pub(crate) fn temp_beside(path: &Path) -> io::Result<PathBuf> {
    beside(path, "rv-tmp")
}

/// Writes `bytes` as the whole of `path`, by way of a new temporary file
/// beside it renamed over `path` in one step.
pub(crate) fn replace(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put(path, &temp_beside(path)?, bytes, &plain_new, &SystemRename)
}

/// [`replace`] for a file of secrets: the temporary file, and so the new
/// file, is readable by its owner only from the start (S-2.13).
pub(crate) fn replace_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    put(
        path,
        &temp_beside(path)?,
        bytes,
        &crate::settings::owner_only::create,
        &SystemRename,
    )
}

/// [`replace`] by way of the temporary file `temp`, which must not exist,
/// putting the new file in place with `mover`. When `mover` cannot replace
/// and `path` exists, the old file is moved aside under a backup name
/// first, put back when the new one cannot be put in place, and deleted
/// once it is. For tests, which choose the name and the mover.
#[cfg(test)]
pub(crate) fn replace_with(
    path: &Path,
    temp: &Path,
    bytes: &[u8],
    mover: &dyn Mover,
) -> io::Result<()> {
    put(path, temp, bytes, &plain_new, mover)
}

/// Writes `bytes` to the new file `temp`, made by `create`, and puts it in
/// place as `path` with `mover`. A file already at `temp` is left alone and
/// fails the write; once `temp` is made, any failure removes it.
fn put(
    path: &Path,
    temp: &Path,
    bytes: &[u8],
    create: &dyn Fn(&Path) -> io::Result<File>,
    mover: &dyn Mover,
) -> io::Result<()> {
    let file = create(temp)?;
    let placed = fill(file, bytes).and_then(|()| {
        if mover.replaces() || !path.exists() {
            mover.rename(temp, path)
        } else {
            through_backup(path, temp, mover)
        }
    });
    if placed.is_err() {
        let _ = fs::remove_file(temp);
    }
    placed
}

/// Puts `temp` in place as `path` with `mover`, which cannot replace: the
/// old file is moved aside first and put back when the new one cannot be
/// put in place; once it is, the old one is deleted.
fn through_backup(path: &Path, temp: &Path, mover: &dyn Mover) -> io::Result<()> {
    let backup = beside(path, "rv-old")?;
    mover.rename(path, &backup)?;
    match mover.rename(temp, path) {
        Ok(()) => {
            let _ = fs::remove_file(&backup);
            Ok(())
        }
        Err(error) => {
            if let Err(back) = mover.rename(&backup, path) {
                tracing::warn!(
                    "cannot put {} back from {}: {back}",
                    path.display(),
                    backup.display()
                );
            }
            Err(error)
        }
    }
}

/// Writes `bytes` as the new file `path` so it is never seen half written
/// and never replaces one that exists, by way of `temp` (a leftover there
/// is removed first, never followed; `temp` is removed either way). Says
/// whether it was written (`false`: a file was there first).
pub(crate) fn create_new(path: &Path, temp: &Path, bytes: &[u8]) -> io::Result<bool> {
    let _ = fs::remove_file(temp);
    let written = plain_new(temp)
        .and_then(|file| fill(file, bytes))
        .and_then(|()| link_new(temp, path));
    let _ = fs::remove_file(temp);
    written
}

/// Links the finished file `temp` in as `path`, never replacing a file
/// there; says whether it was linked (`false`: a file was there first).
/// `temp` is left for the caller to remove.
pub(crate) fn link_new(temp: &Path, path: &Path) -> io::Result<bool> {
    match fs::hard_link(temp, path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// Makes the new file `path`, failing when anything is there.
fn plain_new(path: &Path) -> io::Result<File> {
    OpenOptions::new().write(true).create_new(true).open(path)
}

/// Writes `bytes` to `file`, syncs and closes it.
fn fill(mut file: File, bytes: &[u8]) -> io::Result<()> {
    file.write_all(bytes)?;
    file.sync_all()
}

#[cfg(test)]
#[path = "safe_write-tests.rs"]
mod tests;
