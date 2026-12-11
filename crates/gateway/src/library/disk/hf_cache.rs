//! The GGUF models in the Hugging Face cache (S-19.6), only ever read:
//! nothing in the cache is created, written, renamed, locked or deleted,
//! and Hugging Face is never asked.
//!
//! - **Repos:** the cache folder's entries in name order, at most
//!   [`ENTRIES`] looked at, that are folders (not links) named
//!   `models--<owner>--<name>` with a valid repo name (S-17.17's rule).
//! - **Snapshot:** the folder in `<repo>/snapshots` modified last (on a
//!   tie, the greater path); older snapshots are not listed.
//! - **Versions:** the `.gguf` files under the snapshot, labelled into
//!   versions by S-17.16's rules ([`grouped`]); a split model missing a
//!   part is left out. Each version's projector is S-17.16's choice among
//!   the snapshot's projectors.
//!
//! A snapshot's files are usually links to the cache's blobs: a link is
//! read where it leads (its size), but a folder reached through a link is
//! never entered. As a safety net, each folder inside a snapshot gives at
//! most [`ENTRIES`] entries and is walked at most [`DEPTH`] folders down.
//! A cache whose text names another computer or a device (S-2.18), or that
//! is in another app's private folder, a system folder or a credential
//! folder (S-2.19), is never read ([`readable`], checked when the library
//! is made). A link, the cache folder itself included, is judged from its
//! target's text before it is followed (`super::links`).

use crate::download::list::RepoFile;
use crate::download::pick;
use crate::download::pick::is_safe_path;
use crate::download::record::inside;
use crate::hf::search::grouped;
use crate::hf::search::repo_part;
use crate::library::disk::followable;
use crate::library::disk::is_real_folder;
use crate::library::disk::plain_below;
use crate::settings::is_network_path;
use crate::settings::protected::credential_folder;
use crate::settings::protected::is_private;
use crate::settings::protected::system_folder;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
/// The most entries of the cache folder looked at (S-19.6), and of each
/// folder inside a snapshot.
pub(crate) const ENTRIES: usize = 2_000;

/// How many folders down a snapshot is walked (a safety net; the spec says
/// "at any depth", and real repos use one or two).
const DEPTH: usize = 16;

/// One version found in the cache, with every file there.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CacheVersion {
    /// The repo's owner, as the folder spells it.
    pub(crate) org: String,
    /// The repo's own name, as the folder spells it.
    pub(crate) repo: String,
    /// The version's label (S-17.16).
    pub(crate) label: String,
    /// Its model files in the snapshot, first file first.
    pub(crate) files: Vec<PathBuf>,
    /// The snapshot's projector, when it has one (S-17.16).
    pub(crate) projector: Option<PathBuf>,
    /// Every file's size added up, the projector's included.
    pub(crate) size: u64,
    /// The snapshot folder it was found in.
    pub(crate) snapshot: PathBuf,
}

impl CacheVersion {
    /// `<org>/<repo>:<label>` (S-9.8).
    pub(crate) fn name(&self) -> String {
        format!("{}/{}:{}", self.org, self.repo, self.label)
    }

    /// The model files, then the projector.
    pub(crate) fn all_files(&self) -> Vec<PathBuf> {
        self.files
            .iter()
            .chain(self.projector.as_ref())
            .cloned()
            .collect()
    }
}

/// Whether the cache at `cache` may be read: its text names no other
/// computer or device (S-2.18), and it is not in another app's private
/// folder, a system folder or a credential or configuration folder (S-2.19,
/// as S-2.17 checks a cache; the system's variables read through `var`).
pub(crate) fn readable(cache: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> bool {
    !is_network_path(&cache.to_string_lossy())
        && !is_private(cache)
        && !credential_folder(cache)
        && system_folder(cache, var).is_none()
}

/// The names of `folder`'s entries in name order, at most [`ENTRIES`];
/// names that are not Unicode are left out.
fn names(folder: &Path) -> Vec<String> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    names.truncate(ENTRIES);
    names
}

/// The owner and name of the repo whose cache folder is named `folder`:
/// `models--<owner>--<name>`, each part valid (S-17.17).
fn repo_of(folder: &str) -> Option<(String, String)> {
    let rest = folder.strip_prefix("models--")?;
    let parts: Vec<&str> = rest.split("--").collect();
    match parts.as_slice() {
        [owner, name] if repo_part(owner) && repo_part(name) => {
            Some(((*owner).to_owned(), (*name).to_owned()))
        }
        _ => None,
    }
}

/// The snapshot of `repo_dir` modified last, on a tie the greater path; a
/// `snapshots` folder that is a link or junction is never entered.
pub(crate) fn newest_snapshot(repo_dir: &Path) -> Option<PathBuf> {
    let snapshots = repo_dir.join("snapshots");
    if !is_real_folder(&snapshots) {
        return None;
    }
    names(&snapshots)
        .into_iter()
        .map(|name| snapshots.join(name))
        .filter_map(|place| {
            let meta = fs::symlink_metadata(&place).ok()?;
            meta.is_dir().then(|| {
                let modified = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
                (modified, place)
            })
        })
        .max()
        .map(|(_, place)| place)
}

