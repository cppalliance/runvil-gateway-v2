//! The versions the Gateway downloaded into its models folder (S-19.7):
//! each download record `<models>/<org>/<repo>/.runvil-<QUANT>.json`
//! (S-18.6) whose files all have a copy there is a model named
//! `<org>/<repo>:<QUANT>`, with the projector the record lists. A version
//! with a download mark (`.runvil-<QUANT>.cancelled`, any letter case,
//! S-18.29) is not listed.
//!
//! A version a `[[local_model]]` entry names by its `source` is looked up
//! the same way, and, when it has no record, by S-17.16's rules on the
//! `.gguf` files in its repo's folder, as the download picks them.
//!
//! The folders are only read, and only so far: at most [`ENTRIES`]
//! entries of each folder, and [`DEPTH`] folders down inside a repo's
//! folder. Everything outside the models folder is never read.

use crate::download::list::RepoFile;
use crate::download::pick;
use crate::download::record::Record;
use crate::download::record::RecordFile;
use crate::download::record::inside;
use crate::hf::search::grouped;
use crate::library::disk::hf_cache::cache_copy;
use crate::library::disk::is_real_folder;
use crate::library::disk::plain_below;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// The most entries of one folder looked at.
const ENTRIES: usize = 2_000;

/// How deep inside a repo's folder `.gguf` files are looked for.
const DEPTH: usize = 4;

/// A version with every file on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Version {
    /// The repo's owner.
    pub(crate) org: String,
    /// The repo's name.
    pub(crate) repo: String,
    /// The quant, as the record's file name spells it.
    pub(crate) quant: String,
    /// The model files, first file first.
    pub(crate) files: Vec<PathBuf>,
    /// The projector, when the record lists one (S-9.16: a vision model).
    pub(crate) projector: Option<PathBuf>,
    /// Every file's size added up, the projector's included.
    pub(crate) size: u64,
    /// A file's copy is in the Hugging Face cache (S-17.18, S-19.14).
    pub(crate) in_cache: bool,
}

impl Version {
    /// `org/repo:QUANT`.
    pub(crate) fn name(&self) -> String {
        format!("{}/{}:{}", self.org, self.repo, self.quant)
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

/// The first [`ENTRIES`] names of a folder's entries, in name order; macOS
/// metadata files left out (S-19.45).
fn entries(folder: &Path) -> Vec<String> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| !crate::library::browse::is_metadata(name))
        .collect();
    names.sort_unstable();
    names.truncate(ENTRIES);
    names
}

/// Whether `name` is a valid part of a repo's name.
fn valid_part(name: &str) -> bool {
    pick::parse_source(&format!("{name}/{name}:Q")).is_ok()
}

/// Whether `path`, a file's path in a repo, is safe to look for inside the
/// repo's folder: parts that are not empty, `.` or `..`, and no `\` or
/// `:`.
fn safe_path(path: &str) -> bool {
    path.split('/')
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':']))
}

/// The copy of `file` in `repo_dir`, when it is there at its listed size;
/// else, with the Hugging Face cache `cache`, its copy there as S-17.18
/// finds it (the second value then true).
fn copy(repo_dir: &Path, cache: Option<Cache<'_>>, file: &RecordFile) -> Option<(PathBuf, bool)> {
    if !safe_path(&file.path) {
        return None;
    }
    let place = inside(repo_dir, &file.path);
    if plain_below(repo_dir, &file.path)
        && fs::metadata(&place).is_ok_and(|meta| meta.is_file() && meta.len() == file.size)
    {
        return Some((place, false));
    }
    let (cache, org, repo) = cache?;
    cache_copy(
        cache,
        (org, repo),
        &file.path,
        file.size,
        file.sha256.as_deref(),
    )
    .map(|place| (place, true))
}

/// The Hugging Face cache with a repo's owner and name.
type Cache<'a> = (&'a Path, &'a str, &'a str);

/// The record of `quant` in `repo_dir` (its name in any letter case), with
/// the quant as its file name spells it.
fn record(repo_dir: &Path, quant: &str) -> Option<(String, Record)> {
    let wanted = format!(".runvil-{quant}.json").to_ascii_lowercase();
    let name = entries(repo_dir)
        .into_iter()
        .find(|name| name.to_ascii_lowercase() == wanted)?;
    let spelled = name
        .get(".runvil-".len()..name.len() - ".json".len())?
        .to_owned();
    let bytes = read_small(&repo_dir.join(&name))?;
    Some((spelled, serde_json::from_slice(&bytes).ok()?))
}

/// The record of `org/repo:quant` in `models_dir` as it is named on disk
/// (any letter case), when there is one.
pub(crate) fn record_file(
    models_dir: &Path,
    org: &str,
    repo: &str,
    quant: &str,
) -> Option<PathBuf> {
    if !valid_part(org) || !valid_part(repo) {
        return None;
    }
    let repo_dir = models_dir.join(org).join(repo);
    let wanted = format!(".runvil-{quant}.json").to_ascii_lowercase();
    entries(&repo_dir)
        .into_iter()
        .find(|name| name.to_ascii_lowercase() == wanted)
        .map(|name| repo_dir.join(name))
}

