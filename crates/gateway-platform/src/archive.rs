//! Unpacking a downloaded build into the staging folder: a `.zip`
//! (the Windows and macOS builds) or a `.tar.gz`/`.tgz` (the Linux builds),
//! chosen by the file name.
//!
//! The staging folder is emptied first. An entry that would land outside it
//! is refused, every name being checked before anything is written. Unix
//! permissions are kept where they mean something. A tar file's links are
//! never created as links: each becomes a copy of the file it names, and a
//! link that names anything outside the folder is refused.

use crate::error::PlatformError;
use crate::process::empty_dir;
use flate2::read::GzDecoder;
use std::collections::HashSet;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Component, Path, PathBuf};
use tar::{Archive, EntryType};
use zip::ZipArchive;

/// Unpacks the `.zip`, `.tar.gz` or `.tgz` at `archive` into `staging`,
/// emptied first.
///
/// # Errors
/// Returns an `Archive*`, `EmptyDir`, or `CreateDir` [`PlatformError`] if the
/// archive format is unsupported, any entry escapes `staging`, or I/O fails.
pub fn unpack(archive: &Path, staging: &Path) -> Result<(), PlatformError> {
    unpack_into(archive, staging, true)
}

/// Unpacks the `.zip`, `.tar.gz` or `.tgz` at `archive` into `folder` beside
/// what is already there, such as NVIDIA's libraries beside a CUDA build's
/// program.
///
/// # Errors
/// Returns an `Archive*` [`PlatformError`] if the archive format is
/// unsupported, any entry escapes `folder`, or I/O fails.
pub fn unpack_beside(archive: &Path, folder: &Path) -> Result<(), PlatformError> {
    unpack_into(archive, folder, false)
}

/// The work of both: the kind is told before anything is touched, then the
/// folder is emptied (or just made), then the archive is unpacked.
fn unpack_into(archive: &Path, folder: &Path, emptied: bool) -> Result<(), PlatformError> {
    let name = archive
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let kind = Kind::of(&name)?;
    if emptied {
        empty_dir(folder)?;
    } else {
        fs::create_dir_all(folder).map_err(|source| PlatformError::ArchiveIo {
            archive: name.clone(),
            source,
        })?;
    }
    kind.unpack(&name, archive, folder)
}

/// The kinds of archive, told by the file name's ending.
#[derive(Clone, Copy)]
enum Kind {
    Zip,
    TarGz,
}

impl Kind {
    fn of(name: &str) -> Result<Self, PlatformError> {
        let ends = |ending: &str| {
            let bytes = name.as_bytes();
            bytes
                .len()
                .checked_sub(ending.len())
                .and_then(|start| bytes.get(start..))
                .is_some_and(|tail| tail.eq_ignore_ascii_case(ending.as_bytes()))
        };
        if ends(".zip") {
            Ok(Self::Zip)
        } else if ends(".tar.gz") || ends(".tgz") {
            Ok(Self::TarGz)
        } else {
            Err(PlatformError::ArchiveUnsupportedFormat {
                archive: name.to_owned(),
            })
        }
    }

    fn unpack(self, name: &str, archive: &Path, folder: &Path) -> Result<(), PlatformError> {
        match self {
            Self::Zip => unpack_zip(name, archive, folder),
            Self::TarGz => unpack_tar_gz(name, archive, folder),
        }
    }
}

/// The error for an entry that would land outside the folder.
fn outside(archive: &str, raw: &[u8]) -> PlatformError {
    PlatformError::ArchiveEntryOutside {
        archive: archive.to_owned(),
        entry: String::from_utf8_lossy(raw).into_owned(),
    }
}

fn archive_io(archive: &str, source: io::Error) -> PlatformError {
    PlatformError::ArchiveIo {
        archive: archive.to_owned(),
        source,
    }
}

