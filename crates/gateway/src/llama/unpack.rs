//! Unpacking a downloaded build into the staging folder (S-13.12): a `.zip`
//! (the Windows and macOS builds) or a `.tar.gz` (the Linux builds), chosen
//! by the file name.
//!
//! The staging folder is emptied first. An entry that would land outside it
//! is refused, every name being checked before anything is written. Unix
//! permissions are kept where they mean something. A tar file's links are
//! never created as links: each becomes a copy of the file it names, and a
//! link that names anything outside the folder is refused.

use crate::llama::fetch::empty;
use flate2::read::GzDecoder;
use std::collections::HashSet;
use std::fs;
use std::fs::File;
use std::io;
use std::io::Read;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use tar::Archive;
use tar::EntryType;
use zip::ZipArchive;
/// Unpacks the `.zip` or `.tar.gz` at `archive` into `staging`, emptied
/// first.
pub(crate) fn unpack(archive: &Path, staging: &Path) -> Result<(), String> {
    unpack_into(archive, staging, true)
}

/// Unpacks the `.zip` or `.tar.gz` at `archive` into `folder` beside what is
/// already there, such as NVIDIA's libraries beside a CUDA build's program
/// (S-13.17).
pub(crate) fn unpack_beside(archive: &Path, folder: &Path) -> Result<(), String> {
    unpack_into(archive, folder, false)
}

/// The work of both: the kind is told before anything is touched, then the
/// folder is emptied (or just made), then the archive is unpacked.
fn unpack_into(archive: &Path, folder: &Path, emptied: bool) -> Result<(), String> {
    let name = archive
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let failed = |reason: String| format!("unpacking {name} failed ({reason})");
    let kind = Kind::of(&name).map_err(failed)?;
    if emptied {
        empty(folder)?;
    } else {
        fs::create_dir_all(folder).map_err(|error| failed(error.to_string()))?;
    }
    kind.unpack(archive, folder).map_err(failed)
}

/// The kinds of archive, told by the file name's ending.
#[derive(Clone, Copy)]
enum Kind {
    Zip,
    TarGz,
}

impl Kind {
    fn of(name: &str) -> Result<Self, String> {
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
        } else if ends(".tar.gz") {
            Ok(Self::TarGz)
        } else {
            Err("only .zip and .tar.gz files can be unpacked".to_owned())
        }
    }

    fn unpack(self, archive: &Path, folder: &Path) -> Result<(), String> {
        match self {
            Self::Zip => unpack_zip(archive, folder),
            Self::TarGz => unpack_tar_gz(archive, folder),
        }
    }
}

/// The reason for an entry that would land outside the folder.
fn outside(raw: &[u8]) -> String {
    format!(
        "the entry {:?} would land outside the staging folder",
        String::from_utf8_lossy(raw)
    )
}

/// The work of [`unpack`] for a `.zip`, with its reason when it fails.
fn unpack_zip(archive: &Path, staging: &Path) -> Result<(), String> {
    let file = File::open(archive).map_err(|error| error.to_string())?;
    let mut zip = ZipArchive::new(file).map_err(|error| error.to_string())?;
    // Every name is checked before anything is written.
    for index in 0..zip.len() {
        let entry = zip.by_index_raw(index).map_err(|error| error.to_string())?;
        if !stays_inside(entry.name_raw()) {
            return Err(outside(entry.name_raw()));
        }
    }
    for index in 0..zip.len() {
        let mut entry = zip.by_index(index).map_err(|error| error.to_string())?;
        let Some(relative) = entry.enclosed_name() else {
            return Err(outside(entry.name_raw()));
        };
        let target = staging.join(relative);
        if entry.is_dir() {
            fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut out = File::create(&target).map_err(|error| error.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|error| error.to_string())?;
        keep_permissions(&target, entry.unix_mode());
    }
    Ok(())
}

/// The work of [`unpack`] for a `.tar.gz`, with its reason when it fails.
/// Two passes: the first judges every entry and settles every link against
/// the archive's own list, so a bad archive writes nothing; the second
/// writes. Links are never created: each becomes a copy of the plain file it
/// names (it may come before its file, and may name another link).
fn unpack_tar_gz(archive: &Path, staging: &Path) -> Result<(), String> {
    let open = || -> Result<Archive<GzDecoder<File>>, String> {
        let file = File::open(archive).map_err(|error| error.to_string())?;
        Ok(Archive::new(GzDecoder::new(file)))
    };
    let mut files = HashSet::new();
    let mut links = Vec::new();
    for entry in open()?.entries().map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        if let Some(link) = judge(&entry, &mut files)? {
            links.push(link);
        }
    }
    let copies = settle(files, links)?;
    for entry in open()?.entries().map_err(|error| error.to_string())? {
        let mut entry = entry.map_err(|error| error.to_string())?;
        let kind = entry.header().entry_type();
        if is_global_header(kind) || kind.is_symlink() || kind.is_hard_link() {
            continue;
        }
        let target = staging.join(relative_path(&entry.path_bytes()));
        if kind.is_dir() {
            fs::create_dir_all(&target).map_err(|error| error.to_string())?;
            continue;
        }
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let mut out = File::create(&target).map_err(|error| error.to_string())?;
        io::copy(&mut entry, &mut out).map_err(|error| error.to_string())?;
        drop(out);
        keep_permissions(&target, entry.header().mode().ok());
    }
    for (link, to) in copies {
        let target = staging.join(link);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        fs::copy(staging.join(to), target).map_err(|error| error.to_string())?;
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
    entry: &tar::Entry<'_, R>,
    files: &mut HashSet<PathBuf>,
) -> Result<Option<(PathBuf, PathBuf)>, String> {
    let kind = entry.header().entry_type();
    if is_global_header(kind) {
        return Ok(None);
    }
    let name = entry.path_bytes();
    if !stays_inside(&name) {
        return Err(outside(&name));
    }
    let relative = relative_path(&name);
    if kind.is_symlink() || kind.is_hard_link() {
        let named = entry.link_name_bytes().ok_or_else(|| {
            format!(
                "the link {:?} names nothing",
                String::from_utf8_lossy(&name)
            )
        })?;
        if !stays_inside(&named) {
            return Err(format!(
                "the link {:?} names {:?}, which is outside the staging folder",
                String::from_utf8_lossy(&name),
                String::from_utf8_lossy(&named)
            ));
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
        return Err(format!(
            "the entry {:?} is not a file, folder or link",
            String::from_utf8_lossy(&name)
        ));
    }
    Ok(None)
}

/// Settles every link against the archive's files: returns the links (path
/// and the file it names) in an order where each one's file is already
/// there; fails when a link names no file (nothing, a folder, a loop).
fn settle(
    mut files: HashSet<PathBuf>,
    mut pending: Vec<(PathBuf, PathBuf)>,
) -> Result<Vec<(PathBuf, PathBuf)>, String> {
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
            let (link, to) = &waiting[0];
            return Err(format!(
                "the link {:?} names {:?}, which the archive does not hold as a file",
                link.display().to_string(),
                to.display().to_string()
            ));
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
#[path = "unpack-tests.rs"]
mod tests;