/// The folder of `org/repo` in `models_dir`, when it and its owner's folder
/// are folders themselves: a link or junction is never entered (it could
/// lead into another app's folder or to another computer).
fn repo_folder(models_dir: &Path, org: &str, repo: &str) -> Option<PathBuf> {
    let org_dir = models_dir.join(org);
    let repo_dir = org_dir.join(repo);
    (is_real_folder(&org_dir) && is_real_folder(&repo_dir)).then_some(repo_dir)
}

/// The file at `path` when it is at most 1 MiB, as records are, and not a
/// link.
fn read_small(path: &Path) -> Option<Vec<u8>> {
    let meta = fs::symlink_metadata(path).ok()?;
    (meta.is_file() && meta.len() <= 1024 * 1024)
        .then(|| fs::read(path).ok())
        .flatten()
}

/// Whether `quant` of `repo_dir` has a download mark.
pub(crate) fn marked(repo_dir: &Path, quant: &str) -> bool {
    let mark = format!(".runvil-{quant}.cancelled").to_ascii_lowercase();
    entries(repo_dir)
        .iter()
        .any(|name| name.to_ascii_lowercase() == mark)
}

/// The version `org/repo:quant` in `models_dir` by its record, when every
/// file has a copy (there, or in the Hugging Face cache `cache`) and it has
/// no download mark.
fn by_record(
    models_dir: &Path,
    cache: Option<&Path>,
    org: &str,
    repo: &str,
    quant: &str,
) -> Option<Version> {
    let repo_dir = repo_folder(models_dir, org, repo)?;
    let (spelled, record) = record(&repo_dir, quant)?;
    if record.model.is_empty() || marked(&repo_dir, quant) {
        return None;
    }
    let cache = cache.map(|cache| (cache, org, repo));
    let copies: Vec<(PathBuf, bool)> = record
        .model
        .iter()
        .chain(&record.mmproj)
        .map(|file| copy(&repo_dir, cache, file))
        .collect::<Option<_>>()?;
    let in_cache = copies.iter().any(|(_, in_cache)| *in_cache);
    let mut files: Vec<PathBuf> = copies.into_iter().map(|(place, _)| place).collect();
    let projector = record.mmproj.as_ref().and_then(|_| files.pop());
    let size = record
        .model
        .iter()
        .chain(&record.mmproj)
        .map(|file| file.size)
        .fold(0u64, u64::saturating_add);
    Some(Version {
        org: org.to_owned(),
        repo: repo.to_owned(),
        quant: spelled,
        files,
        projector,
        size,
        in_cache,
    })
}

/// The `.gguf` model files (and, with `projectors`, the projectors) under
/// `folder`, as repo paths below `prefix`.
fn gguf_files(
    folder: &Path,
    (prefix, depth, projectors): (&str, usize, bool),
    found: &mut Vec<RepoFile>,
) {
    for name in entries(folder) {
        let place = folder.join(&name);
        let path = format!("{prefix}{name}");
        let Ok(meta) = fs::symlink_metadata(&place) else {
            continue;
        };
        let wanted = pick::is_model_file(&path) || (projectors && pick::is_projector(&path));
        if meta.is_dir() && depth < DEPTH {
            let below = format!("{path}/");
            gguf_files(&place, (&below, depth + 1, projectors), found);
        } else if meta.is_file() && wanted {
            found.push(RepoFile {
                path,
                size: meta.len(),
                sha256: None,
            });
        }
    }
}

/// The version `org/repo:quant` in `models_dir`: by its record (its copies
/// there, or in the Hugging Face cache `cache` when given, S-17.18), else,
/// with no record, by S-17.16's rules on the repo folder's `.gguf` files.
pub(crate) fn version(
    models_dir: &Path,
    cache: Option<&Path>,
    org: &str,
    repo: &str,
    quant: &str,
) -> Option<Version> {
    if !valid_part(org) || !valid_part(repo) {
        return None;
    }
    let repo_dir = repo_folder(models_dir, org, repo)?;
    if record(&repo_dir, quant).is_some() {
        return by_record(models_dir, cache, org, repo, quant);
    }
    if marked(&repo_dir, quant) {
        return None;
    }
    let mut listed = Vec::new();
    gguf_files(&repo_dir, ("", 0, false), &mut listed);
    let picked = pick::version_files(&listed, quant).ok()?;
    Some(Version {
        org: org.to_owned(),
        repo: repo.to_owned(),
        quant: quant.to_owned(),
        files: picked
            .iter()
            .map(|file| inside(&repo_dir, &file.path))
            .collect(),
        projector: None,
        size: picked
            .iter()
            .map(|file| file.size)
            .fold(0u64, u64::saturating_add),
        in_cache: false,
    })
}