fn archive_zip(archive: &str, source: zip::result::ZipError) -> PlatformError {
    PlatformError::ArchiveZip {
        archive: archive.to_owned(),
        source,
    }
}

/// The work of [`unpack`] for a `.zip`, with its typed error when it fails.
fn unpack_zip(name: &str, archive: &Path, staging: &Path) -> Result<(), PlatformError> {
    let file = File::open(archive).map_err(|err| archive_io(name, err))?;
    let mut zip = ZipArchive::new(file).map_err(|err| archive_zip(name, err))?;
    // Every name is checked before anything is written.
    for index in 0..zip.len() {
        let entry = zip
            .by_index_raw(index)
            .map_err(|err| archive_zip(name, err))?;
        if !stays_inside(entry.name_raw()) {
            return Err(outside(name, entry.name_raw()));
        }
    }
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|err| archive_zip(name, err))?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(outside(name, entry.name_raw()));
        };
        let target = staging.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|err| archive_io(name, err))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| archive_io(name, err))?;
        }
        let mut out = File::create(&target).map_err(|err| archive_io(name, err))?;
        io::copy(&mut entry, &mut out).map_err(|err| archive_io(name, err))?;
        keep_permissions(&target, entry.unix_mode());
    }
    Ok(())
}

/// The work of [`unpack`] for a `.tar.gz`, with its typed error when it fails.
/// Two passes: the first judges every entry and settles every link against
/// the archive's own list, so a bad archive writes nothing; the second
/// writes. Links are never created: each becomes a copy of the plain file it
/// names (it may come before its file, and may name another link).
fn unpack_tar_gz(name: &str, archive: &Path, staging: &Path) -> Result<(), PlatformError> {
    let open = || -> Result<Archive<GzDecoder<File>>, PlatformError> {
        let file = File::open(archive).map_err(|err| archive_io(name, err))?;
        Ok(Archive::new(GzDecoder::new(file)))
    };
    let mut files = HashSet::new();
    let mut links = Vec::new();
    for entry in open()?.entries().map_err(|err| archive_io(name, err))? {
        let entry = entry.map_err(|err| archive_io(name, err))?;
        if let Some(link) = judge(name, &entry, &mut files)? {
            links.push(link);
        }
    }
    let copies = settle(name, files, links)?;
    for entry in open()?.entries().map_err(|err| archive_io(name, err))? {
        let mut entry = entry.map_err(|err| archive_io(name, err))?;
        let kind = entry.header().entry_type();
        if is_global_header(kind) || kind.is_symlink() || kind.is_hard_link() {
            continue;
        }
        let target = staging.join(relative_path(&entry.path_bytes()));
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(|err| archive_io(name, err))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| archive_io(name, err))?;
        }
        let mut out = File::create(&target).map_err(|err| archive_io(name, err))?;
        io::copy(&mut entry, &mut out).map_err(|err| archive_io(name, err))?;
        drop(out);
        keep_permissions(&target, entry.header().mode().ok());
    }
    for (link, to) in copies {
        let target = staging.join(link);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|err| archive_io(name, err))?;
        }
        fs::copy(staging.join(to), target).map_err(|err| archive_io(name, err))?;
    }
    Ok(())
}

/// A pax global header carries no file; it is skipped.
fn is_global_header(kind: EntryType) -> bool {
    kind == EntryType::XGlobalHeader
}

