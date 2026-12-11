//! The download record (S-18.6) and which listed files already have a
//! counted copy in the models folder (S-17.18).
//!
//! Once every file of a version is on the computer, the Gateway writes
//! `<models>/<org>/<repo>/.runvil-<QUANT>.json` as indented JSON: `{"model":
//! [{"path", "size", "sha256"}, ...], "mmproj": {"path", "size", "sha256"}
//! or null, "helpers": []}` (helper files, S-15.27, are not fetched yet),
//! through a new file and a rename ([`save`]), so a stop half-way never
//! leaves half a record. A failure to write it is ignored. A listed file has a counted copy when a
//! file of exactly its listed size is at `<models>/<org>/<repo>/<path>` and
//! is not known to be another version: when the list gives a SHA-256 and the
//! newest record (by its file's modification time) that names that path at
//! that size gives a different one, it does not count. The version list and
//! the library also count copies in the Hugging Face cache
//! ([`Copies::with_cache`], S-17.18); downloads do not yet (S-18.2).

use crate::download::list::RepoFile;
use crate::library::disk::hf_cache::cache_copy;
use serde::Deserialize;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;
/// One file in a record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RecordFile {
    /// Its path in the repo.
    pub(crate) path: String,
    /// Its size in bytes.
    pub(crate) size: u64,
    /// The listed SHA-256, or null.
    pub(crate) sha256: Option<String>,
}

/// A version's download record (S-18.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Record {
    /// The model files.
    pub(crate) model: Vec<RecordFile>,
    /// The projector a download brought, or null.
    pub(crate) mmproj: Option<RecordFile>,
    /// The helper files; always empty in the MVP.
    pub(crate) helpers: Vec<RecordFile>,
}

/// `.runvil-<quant>.json` in `repo_dir`.
pub(crate) fn record_path(repo_dir: &Path, quant: &str) -> PathBuf {
    repo_dir.join(format!(".runvil-{quant}.json"))
}

/// `file` as a record lists it.
fn listed(file: &RepoFile) -> RecordFile {
    RecordFile {
        path: file.path.clone(),
        size: file.size,
        sha256: file.sha256.clone(),
    }
}

/// Writes a file through a new file beside it and a rename, the one safe
/// save the Gateway uses for its records and marks.
pub(crate) use crate::discovery::save;
/// Writes the record of the model `files` and the projector `mmproj` for
/// `quant` in `repo_dir`, making the folder; a failure is only logged
/// (S-18.6).
pub(crate) fn write(repo_dir: &Path, quant: &str, files: &[RepoFile], mmproj: Option<&RepoFile>) {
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

/// Every record in `repo_dir`, newest first by modification time.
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
            // Records are small; a larger file is not one.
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

/// The largest file read as a record.
const MAX_RECORD_BYTES: u64 = 1024 * 1024;

/// `path` (with `/`) inside `folder`.
pub(crate) fn inside(folder: &Path, path: &str) -> PathBuf {
    path.split('/')
        .fold(folder.to_path_buf(), |place, part| place.join(part))
}

/// The copies of one repo's files (S-17.18): in its folder of the models
/// folder, with its records read once, then, when given, in the Hugging
/// Face cache (only read).
#[derive(Debug)]
pub(crate) struct Copies {
    repo_dir: PathBuf,
    records: Vec<Record>,
    /// The Hugging Face cache, with the repo's owner and name.
    cache: Option<(PathBuf, String, String)>,
}

impl Copies {
    /// The copies in `repo_dir`.
    pub(crate) fn read(repo_dir: &Path) -> Self {
        Self {
            repo_dir: repo_dir.to_path_buf(),
            records: records(repo_dir),
            cache: None,
        }
    }

    /// The same copies, also counting those of `org/repo` in the Hugging
    /// Face cache `cache`, when given (S-17.18: the models folder first,
    /// then each snapshot).
    #[must_use]
    pub(crate) fn with_cache(mut self, cache: Option<&Path>, org: &str, repo: &str) -> Self {
        self.cache = cache.map(|cache| (cache.to_path_buf(), org.to_owned(), repo.to_owned()));
        self
    }

    /// The repo's folder.
    pub(crate) fn repo_dir(&self) -> &Path {
        &self.repo_dir
    }

    /// The size of the file at `path` in the repo's folder, when one is
    /// there.
    pub(crate) fn size(&self, path: &str) -> Option<u64> {
        fs::metadata(inside(&self.repo_dir, path))
            .ok()
            .filter(fs::Metadata::is_file)
            .map(|meta| meta.len())
    }

    /// The identity of a copy of `size` bytes at `path`: the SHA-256 the
    /// newest record listing that path at that size gives, or `None` when
    /// it gives none or no record lists it (the copy is then known only by
    /// its size).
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

    /// Whether `file` has a counted copy: a file of exactly its listed size
    /// at its path, not known to be another version, in the models folder,
    /// else in the Hugging Face cache when given.
    pub(crate) fn counted(&self, file: &RepoFile) -> bool {
        let here = self.size(&file.path) == Some(file.size)
            && match (&file.sha256, self.identity(&file.path, file.size)) {
                (Some(listed), Some(known)) => known.eq_ignore_ascii_case(listed),
                _ => true,
            };
        here || self.cache.as_ref().is_some_and(|(cache, org, repo)| {
            cache_copy(
                cache,
                (org, repo),
                &file.path,
                file.size,
                file.sha256.as_deref(),
            )
            .is_some()
        })
    }
}

/// Whether `file` has a counted copy in `repo_dir` (S-17.18, models folder
/// only).
pub(crate) fn has_counted_copy(repo_dir: &Path, file: &RepoFile) -> bool {
    Copies::read(repo_dir).counted(file)
}

use crate::download::fetch::part_path;
use std::time::UNIX_EPOCH;
/// The mark as written.
#[derive(Debug, Serialize)]
struct Mark<'a> {
    format: u32,
    repo: &'a str,
    quant: &'a str,
    transport: &'static str,
    cancelled_at: u64,
}

/// `.runvil-<quant>.cancelled` in `repo_dir`.
pub(crate) fn mark_path(repo_dir: &Path, quant: &str) -> PathBuf {
    repo_dir.join(format!(".runvil-{quant}.cancelled"))
}

/// The transport of an unfinished download of the version `files` in
/// `repo_dir` (S-18.29).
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

/// Writes the mark of `repo`'s version `quant`, whose own files are
/// `files` (empty when not known yet), in `repo_dir`, making the folder; a
/// failure is only logged.
pub(crate) fn write_mark(repo_dir: &Path, repo: &str, quant: &str, files: &[RepoFile]) {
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

/// Removes every mark of the version `quant` in `repo_dir`, its name in
/// any letter case (S-18.29); a failure is only logged.
pub(crate) fn remove(repo_dir: &Path, quant: &str) {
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