/// The versions of `org/repo` in `repo_dir` that no record names (S-19.7):
/// its GGUF files no record lists (`listed`), labelled into versions by
/// S-17.16's rules, each whose files are all there and whose label is not
/// a recorded quant (`recorded`) nor marked (S-18.29), with S-17.16's
/// projector among the folder's projectors.
fn unrecorded(
    repo_dir: &Path,
    (org, repo): (&str, &str),
    listed: &HashSet<String>,
    recorded: &[String],
) -> Vec<Version> {
    let mut all = Vec::new();
    gguf_files(repo_dir, ("", 0, true), &mut all);
    let projector = pick::projector(&all).cloned();
    let free: Vec<RepoFile> = all
        .into_iter()
        .filter(|file| pick::is_model_file(&file.path) && !listed.contains(&file.path))
        .collect();
    grouped(&free)
        .into_iter()
        .filter(|(label, _)| {
            !recorded
                .iter()
                .any(|quant| quant.eq_ignore_ascii_case(label))
                && !marked(repo_dir, label)
        })
        .map(|(label, picked)| Version {
            org: org.to_owned(),
            repo: repo.to_owned(),
            quant: label,
            files: picked
                .iter()
                .map(|file| inside(repo_dir, &file.path))
                .collect(),
            projector: projector.as_ref().map(|file| inside(repo_dir, &file.path)),
            size: picked
                .iter()
                .chain(projector.as_ref())
                .fold(0u64, |sum, file| sum.saturating_add(file.size)),
            in_cache: false,
        })
        .collect()
}

/// [`downloads_except`] with no download running, for unit tests.
#[cfg(test)]
pub(crate) fn downloads(models_dir: &Path, cache: Option<&Path>) -> Vec<Version> {
    downloads_except(models_dir, cache, &HashSet::new())
}

/// Every version downloaded into `models_dir`, in name order of owner and
/// repo: in each repo's folder those with a record, in name order of
/// record (their copies there, or in the Hugging Face cache `cache` when
/// given), then those no record names ([`unrecorded`]). Owner and repo
/// folders that are links or junctions are never entered. No version
/// without a record is listed in the folders of the repos in `writing`
/// (`org/repo` in lower case): a download job writes there now, and writes
/// its record last, so its files are not a finished version yet. Its
/// recorded versions are still listed (leaving them out would unload a
/// running model mid-download, S-19.2).
pub(crate) fn downloads_except(
    models_dir: &Path,
    cache: Option<&Path>,
    writing: &HashSet<String>,
) -> Vec<Version> {
    walk(models_dir, cache, Some(writing))
}

/// The versions with a record in each `<org>/<repo>` folder two levels down
/// in the scan folder `folder` whose files are all there (S-19.17 step 2),
/// as [`downloads_except`] finds them, without the versions no record names.
pub(crate) fn recorded(folder: &Path) -> Vec<Version> {
    walk(folder, None, None)
}

/// [`downloads_except`]; with `writing` `None`, only versions with a record.
fn walk(
    models_dir: &Path,
    cache: Option<&Path>,
    writing: Option<&HashSet<String>>,
) -> Vec<Version> {
    let mut found = Vec::new();
    for org in entries(models_dir)
        .into_iter()
        .filter(|name| valid_part(name))
    {
        let org_dir = models_dir.join(&org);
        if !is_real_folder(&org_dir) {
            continue;
        }
        for repo in entries(&org_dir)
            .into_iter()
            .filter(|name| valid_part(name))
        {
            let repo_dir = org_dir.join(&repo);
            if !is_real_folder(&repo_dir) {
                continue;
            }
            let mut listed = HashSet::new();
            let mut recorded = Vec::new();
            for name in entries(&repo_dir) {
                let quant = name
                    .strip_prefix(".runvil-")
                    .and_then(|rest| rest.strip_suffix(".json"))
                    .filter(|quant| valid_part(quant));
                let Some(quant) = quant else {
                    continue;
                };
                if let Some((_, read)) = record(&repo_dir, quant) {
                    let files = read.model.iter().chain(&read.mmproj).chain(&read.helpers);
                    listed.extend(files.map(|file| file.path.clone()));
                    recorded.push(quant.to_owned());
                }
                if let Some(version) = by_record(models_dir, cache, &org, &repo, quant) {
                    found.push(version);
                }
            }
            if writing
                .is_some_and(|writing| !writing.contains(&format!("{org}/{repo}").to_lowercase()))
            {
                found.extend(unrecorded(&repo_dir, (&org, &repo), &listed, &recorded));
            }
        }
    }
    found
}

#[cfg(test)]
#[path = "found-tests.rs"]
pub(crate) mod tests;
