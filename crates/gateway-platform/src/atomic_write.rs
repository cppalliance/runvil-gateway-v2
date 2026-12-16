//! S-2.33: every settings and state file the Gateway writes is first written
//! whole to a temporary file in the same folder and synced, then renamed over
//! the old file in one step ([`atomic_replace`]), so a crash or a power cut
//! leaves the old file or the new one, never half of one. A failed write or
//! rename leaves the old file and no temporary file. On Windows the rename is
//! `MoveFileExW` with replace and write-through; on Linux and macOS the
//! folder is synced after it, so the rename itself is on disk.
//!
//! The temporary file's name ends in 16 random hexadecimal digits from the
//! system's random source, so no other program can guess it ahead, and it
//! is made new: a file or link already at that name makes the write fail
//! rather than be followed, and is left as it is. The saved keys' copies
//! are made readable by their owner only from the start
//! ([`atomic_replace_private`]). Discovery, download-record, and install-mark
//! writes additionally retry transient Windows sharing violations when external
//! readers poll the file ([`atomic_save`]).
//!
//! Where a rename cannot replace a file, the old file is first moved aside
//! under a backup name and put back if the new one cannot be put in place.
//! The operating system's
//! rename replaces in one step on Windows too,
//! so that path is taken only through a `Mover` that says it cannot
//! replace, which tests give.
//!
//! A file that must never replace one that is there (the first-run files,
//! C-12.1; `secret.key`, S-2.13) is linked into place instead
//! ([`atomic_create_new`], [`atomic_link_new`]).

use crate::digest::hex_encode;
use crate::error::PlatformError;
use rand::TryRng as _;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How many times renaming a new discovery/record file into place, or removing
/// it, is tried while Windows reports it as in use (a reader has it open).
const RENAME_TRIES: usize = 100;
/// The pause between those tries.
const RENAME_PAUSE: Duration = Duration::from_millis(10);

/// The Windows errors for a file in use: access denied and sharing violation.
const IN_USE_ERRORS: [i32; 2] = [5, 32];

/// Options controlling [`write_atomic`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WriteOptions {
    /// Restrict the temporary file (and thus the replaced file) to the current
    /// owner from creation (`0600` on Unix; protected DACL on Windows).
    pub owner_only: bool,
    /// Retry transient Windows sharing violations (`ERROR_ACCESS_DENIED`,
    /// `ERROR_SHARING_VIOLATION`) during the atomic rename when external
    /// readers poll the target file.
    pub retry_windows_in_use: bool,
}

/// How a finished temporary file is put in place.
trait Mover {
    /// Renames `from` to `to`.
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()>;
    /// Whether [`Mover::rename`] replaces a file already at `to` in one step.
    fn replaces(&self) -> bool;
}

/// The operating system's rename, which replaces a file in one step.
#[derive(Debug, Clone, Copy)]
struct SystemRename {
    retry_windows_in_use: bool,
}

impl Mover for SystemRename {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        if self.retry_windows_in_use {
            retrying_in_use(|| rename_sharing(from, to))
        } else {
            system_rename(from, to)
        }
    }

    fn replaces(&self) -> bool {
        true
    }
}

/// Renames `from` over `to` for files external readers may hold open. On
/// Windows `std::fs::rename` uses POSIX replace semantics
/// (`FILE_RENAME_FLAG_POSIX_SEMANTICS`), which replaces a file even while
/// another process (such as a scanner or Workshop) holds it open with
/// `FILE_SHARE_DELETE`; `MoveFileExW` returns `ERROR_ACCESS_DENIED` there.
#[cfg(windows)]
fn rename_sharing(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)
}

#[cfg(not(windows))]
fn rename_sharing(from: &Path, to: &Path) -> io::Result<()> {
    system_rename(from, to)
}

/// Runs `step`, again while Windows says a file it needs is in use (a reader
/// such as Workshop has it open), up to [`RENAME_TRIES`] times.
pub(crate) fn retrying_in_use(mut step: impl FnMut() -> io::Result<()>) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match step() {
            Ok(()) => return Ok(()),
            Err(error)
                if tries < RENAME_TRIES
                    && error
                        .raw_os_error()
                        .is_some_and(|code| cfg!(windows) && IN_USE_ERRORS.contains(&code)) =>
            {
                tries += 1;
                std::thread::sleep(RENAME_PAUSE);
            }
            Err(error) => return Err(error),
        }
    }
}

/// Windows: `MoveFileExW` replacing any file at `to`, returning only once the
/// move is on disk.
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
    name.push(format!(".{}.{ending}", hex_encode(&bytes)));
    Ok(path.with_file_name(name))
}

/// A temporary file name beside `path`, for a new copy of it, that no other
/// program can guess.
///
/// # Errors
/// Returns [`PlatformError::Io`] if the OS random number generator fails.
pub fn temp_beside(path: &Path) -> Result<PathBuf, PlatformError> {
    beside(path, "rv-tmp").map_err(PlatformError::from)
}

/// Writes `bytes` atomically to `path` using `options`.
///
/// # Errors
/// Returns [`PlatformError::Io`] if creating, syncing, or renaming the
/// temporary file fails; any temporary file created is removed on failure.
pub fn write_atomic(path: &Path, bytes: &[u8], options: WriteOptions) -> Result<(), PlatformError> {
    write_atomic_io(path, bytes, options).map_err(PlatformError::from)
}

