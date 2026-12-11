//! S-19.12 and S-19.46: running an Ollama model through links.
//!
//! Before the model server starts for an Ollama tag, its manifest is read
//! again ([`prepare`], S-19.46), so a tag pulled again since the list was
//! made loads the new file, and links to the model's and the projector's
//! blobs are made, one tag at a time, in the Gateway's own folder
//! `<home>/.runvil/runtime/ollama-links` ([`folder`]): never in Ollama's
//! folder and never as a copy. Each tag has a folder of its own,
//! `<16 hex digits of the Ollama folder>/<16 hex digits of repo:tag>`
//! ([`tag_folder`]), so links for different Ollama folders or tags never
//! collide, even where two names written with `-` read the same
//! (OVERNIGHT-DECISIONS.md, proposed). The links are named
//! `<repo with each / as ->-<tag>.gguf` and `...-mmproj.gguf`.
//!
//! A link is a symbolic link, else a hard link (same drive). It is made
//! beside its place under a temporary name and renamed into place, so it is
//! never seen half-made. A link already there that is the same file as the
//! blob (a hard link included) is kept. When the tag has no projector, an
//! older projector link of that tag is removed (only the link). Every
//! folder from the Gateway's own `.runvil` down (`runtime`, `ollama-links`
//! and both hex folders) must be a folder itself, never a link or junction,
//! each checked before anything is made inside it, so nothing is ever made
//! or removed outside the Gateway's own folder; otherwise the link folder is
//! "unavailable". A folder, or a link or junction to one, at a link's own
//! name is never replaced. Old links are not cleaned up otherwise (S-19.38
//! empties them).

use crate::library::disk::ollama::Tag;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The Gateway's folder of links to Ollama's files, in its `runtime`.
pub(crate) const FOLDER: &str = "ollama-links";

/// S-19.12's message when the model's link cannot be made.
pub(crate) const NO_MODEL_LINK: &str = "Invalid Ollama manifest: could not materialize model blob";
/// S-19.12's message when the projector's link cannot be made.
pub(crate) const NO_PROJECTOR_LINK: &str =
    "Invalid Ollama manifest: could not materialize projector blob";
/// S-19.12's message when the link folder cannot be used.
pub(crate) const NO_LINK_FOLDER: &str = "Invalid Ollama manifest: link directory is unavailable";

/// The links one tag's load starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Made {
    /// The model's link.
    pub(crate) model: PathBuf,
    /// The projector's link.
    pub(crate) projector: Option<PathBuf>,
}

/// `<runtime>/ollama-links`, the Gateway's own folder of links.
pub(crate) fn folder(runtime: &Path) -> PathBuf {
    runtime.join(FOLDER)
}

/// The first 16 hex digits of `text`'s SHA-256.
fn hex16(text: &str) -> String {
    let digest = crate::log::digest::sha256(text.as_bytes());
    crate::log::digest::hex_encode(&digest[..8])
}

/// The folder of `tag`'s links in the link folder `links`: named by the
/// Ollama folder (written one way: `\` as `/`, in lower case on Windows),
/// then by `repo:tag`.
pub(crate) fn tag_folder(links: &Path, tag: &Tag) -> PathBuf {
    let mut ollama = tag.folder.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        ollama = ollama.to_lowercase();
    }
    links
        .join(hex16(&ollama))
        .join(hex16(&format!("{}:{}", tag.repo, tag.tag)))
}

/// The name of `tag`'s model link, `<repo with each / as ->-<tag>.gguf`.
pub(crate) fn link_name(tag: &Tag) -> String {
    format!("{}-{}.gguf", tag.repo.replace('/', "-"), tag.tag)
}

/// The name of `tag`'s projector link, `<...>-mmproj.gguf`.
fn projector_name(tag: &Tag) -> String {
    format!("{}-{}-mmproj.gguf", tag.repo.replace('/', "-"), tag.tag)
}