/// The `.gguf` files under `folder`, in name order, as paths below
/// `prefix` with their sizes (a link's where it leads).
fn gguf_files(folder: &Path, prefix: &str, depth: usize, found: &mut Vec<RepoFile>) {
    for name in names(folder) {
        let place = folder.join(&name);
        let path = format!("{prefix}{name}");
        let Ok(meta) = fs::symlink_metadata(&place) else {
            continue;
        };
        if meta.is_dir() {
            if depth < DEPTH {
                gguf_files(&place, &format!("{path}/"), depth + 1, found);
            }
            continue;
        }
        // macOS metadata files are left out of every list (S-19.45).
        let gguf = !crate::library::browse::is_metadata(&name)
            && Path::new(&name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("gguf"));
        // A link is judged before it is followed (S-2.18, S-2.19).
        let judged = !meta.file_type().is_symlink() || followable(&place);
        if gguf
            && judged
            && let Ok(target) = fs::metadata(&place)
            && target.is_file()
        {
            found.push(RepoFile {
                path,
                size: target.len(),
                sha256: None,
            });
        }
    }
}

/// The versions in the snapshot `snapshot` of `org/repo` (S-19.6).
fn snapshot_versions(org: &str, repo: &str, snapshot: &Path) -> Vec<CacheVersion> {
    let mut files = Vec::new();
    gguf_files(snapshot, "", 0, &mut files);
    if files.is_empty() {
        return Vec::new();
    }
    let projector = pick::projector(&files).cloned();
    grouped(&files)
        .into_iter()
        .map(|(label, picked)| CacheVersion {
            org: org.to_owned(),
            repo: repo.to_owned(),
            label,
            files: picked
                .iter()
                .map(|file| inside(snapshot, &file.path))
                .collect(),
            projector: projector.as_ref().map(|file| inside(snapshot, &file.path)),
            size: picked
                .iter()
                .chain(projector.as_ref())
                .fold(0u64, |sum, file| sum.saturating_add(file.size)),
            snapshot: snapshot.to_path_buf(),
        })
        .collect()
}

/// The name of the blob the snapshot file `place` links to, when it is a
/// link and that name is 64 hexadecimal digits (a copy's identity, S-17.18).
fn blob_identity(place: &Path) -> Option<String> {
    blob_identity_of(&fs::read_link(place).ok()?)
}

/// The identity a link stored as `target` gives its copy: the target's last
/// part when it is 64 hexadecimal digits (a blob's SHA-256), read as text.
pub(crate) fn blob_identity_of(target: &Path) -> Option<String> {
    let name = target.file_name()?.to_str()?;
    (name.len() == 64 && name.bytes().all(|byte| byte.is_ascii_hexdigit())).then(|| name.to_owned())
}

/// Whether a copy whose identity is `known` counts for a file listed with
/// the SHA-256 `listed` (S-17.18): only a different known SHA-256 keeps it
/// from counting.
pub(crate) fn counts(listed: Option<&str>, known: Option<&str>) -> bool {
    match (listed, known) {
        (Some(listed), Some(known)) => known.eq_ignore_ascii_case(listed),
        _ => true,
    }
}

/// S-17.18's counted copy of the listed file `path` of the repo
/// `(org, repo)` in the cache at `cache`, only ever read: a file of exactly
/// `size` bytes at `models--<org>--<repo>/snapshots/<any snapshot>/<path>`
/// (snapshots in name order), not known to be another version: when
/// `sha256` is given and the copy's identity (its blob's name) is a
/// different SHA-256, it does not count. A link is judged before it is
/// followed.
pub(crate) fn cache_copy(
    cache: &Path,
    (org, repo): (&str, &str),
    path: &str,
    size: u64,
    sha256: Option<&str>,
) -> Option<PathBuf> {
    if !is_safe_path(path) || !repo_part(org) || !repo_part(repo) || !followable(cache) {
        return None;
    }
    let repo_dir = cache.join(format!("models--{org}--{repo}"));
    if !is_real_folder(&repo_dir) {
        return None;
    }
    let snapshots = repo_dir.join("snapshots");
    if !is_real_folder(&snapshots) {
        return None;
    }
    names(&snapshots)
        .into_iter()
        .map(|name| snapshots.join(name))
        .filter(|snapshot| is_real_folder(snapshot) && plain_below(snapshot, path))
        .map(|snapshot| inside(&snapshot, path))
        .find(|place| {
            // Every link on the way judged first ([`plain_below`]: no
            // folder link at all, the file's own link followable).
            let link = fs::symlink_metadata(place).is_ok_and(|meta| meta.file_type().is_symlink());
            let sized = fs::metadata(place).is_ok_and(|meta| meta.is_file() && meta.len() == size);
            let known = link.then(|| blob_identity(place)).flatten();
            sized && counts(sha256, known.as_deref())
        })
}

/// Every version in the cache at `cache`, repo by repo in name order
/// (S-19.6); nothing when the cache may not be read.
pub(crate) fn versions(cache: &Path) -> Vec<CacheVersion> {
    if !followable(cache) {
        return Vec::new();
    }
    let mut found = Vec::new();
    for name in names(cache) {
        let Some((org, repo)) = repo_of(&name) else {
            continue;
        };
        let repo_dir = cache.join(&name);
        if !is_real_folder(&repo_dir) {
            continue;
        }
        if let Some(snapshot) = newest_snapshot(&repo_dir) {
            found.extend(snapshot_versions(&org, &repo, &snapshot));
        }
    }
    found
}

#[cfg(test)]
#[path = "hf_cache-tests.rs"]
pub(crate) mod tests;
