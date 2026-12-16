//! Download `.runvil-<QUANT>.json` records, `.runvil-<QUANT>.cancelled` marks,
//! and local copy counting with closure-injected Hugging Face cache lookup.

use crate::fetch::part_path;
use crate::list::RepoFile;
use gateway_platform::atomic_save as save;
use serde::{Deserialize, Serialize};
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_RECORD_BYTES: u64 = 1024 * 1024;
const MAX_MARK_SCAN_ENTRIES: usize = 2_000;

/// One file entry recorded inside `.runvil-<QUANT>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordFile {
    /// Repository-relative `/` path.
    pub path: String,
    /// Size in bytes.
    pub size: u64,
    /// Listed SHA-256 hex digest, if known.
    pub sha256: Option<String>,
}

/// Completed download record (`.runvil-<QUANT>.json`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    /// Model GGUF files in order.
    pub model: Vec<RecordFile>,
    /// Optional vision projector GGUF file.
    pub mmproj: Option<RecordFile>,
    /// Optional helper files (empty in MVP).
    pub helpers: Vec<RecordFile>,
}

pub(crate) fn record_path(repo_dir: &Path, quant: &str) -> PathBuf {
    repo_dir.join(format!(".runvil-{quant}.json"))
}

fn listed(file: &RepoFile) -> RecordFile {
    RecordFile {
        path: file.path.clone(),
        size: file.size,
        sha256: file.sha256.clone(),
    }
}

/// Atomically writes `.runvil-<quant>.json` inside `repo_dir` (best-effort;
/// failures are debug-logged).
pub fn write(repo_dir: &Path, quant: &str, files: &[RepoFile], mmproj: Option<&RepoFile>) {
    let record = Record {
        model: files.iter().map(listed).collect(),
        mmproj: mmproj.map(listed),
        helpers: Vec::new(),
    };
    let path = record_path(repo_dir, quant);
    let written = serde_json::to_vec_pretty(&record)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            fs::create_dir_all(repo_dir).map_err(|error| error.to_string())?;
            save(&path, &bytes).map_err(|error| error.to_string())
        });
    if let Err(error) = written {
        tracing::debug!(
            "cannot write the download record {}: {error}",
            path.display()
        );
    }
}

fn records(repo_dir: &Path) -> Vec<Record> {
    let Ok(entries) = fs::read_dir(repo_dir) else {
        return Vec::new();
    };
    let mut found: Vec<(SystemTime, Record)> = entries
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(".runvil-")
                && Path::new(&name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
        })
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            if !meta.is_file() || meta.len() > MAX_RECORD_BYTES {
                return None;
            }
            let modified = meta.modified().ok()?;
            let record = serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
            Some((modified, record))
        })
        .collect();
    found.sort_by_key(|(modified, _)| std::cmp::Reverse(*modified));
    found.into_iter().map(|(_, record)| record).collect()
}

/// Joins a `/`-separated repository `path` (which must satisfy
/// [`crate::pick::is_safe_path`]) onto `folder`.
#[must_use]
pub fn inside(folder: &Path, path: &str) -> PathBuf {
    debug_assert!(
        crate::pick::is_safe_path(path),
        "repository path passed to `inside` must satisfy `is_safe_path`: {path}"
    );
    path.split('/')
        .fold(folder.to_path_buf(), |place, part| place.join(part))
}

type CacheLookup<'a> = dyn Fn(&RepoFile) -> bool + 'a;

/// Local copies of one repository's files in `<models>/<org>/<repo>` plus an
/// optional caller-supplied Hugging Face cache lookup closure.
pub struct Copies<'a> {
    repo_dir: PathBuf,
    records: Vec<Record>,
    in_cache: Option<&'a CacheLookup<'a>>,
}

impl fmt::Debug for Copies<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Copies")
            .field("repo_dir", &self.repo_dir)
            .field("records", &self.records)
            .field("has_cache_lookup", &self.in_cache.is_some())
            .finish()
    }
}

impl Copies<'static> {
    /// Reads all `.runvil-*.json` records in `repo_dir` once.
    #[must_use]
    pub fn read(repo_dir: &Path) -> Self {
        Self {
            repo_dir: repo_dir.to_path_buf(),
            records: records(repo_dir),
            in_cache: None,
        }
    }
}