/// Refuses an entry with a bad name, a link naming something outside the
/// folder, or a kind that is not a file, folder or link (devices, fifos,
/// sparse files). A file's name goes into `files`; a link comes back as its
/// own path and the path it names, both from the folder's top (a symlink
/// names its file from the link's own folder, a hard link from the top).
fn judge<R: Read>(
    archive: &str,
    entry: &tar::Entry<'_, R>,
    files: &mut HashSet<PathBuf>,
) -> Result<Option<(PathBuf, PathBuf)>, PlatformError> {
    let kind = entry.header().entry_type();
    if is_global_header(kind) {
        return Ok(None);
    }
    let name = entry.path_bytes();
    if !stays_inside(&name) {
        return Err(outside(archive, &name));
    }
    let relative = relative_path(&name);
    if kind.is_symlink() || kind.is_hard_link() {
        let named = entry
            .link_name_bytes()
            .ok_or_else(|| PlatformError::ArchiveEmptyLink {
                archive: archive.to_owned(),
                link: String::from_utf8_lossy(&name).into_owned(),
            })?;
        if !stays_inside(&named) {
            return Err(PlatformError::ArchiveLinkOutside {
                archive: archive.to_owned(),
                link: String::from_utf8_lossy(&name).into_owned(),
                target: String::from_utf8_lossy(&named).into_owned(),
            });
        }
        let to = relative_path(&named);
        let from_top = match relative.parent() {
            Some(parent) if kind.is_symlink() => parent.join(to),
            _ => to,
        };
        return Ok(Some((relative, from_top)));
    }
    if kind.is_file() {
        files.insert(relative);
    } else if !kind.is_dir() {
        return Err(PlatformError::ArchiveEntryKind {
            archive: archive.to_owned(),
            entry: String::from_utf8_lossy(&name).into_owned(),
        });
    }
    Ok(None)
}

/// Settles every link against the archive's files: returns the links (path
/// and the file it names) in an order where each one's file is already
/// there; fails when a link names no file (nothing, a folder, a loop).
fn settle(
    archive: &str,
    mut files: HashSet<PathBuf>,
    mut pending: Vec<(PathBuf, PathBuf)>,
) -> Result<Vec<(PathBuf, PathBuf)>, PlatformError> {
    files = files.into_iter().map(|path| plain(&path)).collect();
    let mut ordered = Vec::new();
    while !pending.is_empty() {
        let before = pending.len();
        let mut waiting = Vec::new();
        for (link, to) in pending {
            let to = plain(&to);
            if files.contains(&to) {
                files.insert(plain(&link));
                ordered.push((link, to));
            } else {
                waiting.push((link, to));
            }
        }
        if waiting.len() == before {
            let (link, to) = waiting.into_iter().next().unwrap_or_default();
            return Err(PlatformError::ArchiveLinkMissingTarget {
                archive: archive.to_owned(),
                link,
                target: to,
            });
        }
        pending = waiting;
    }
    Ok(ordered)
}

/// `path` without its `.` parts, so `./a` and `a` are the same name.
fn plain(path: &Path) -> PathBuf {
    path.components()
        .filter(|part| !matches!(part, Component::CurDir))
        .collect()
}

/// An entry name as a relative path.
fn relative_path(raw: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(raw).into_owned())
}

/// Whether the entry name `raw`, as the archive writes it, stays inside the
/// folder it is unpacked into: not absolute or rooted (`/`, `\`), no drive
/// letter (`C:`), and no `..` part. The zip library would quietly drop a
/// leading `/` or drive, so the raw name is judged.
fn stays_inside(raw: &[u8]) -> bool {
    let name = String::from_utf8_lossy(raw);
    let rooted = name.starts_with(['/', '\\']);
    let drive = name.as_bytes().get(1) == Some(&b':');
    let parent = name.split(['/', '\\']).any(|part| part == "..");
    !(name.is_empty() || rooted || drive || parent || name.contains('\0'))
}

/// Gives `path` the Unix permissions `mode` the archive records.
#[cfg(unix)]
fn keep_permissions(path: &Path, mode: Option<u32>) {
    use std::os::unix::fs::PermissionsExt as _;
    if let Some(mode) = mode {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode & 0o777));
    }
}

/// Windows files have no Unix permissions to keep.
#[cfg(not(unix))]
fn keep_permissions(_: &Path, _: Option<u32>) {}

#[cfg(test)]
#[path = "archive-tests.rs"]
mod tests;