/// Whether `a` and `b` are the same file (where links lead; a hard link
/// is the same file as its other names).
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (identity::of(a), identity::of(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Makes each folder from the Gateway's own state folder (`.runvil`, two
/// above `links`) down to `tag_folder`, one at a time, each checked to be a
/// folder itself, never a link or junction, before anything is made inside
/// it.
fn own_folders(links: &Path, tag_folder: &Path) -> Result<(), &'static str> {
    let state = links
        .parent()
        .and_then(Path::parent)
        .ok_or(NO_LINK_FOLDER)?;
    let below = tag_folder.strip_prefix(state).map_err(|_| NO_LINK_FOLDER)?;
    let mut place = state.to_path_buf();
    for part in std::iter::once(None).chain(below.components().map(Some)) {
        if let Some(part) = part {
            place.push(part);
        }
        // Makes only the last part, its folder already checked; an existing
        // link or junction fails here and is then refused below.
        let _ = fs::create_dir(&place);
        let real = fs::symlink_metadata(&place)
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
        if !real {
            return Err(NO_LINK_FOLDER);
        }
    }
    Ok(())
}

/// Puts a link to `blob` at `place` (in a folder of the Gateway's own),
/// unless one that is the same file is there already.
fn link(blob: &Path, place: &Path) -> Result<(), ()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !fs::metadata(blob).is_ok_and(|meta| meta.is_file()) {
        return Err(());
    }
    let blob = std::path::absolute(blob).map_err(|_| ())?;
    if let Ok(meta) = fs::symlink_metadata(place) {
        // A folder, or a link or junction to one, is never replaced.
        #[cfg(windows)]
        let folder_link = std::os::windows::fs::FileTypeExt::is_symlink_dir(&meta.file_type());
        #[cfg(not(windows))]
        let folder_link =
            meta.file_type().is_symlink() && fs::metadata(place).is_ok_and(|meta| meta.is_dir());
        if meta.is_dir() || folder_link {
            return Err(());
        }
        let kept = if meta.file_type().is_symlink() {
            fs::read_link(place).is_ok_and(|target| target == blob)
        } else {
            same_file(place, &blob)
        };
        if kept {
            return Ok(());
        }
    }
    let count = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let mut name = place.file_name().ok_or(())?.to_os_string();
    name.push(format!(".{}-{count}.rv-tmp", std::process::id()));
    let temporary = place.with_file_name(name);
    let _ = fs::remove_file(&temporary);
    #[cfg(windows)]
    let symbolic = std::os::windows::fs::symlink_file(&blob, &temporary);
    #[cfg(not(windows))]
    let symbolic = std::os::unix::fs::symlink(&blob, &temporary);
    if symbolic.is_err() {
        fs::hard_link(&blob, &temporary).map_err(|_| ())?;
    }
    fs::rename(&temporary, place).map_err(|_| {
        let _ = fs::remove_file(&temporary);
    })
}

/// Makes `tag`'s links in `links` to its model's blob `model` and its
/// projector's blob `projector`.
pub(crate) fn make(
    links: &Path,
    tag: &Tag,
    model: &Path,
    projector: Option<&Path>,
) -> Result<Made, &'static str> {
    let folder = tag_folder(links, tag);
    own_folders(links, &folder)?;
    let model_link = folder.join(link_name(tag));
    link(model, &model_link).map_err(|()| NO_MODEL_LINK)?;
    let projector_link = folder.join(projector_name(tag));
    match projector {
        Some(projector) => link(projector, &projector_link).map_err(|()| NO_PROJECTOR_LINK)?,
        None => {
            // Only the link itself: the folder is the Gateway's own.
            if fs::symlink_metadata(&projector_link).is_ok_and(|meta| !meta.is_dir())
                && let Err(error) = fs::remove_file(&projector_link)
            {
                tracing::warn!(
                    "an old projector link {} could not be removed: {error}",
                    projector_link.display()
                );
            }
        }
    }
    Ok(Made {
        model: model_link,
        projector: projector.map(|_| projector_link),
    })
}

/// A file's identity: its volume and its number on it.
#[cfg(windows)]
mod identity {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, GetFileInformationByHandle,
    };

    /// The identity of the file at `path` (where links lead), opened only
    /// to read its attributes, sharing everything (nothing is locked).
    #[expect(
        unsafe_code,
        reason = "a file's identity is read only through the Windows API (windows-sys)"
    )]
    pub(super) fn of(path: &Path) -> Option<(u32, u64)> {
        let file = OpenOptions::new()
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .open(path)
            .ok()?;
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is open for the call; `info` is a valid
        // BY_HANDLE_FILE_INFORMATION that lives through it.
        let read = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
        (read != 0).then(|| {
            let index = (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow);
            (info.dwVolumeSerialNumber, index)
        })
    }
}

/// A file's identity: its device and its number on it.
#[cfg(not(windows))]
mod identity {
    use std::os::unix::fs::MetadataExt as _;
    use std::path::Path;

    /// The identity of the file at `path` (where links lead).
    pub(super) fn of(path: &Path) -> Option<(u64, u64)> {
        std::fs::metadata(path)
            .ok()
            .map(|meta| (meta.dev(), meta.ino()))
    }
}

/// Reads `tag`'s manifest again (S-19.46) and makes its links in `links`
/// (S-19.12), one tag at a time.
pub(crate) fn prepare(links: &Path, tag: &Tag) -> Result<Made, &'static str> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let files = crate::library::disk::ollama::read(tag).ok_or(NO_MODEL_LINK)?;
    make(links, tag, &files.model, files.projector.as_deref())
}

#[cfg(test)]
#[path = "links-tests.rs"]
mod tests;