impl Copies<'_> {
    /// Attaches a closure checking whether a [`RepoFile`] has a valid counted
    /// copy in the external Hugging Face cache (`gateway-library` supplies this
    /// so `gateway-hf` stays independent of cache layout details).
    #[must_use]
    pub fn with_cache_lookup<'b>(self, lookup: &'b CacheLookup<'b>) -> Copies<'b> {
        Copies {
            repo_dir: self.repo_dir,
            records: self.records,
            in_cache: Some(lookup),
        }
    }

    /// Repository folder `<models>/<org>/<repo>`.
    pub(crate) fn repo_dir(&self) -> &Path {
        &self.repo_dir
    }

    /// Size of the file at `path` inside `repo_dir`, if present as a regular file.
    pub(crate) fn size(&self, path: &str) -> Option<u64> {
        fs::metadata(inside(&self.repo_dir, path))
            .ok()
            .filter(fs::Metadata::is_file)
            .map(|meta| meta.len())
    }

    /// SHA-256 recorded for `(path, size)` in the newest `.runvil-*.json`
    /// record, if any.
    pub(crate) fn identity(&self, path: &str, size: u64) -> Option<&str> {
        self.records
            .iter()
            .find_map(|record| {
                record
                    .model
                    .iter()
                    .chain(&record.mmproj)
                    .chain(&record.helpers)
                    .find(|known| known.path == path && known.size == size)
            })
            .and_then(|known| known.sha256.as_deref())
    }

    /// Whether `file` has a counted copy in `repo_dir` or via the injected
    /// Hugging Face cache lookup.
    #[must_use]
    pub fn counted(&self, file: &RepoFile) -> bool {
        let here = self.size(&file.path) == Some(file.size)
            && match (&file.sha256, self.identity(&file.path, file.size)) {
                (Some(listed), Some(known)) => known.eq_ignore_ascii_case(listed),
                _ => true,
            };
        here || self.in_cache.is_some_and(|lookup| lookup(file))
    }
}

/// Whether `file` has a counted copy in `repo_dir` (models folder only).
#[must_use]
pub fn has_counted_copy(repo_dir: &Path, file: &RepoFile) -> bool {
    Copies::read(repo_dir).counted(file)
}

#[derive(Debug, Serialize)]
struct Mark<'a> {
    format: u32,
    repo: &'a str,
    quant: &'a str,
    transport: &'static str,
    cancelled_at: u64,
}

pub(crate) fn mark_path(repo_dir: &Path, quant: &str) -> PathBuf {
    repo_dir.join(format!(".runvil-{quant}.cancelled"))
}

pub(crate) fn transport(repo_dir: &Path, files: &[RepoFile]) -> &'static str {
    let has = |end: &str| {
        files.iter().any(|file| {
            let mut name = inside(repo_dir, &file.path).into_os_string();
            name.push(end);
            Path::new(&name).is_file()
        })
    };
    let plain = files
        .iter()
        .any(|file| part_path(&inside(repo_dir, &file.path)).is_file());
    if plain || !has(".xet.part") {
        "http"
    } else {
        "xet"
    }
}

/// Whether `repo_dir` holds a `.runvil-<quant>.cancelled` mark (case-insensitive,
/// ignoring macOS `.DS_Store` / `._*` sidecars before scanning up to 2,000
/// directory entries).
#[must_use]
pub fn has_mark(repo_dir: &Path, quant: &str) -> bool {
    let mark = format!(".runvil-{quant}.cancelled").to_ascii_lowercase();
    let Ok(entries) = fs::read_dir(repo_dir) else {
        return false;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !name.starts_with("._") && name != ".DS_Store")
        .collect();
    names.sort_unstable();
    names.truncate(MAX_MARK_SCAN_ENTRIES);
    names.iter().any(|name| name.to_ascii_lowercase() == mark)
}

/// Atomically writes a `.runvil-<quant>.cancelled` mark in `repo_dir`.
pub fn write_mark(repo_dir: &Path, repo: &str, quant: &str, files: &[RepoFile]) {
    let mark = Mark {
        format: 1,
        repo,
        quant,
        transport: transport(repo_dir, files),
        cancelled_at: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |since| since.as_secs()),
    };
    let path = mark_path(repo_dir, quant);
    let written = serde_json::to_vec(&mark)
        .map_err(|error| error.to_string())
        .and_then(|bytes| {
            fs::create_dir_all(repo_dir).map_err(|error| error.to_string())?;
            save(&path, &bytes).map_err(|error| error.to_string())
        });
    if let Err(error) = written {
        tracing::warn!("cannot write the download mark {}: {error}", path.display());
    }
}

/// Removes any `.runvil-<quant>.cancelled` mark in `repo_dir` (case-insensitive).
pub fn remove(repo_dir: &Path, quant: &str) {
    let wanted = format!(".runvil-{quant}.cancelled").to_ascii_lowercase();
    let Ok(entries) = fs::read_dir(repo_dir) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name().to_string_lossy().to_ascii_lowercase() == wanted
            && let Err(error) = fs::remove_file(entry.path())
        {
            tracing::warn!(
                "cannot remove the download mark {}: {error}",
                entry.path().display()
            );
        }
    }
}

#[cfg(test)]
#[path = "record-mark-tests.rs"]
mod mark_tests;