pub(crate) fn write_atomic_io(path: &Path, bytes: &[u8], options: WriteOptions) -> io::Result<()> {
    let preserve_owner_only = {
        #[cfg(unix)]
        {
            !options.owner_only && crate::owner_only::existing_is_owner_only_unix(path)
        }
        #[cfg(not(unix))]
        {
            false
        }
    };
    let create: &dyn Fn(&Path) -> io::Result<File> = if options.owner_only || preserve_owner_only {
        &crate::owner_only::create_io
    } else {
        &plain_new
    };
    let mover = SystemRename {
        retry_windows_in_use: options.retry_windows_in_use,
    };
    put(path, &beside(path, "rv-tmp")?, bytes, create, &mover)
}

/// Writes `bytes` as the whole of `path`, by way of a new temporary file
/// beside it renamed over `path` in one step.
///
/// # Errors
/// Returns [`PlatformError::Io`] if writing, syncing, or renaming fails.
pub fn atomic_replace(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    write_atomic(
        path,
        bytes,
        WriteOptions {
            owner_only: false,
            retry_windows_in_use: false,
        },
    )
}

/// [`atomic_replace`] for a file of secrets: the temporary file, and so the new
/// file, is readable by its owner only from the start.
///
/// # Errors
/// Returns [`PlatformError::Io`] if writing, syncing, or renaming fails.
pub fn atomic_replace_private(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    write_atomic(
        path,
        bytes,
        WriteOptions {
            owner_only: true,
            retry_windows_in_use: false,
        },
    )
}

/// Writes `bytes` so no reader ever sees half of them (`0600` on Unix),
/// retrying while Windows says `path` is in use (used for `gateway.json`,
/// download records/marks, and install marks).
///
/// # Errors
/// Returns [`PlatformError::Io`] if writing, syncing, or renaming fails.
pub fn atomic_save(path: &Path, bytes: &[u8]) -> Result<(), PlatformError> {
    save_io(path, bytes).map_err(PlatformError::from)
}

pub(crate) fn save_io(path: &Path, bytes: &[u8]) -> io::Result<()> {
    write_atomic_io(
        path,
        bytes,
        WriteOptions {
            owner_only: cfg!(unix),
            retry_windows_in_use: true,
        },
    )
}

/// [`atomic_replace`] by way of the temporary file `temp`, which must not exist,
/// putting the new file in place with `mover`. For tests, which choose the name
/// and the mover.
#[cfg(test)]
fn replace_with(path: &Path, temp: &Path, bytes: &[u8], mover: &dyn Mover) -> io::Result<()> {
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

/// Puts `temp` in place as `path` with `mover`, which cannot replace: the old
/// file is moved aside first and put back when the new one cannot be put in
/// place; once it is, the old one is deleted.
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

/// Writes `bytes` as the new file `path` so it is never seen half written,
/// is readable by its owner only from the start (`0600` on Unix; protected
/// single-owner DACL on Windows), and never replaces one that exists, by way of
/// `temp` (a leftover there is removed first, never followed; `temp` is removed
/// either way). Says whether it was written (`false`: a file was there first).
///
/// # Errors
/// Returns [`PlatformError::Io`] if writing, syncing, or linking fails for
/// reasons other than `AlreadyExists`.
pub fn atomic_create_new(path: &Path, temp: &Path, bytes: &[u8]) -> Result<bool, PlatformError> {
    let _ = fs::remove_file(temp);
    let written = crate::owner_only::create_io(temp)
        .and_then(|file| fill(file, bytes))
        .and_then(|()| link_new_io(temp, path));
    let _ = fs::remove_file(temp);
    written.map_err(PlatformError::from)
}

/// Links the finished file `temp` in as `path`, never replacing a file there;
/// says whether it was linked (`false`: a file was there first). `temp` is left
/// for the caller to remove.
///
/// # Errors
/// Returns [`PlatformError::Io`] if linking fails for reasons other than
/// `AlreadyExists`.
pub fn atomic_link_new(temp: &Path, path: &Path) -> Result<bool, PlatformError> {
    link_new_io(temp, path).map_err(PlatformError::from)
}

fn link_new_io(temp: &Path, path: &Path) -> io::Result<bool> {
    match fs::hard_link(temp, path) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether `name` matches legacy `gateway.json.<pid>-<n>.tmp` discovery temp
/// files left by an interrupted older Gateway build.
fn is_legacy_gateway_tmp(name: &str) -> bool {
    let Some(middle) = name
        .strip_prefix("gateway.json.")
        .and_then(|rest| rest.strip_suffix(".tmp"))
    else {
        return false;
    };
    let Some((pid, counter)) = middle.split_once('-') else {
        return false;
    };
    !pid.is_empty()
        && !counter.is_empty()
        && pid.bytes().all(|byte| byte.is_ascii_digit())
        && counter.bytes().all(|byte| byte.is_ascii_digit())
}

/// Sweeps orphaned temporary files (`*.rv-tmp`, `*.rv-old`, and when
/// `include_legacy_gateway_tmp` is `true`, legacy `gateway.json.<pid>-<n>.tmp`
/// files) left in `folder` by an interrupted earlier Gateway process. Unrelated
/// `*.tmp` files (such as Workshop's own files in shared folders), symlinks, and
/// directories are never touched. Returns the number of files removed.
pub fn sweep_orphans(folder: &Path, include_legacy_gateway_tmp: bool) -> usize {
    let Ok(entries) = fs::read_dir(folder) else {
        return 0;
    };
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        let name = entry.file_name();
        let text = name.to_string_lossy();
        let is_orphan = text.ends_with(".rv-tmp")
            || text.ends_with(".rv-old")
            || (include_legacy_gateway_tmp && is_legacy_gateway_tmp(&text));
        if !is_orphan {
            continue;
        }
        let path = entry.path();
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_file())
            && fs::remove_file(&path).is_ok()
        {
            removed += 1;
        }
    }
    removed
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
#[path = "atomic_write-tests.rs"]
mod tests;
