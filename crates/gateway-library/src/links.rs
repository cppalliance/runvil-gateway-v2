//! `S-19.12` and `S-19.46`: materializing `<runtime>/ollama-links` symbolic or
//! hard links to Ollama GGUF and projector blobs before starting `llama-server`.

use crate::disk::ollama::{self, Tag};
use gateway_platform::{file_identity, hex_encode, sha256};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

pub(crate) const FOLDER: &str = "ollama-links";
pub(crate) const NO_MODEL_LINK: &str = "Invalid Ollama manifest: could not materialize model blob";
pub(crate) const NO_PROJECTOR_LINK: &str =
    "Invalid Ollama manifest: could not materialize projector blob";
pub(crate) const NO_LINK_FOLDER: &str = "Invalid Ollama manifest: link directory is unavailable";

/// Materialized model and optional projector link paths for an Ollama tag.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// Model `.gguf` link path.
    pub model: PathBuf,
    /// Optional multimodal projector `.gguf` link path.
    pub projector: Option<PathBuf>,
}

/// Returns `<runtime>/ollama-links`.
#[must_use]
pub fn folder(runtime: &Path) -> PathBuf {
    runtime.join(FOLDER)
}

fn hex16(text: &str) -> String {
    let digest = sha256(text.as_bytes());
    hex_encode(&digest[..8])
}

pub(crate) fn tag_folder(links: &Path, tag: &Tag) -> PathBuf {
    let mut ollama = tag.folder.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        ollama = ollama.to_lowercase();
    }
    links
        .join(hex16(&ollama))
        .join(hex16(&format!("{}:{}", tag.repo, tag.tag)))
}

pub(crate) fn link_name(tag: &Tag) -> String {
    format!("{}-{}.gguf", tag.repo.replace('/', "-"), tag.tag)
}

fn projector_name(tag: &Tag) -> String {
    format!("{}-{}-mmproj.gguf", tag.repo.replace('/', "-"), tag.tag)
}

pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (file_identity(a), file_identity(b)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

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
        let _ = fs::create_dir(&place);
        let real = fs::symlink_metadata(&place)
            .is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink());
        if !real {
            return Err(NO_LINK_FOLDER);
        }
    }
    Ok(())
}

fn link(blob: &Path, place: &Path) -> Result<(), ()> {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    if !fs::metadata(blob).is_ok_and(|meta| meta.is_file()) {
        return Err(());
    }
    let blob = std::path::absolute(blob).map_err(|_| ())?;
    if let Ok(meta) = fs::symlink_metadata(place) {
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

/// Re-reads `tag`'s Ollama manifest and materializes its links in
/// `links`, serialized one tag at a time.
///
/// # Errors
/// Returns [`crate::LibraryError::OllamaLinks`] if the manifest or link folder
/// is invalid or unavailable.
pub fn prepare(links: &Path, tag: &Tag) -> Result<Made, crate::LibraryError> {
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    let _one = ONE_AT_A_TIME.lock().unwrap_or_else(PoisonError::into_inner);
    let files = ollama::read(tag).ok_or(crate::LibraryError::OllamaLinks {
        message: NO_MODEL_LINK,
    })?;
    make(links, tag, &files.model, files.projector.as_deref())
        .map_err(|message| crate::LibraryError::OllamaLinks { message })
}

#[cfg(test)]
#[path = "links-tests.rs"]
mod tests;
