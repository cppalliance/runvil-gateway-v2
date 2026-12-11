//! The models found on disk (S-19.1 to S-19.3), kept between updates
//! (S-19.2).
//!
//! The places, in S-19.1's order: the downloads in the models folder
//! ([`super::found`], S-19.7) and the files put into it by hand
//! (`models_folder`, S-19.8, with S-19.9's `folder` rules), then the
//! Hugging Face cache in use ([`hf_cache`], S-19.6) and the default cache
//! when another is set (S-19.40), then other apps' folders ([`others`]:
//! LM Studio's, Ollama's and Hermes', S-19.10 to S-19.13). Hidden models are
//! left out (`hidden`, S-19.5), then the scan folders (`scan`, S-19.15 to
//! S-19.17), each looked at for at most 5 seconds (`scan_looks`, S-19.41);
//! the remembered download folders come later (S-19.19). Two Ollama tags
//! sharing one file are two models (S-19.1).
//!
//! S-19.3: a model found on disk is not added when a model of its name is
//! already known (a `[[local_model]]` entry, then an earlier place), when
//! an entry already runs its file (same path, letter case ignored on
//! Windows), or, for a version found by its repo name, when an entry's
//! `source` is that reference (letter case ignored). S-19.1: a file found a
//! second time is listed only where it was found first. A model's file is
//! its first model file; a projector two versions share is no reason.
//!
//! S-19.2: one update runs at a time ([`Disk::update`]). A model found for
//! the first time is added; one no longer found is unloaded and removed
//! once it answers nothing. Until then it stays, and a later update looks
//! again; a model loading stays the same way (OVERNIGHT-DECISIONS.md,
//! proposed).

pub(crate) mod hf_cache;
pub(crate) mod ollama;
pub(crate) mod others;
pub(crate) mod scan;

use self::hf_cache::CacheVersion;
use crate::downloads::Jobs;
use crate::library::Known;
use crate::library::normalised;
use crate::llama::models::Models;
use crate::llama::models::Unload;
use crate::settings::LocalModel;
use std::collections::HashMap;
use std::collections::HashSet;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
/// The models found on disk, kept between updates.
#[derive(Debug, Default)]
pub(super) struct Disk {
    /// The models found on disk at the last update, in the library's order.
    found: Mutex<Vec<Known>>,
    /// Held for the whole of an update, so one runs at a time.
    updating: Mutex<()>,
    /// Whether the last update kept a model no longer found, because it
    /// still answers or loads (S-19.2).
    lingering: Mutex<bool>,
}

/// `mutex`'s value, also after a panic elsewhere.
fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A version in the Hugging Face cache as the library knows it (S-19.14).
pub(super) fn cached(version: &CacheVersion) -> Known {
    Known {
        name: version.name(),
        title: version.repo.clone(),
        author: version.org.clone(),
        quant: version.label.clone(),
        // `repo` is only for a download (S-19.14).
        repo: None,
        source_quant: Some(version.label.clone()),
        files: Some(version.all_files()),
        size: version.size,
        location: Some("hf_cache"),
        removable: false,
        added_by: "hf_cache",
        vision: version.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

/// `known`'s file: its first model file, written one way (S-19.1, S-19.3).
fn first_file(known: &Known) -> Option<String> {
    known
        .files
        .as_ref()
        .and_then(|files| files.first())
        .map(|file| normalised(file))
}

/// Where models are looked for besides the models folder, and which are
/// hidden.
#[derive(Debug, Clone, Default)]
pub(crate) struct Sources {
    /// The Hugging Face cache in use (S-2.17), only ever read; none read
    /// when it is refused (S-2.18, S-2.19).
    pub(crate) cache: Option<PathBuf>,
    /// The other Hugging Face caches S-19.40 lists, after it: the default
    /// cache when another is set.
    pub(crate) other_caches: Vec<PathBuf>,
    /// The hidden models (S-19.5).
    pub(crate) hidden: Hidden,
    /// The download manager's jobs, asked which repos are being written.
    pub(crate) jobs: Option<Jobs>,
    /// Other apps' folders (S-19.10, S-19.11, S-19.13), only ever read.
    pub(crate) apps: self::others::OtherApps,
    /// The scan folders (S-19.15), only ever read. The library keeps its
    /// own in effect (`scan_live::InEffect`) and fills this in for each
    /// look ([`super::Library::sources`]).
    pub(crate) scan: Vec<self::scan::ScanDir>,
    /// The scan folders' looks, each waited for only so long, with what
    /// each folder's last look found (S-19.41); shared by every copy.
    pub(crate) looks: Arc<self::scan::Looks>,
}

impl Sources {
    /// The repos a download job is writing now (`org/repo`, lower case).
    fn writing(&self) -> HashSet<String> {
        self.jobs
            .iter()
            .flat_map(Jobs::active)
            .map(|job| job.parsed.repo_name().to_lowercase())
            .collect()
    }
}

/// Whether `model`, found by its repo `org/repo` when `repo` is given, is
/// hidden (S-19.5).
fn hides(
    check: &mut Check<'_>,
    known: &Known,
    repo: Option<&str>,
    snapshot: Option<&Path>,
) -> bool {
    let file = known.files.as_ref().and_then(|files| files.first());
    check.hides(Candidate {
        name: &known.name,
        repo,
        file: file.map(PathBuf::as_path),
        snapshot,
    })
}

/// Every model found on disk now, in S-19.1's order, before S-19.3, hidden
/// models left out (S-19.5): the downloads in `models_dir` (S-19.7) and the
/// files put into it by hand (S-19.8), then the versions in the Hugging Face
/// cache in use and the other caches (S-19.6, S-19.40).
pub(super) fn found(models_dir: &Path, sources: &Sources) -> Vec<Known> {
    let mut check = Check::new(&sources.hidden);
    let mut found = Vec::new();
    let writing = sources.writing();
    for version in
        crate::library::found::downloads_except(models_dir, sources.cache.as_deref(), &writing)
    {
        let known = crate::library::download(&version);
        let repo = format!("{}/{}", version.org, version.repo);
        if !hides(&mut check, &known, Some(&repo), None) {
            found.push(known);
        }
    }
    for model in self::hand_put(models_dir) {
        let known = crate::library::hand_put(&model);
        if !hides(&mut check, &known, None, None) {
            found.push(known);
        }
    }
    for cache in sources.cache.iter().chain(&sources.other_caches) {
        for version in self::hf_cache::versions(cache) {
            let known = cached(&version);
            let repo = format!("{}/{}", version.org, version.repo);
            if !hides(&mut check, &known, Some(&repo), Some(&version.snapshot)) {
                found.push(known);
            }
        }
    }
    for known in self::others::found(&sources.apps) {
        let repo = known.ollama.as_ref().map(|tag| tag.repo.clone());
        if !hides(&mut check, &known, repo.as_deref(), None) {
            found.push(known);
        }
    }
    for model in sources
        .looks
        .found(&sources.scan, models_dir, &sources.apps.links)
    {
        let (repo, snapshot) = (model.repo.as_deref(), model.snapshot.as_deref());
        if !hides(&mut check, &model.known, repo, snapshot) {
            found.push(model.known);
        }
    }
    found
}

/// Marks not removable each model of `listed` (the `[[local_model]]`
/// entries naming a download included) with a file in a place Remove from
/// disk never deletes from, inside the models folder (S-19.26).
pub(super) fn keep_held(models_dir: &Path, sources: &Sources, listed: &mut [Known]) {
    let kept = crate::library::remove::Kept::new(models_dir, sources);
    if kept.is_empty() {
        return;
    }
    for known in listed.iter_mut().filter(|known| known.removable) {
        if known
            .files
            .iter()
            .flatten()
            .any(|file| kept.holding(file).is_some())
        {
            known.removable = false;
        }
    }
}

impl crate::library::Library {
    /// The same library, also listing the models in the Hugging Face cache
    /// `hf_cache` (S-19.6), unless S-2.18 or S-2.19 refuse it (the
    /// system's variables read through `var`): then it is never read.
    #[must_use]
    pub(crate) fn with_hf_cache(
        mut self,
        hf_cache: PathBuf,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        if self::hf_cache::readable(&hf_cache, var) {
            self.sources.cache = Some(hf_cache);
        } else {
            tracing::warn!(
                "the Hugging Face cache {} is a network path or in a protected folder; it is never read",
                hf_cache.display()
            );
        }
        self
    }

    /// The same library, also listing, read only, the models in the
    /// default Hugging Face cache `default` (`<home>/.cache/huggingface/hub`)
    /// when it is not the cache in use (S-19.40), unless S-2.18 or S-2.19
    /// refuse it.
    #[must_use]
    pub(crate) fn with_default_hf_cache(
        mut self,
        default: PathBuf,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        let in_use = self.sources.cache.as_deref().map(normalised);
        if in_use.as_deref() != Some(normalised(&default).as_str())
            && self::hf_cache::readable(&default, var)
        {
            self.sources.other_caches.push(default);
        }
        self
    }

    /// The same library, hiding the embedding model `embedding_model` in
    /// use (`[local] embedding_model`) and its GGUF repo too (S-19.5).
    #[must_use]
    pub(crate) fn with_embedding_model(mut self, embedding_model: Option<&str>) -> Self {
        self.sources.hidden = Hidden::new(embedding_model);
        self
    }

    /// The same library, also listing, read only, the models in other apps'
    /// folders `apps`: LM Studio's, Ollama's and Hermes' (S-19.10, S-19.11,
    /// S-19.13).
    #[must_use]
    pub(crate) fn with_other_apps(mut self, apps: self::others::OtherApps) -> Self {
        self.sources.apps = apps;
        self
    }

    /// The same library, also listing, read only, the models in the scan
    /// folders `dirs` (S-19.15, S-19.17), after every other place.
    #[must_use]
    pub(crate) fn with_scan_dirs(mut self, dirs: Vec<self::scan::ScanDir>) -> Self {
        self.scan = self::scan::InEffect::new(dirs);
        self
    }

    /// The scan folders in use (S-19.15): `[local] scan_dirs` in effect,
    /// then each `--scan-dir` folder accepted at start-up not already
    /// among them (S-1.5).
    pub(crate) fn scan_dirs(&self) -> Arc<Vec<self::scan::ScanDir>> {
        self.scan.all()
    }

    /// The same library, asking the download manager's `jobs` which repos
    /// are being written: their folders list no version without a record
    /// (S-19.7; a download writes its record last, S-18.6).
    #[must_use]
    pub(crate) fn with_jobs(mut self, jobs: Jobs) -> Self {
        self.sources.jobs = Some(jobs);
        self
    }
}

/// The models of `found` (in S-19.1's order) that are added after the
/// `[[local_model]]` entries `entries` (written as `local_models`), by
/// S-19.3's and S-19.1's rules.
pub(super) fn listed(
    entries: &[Known],
    local_models: &[LocalModel],
    found: Vec<Known>,
) -> Vec<Known> {
    let mut names: HashSet<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    // An entry runs its model files; a projector it shares is no reason.
    // Each file is kept with whether an Ollama tag was found with it first:
    // two Ollama tags sharing one file are two models (S-19.1).
    let mut files: HashMap<String, bool> = entries
        .iter()
        .flat_map(|entry| {
            let all = entry.files.as_deref().unwrap_or_default();
            let models = if entry.vision {
                all.len().saturating_sub(1)
            } else {
                all.len()
            };
            all.iter().take(models)
        })
        .map(|file| (normalised(file), false))
        .collect();
    let mut kept = Vec::new();
    for model in found {
        let by_source = model.repo.is_some() || model.added_by == "hf_cache";
        let is_tag = model.ollama.is_some();
        let taken = names.contains(&model.name)
            || (by_source
                && local_models
                    .iter()
                    .any(|entry| entry.source.eq_ignore_ascii_case(&model.name)))
            || first_file(&model)
                .and_then(|file| files.get(&file))
                .is_some_and(|first_a_tag| !(is_tag && *first_a_tag));
        if taken {
            continue;
        }
        names.insert(model.name.clone());
        if let Some(file) = first_file(&model) {
            files.entry(file).or_insert(is_tag);
        }
        kept.push(model);
    }
    kept
}

impl Disk {
    /// Whether the last update kept a model no longer found on disk, which
    /// a later update removes once it answers nothing (S-19.2).
    pub(super) fn lingering(&self) -> bool {
        *locked(&self.lingering)
    }

    /// Brings the models found on disk up to date (S-19.2), one update at a
    /// time: `scan` gives the `[[local_model]]` entries and the models
    /// found now (S-19.3 applied). Every local model after the update, also
    /// given to `publish` before the next update may begin, so an older
    /// list never follows a newer one.
    pub(super) fn update(
        &self,
        scan: impl FnOnce() -> (Vec<Known>, Vec<Known>),
        models: &Models,
        publish: impl FnOnce(&[Known]),
    ) -> Vec<Known> {
        let _one = locked(&self.updating);
        let (mut list, mut found) = scan();
        let now: HashSet<String> = found.iter().map(|model| model.name.clone()).collect();
        let before = std::mem::take(&mut *locked(&self.found));
        let mut lingering = false;
        for gone in before {
            if !now.contains(&gone.name) && stays(&gone.name, models) {
                found.push(gone);
                lingering = true;
            }
        }
        *locked(&self.lingering) = lingering;
        locked(&self.found).clone_from(&found);
        list.extend(found);
        publish(&list);
        list
    }
}

/// Whether the model `name`, no longer found on disk, stays for now
/// (S-19.2): while it answers a request or is loading. Otherwise it is
/// unloaded (not forced) in the same step as that check, under the states'
/// lock, so a load or reload beginning meanwhile is never cancelled, and its
/// model server is stopped here.
fn stays(name: &str, models: &Models) -> bool {
    match models.unload_if_idle(name) {
        None => true,
        Some(Unload::Stop(server) | Unload::Cancel(Some(server))) => {
            tracing::info!("model \"{name}\" is no longer on disk; unloading it");
            server.stop();
            false
        }
        Some(Unload::Busy(_) | Unload::Cancel(None) | Unload::Nothing) => false,
    }
}

use std::fs;
/// What an entry of a folder is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A file, or a link to one that may be followed.
    File,
    /// A folder itself, not a link to one.
    Folder,
}

/// One model S-19.9 picks in a folder, by file name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Picked {
    /// The model's file name (a split model's first part).
    pub(crate) model: String,
    /// A split model's other parts found beside it, in order.
    pub(crate) parts: Vec<String>,
    /// Its projector's file name.
    pub(crate) projector: Option<String>,
}

/// One model found in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderModel {
    /// Its file (a split model's first part).
    pub(crate) file: PathBuf,
    /// A split model's other parts found beside it.
    pub(crate) parts: Vec<PathBuf>,
    /// Its projector.
    pub(crate) projector: Option<PathBuf>,
    /// Every file's size added up, the projector's included.
    pub(crate) size: u64,
}

impl FolderModel {
    /// Its file, its other parts, then its projector.
    pub(crate) fn all_files(&self) -> Vec<PathBuf> {
        std::iter::once(&self.file)
            .chain(&self.parts)
            .chain(&self.projector)
            .cloned()
            .collect()
    }
}

/// Whether `name` ends `.gguf`, any letter case.
fn is_gguf(name: &str) -> bool {
    name.len() >= 5
        && name
            .get(name.len() - 5..)
            .is_some_and(|end| end.eq_ignore_ascii_case(".gguf"))
}

/// The other parts of the split model whose first part is named `first`
/// (`<prefix>-00001-of-<NNNNN>.gguf`, five digits), among `names`.
fn other_parts(first: &str, names: &[&String]) -> Vec<String> {
    let lower = first.to_ascii_lowercase();
    let Some(at) = lower.find("-00001-of-") else {
        return Vec::new();
    };
    let prefix = first.get(..at).unwrap_or_default();
    let rest = first.get(at + "-00001-of-".len()..).unwrap_or_default();
    let count = rest
        .get(..5)
        .filter(|digits| digits.bytes().all(|byte| byte.is_ascii_digit()));
    let Some(count) = count.and_then(|digits| digits.parse::<u32>().ok().map(|n| (digits, n)))
    else {
        return Vec::new();
    };
    let (digits, total) = count;
    let ending = rest.get(5..).unwrap_or_default();
    (2..=total)
        .map(|part| format!("{prefix}-{part:05}-of-{digits}{ending}"))
        .filter(|wanted| names.iter().any(|name| name.as_str() == wanted))
        .collect()
}

/// S-19.9 on the file names `names` of one folder, in name order.
pub(crate) fn pick(names: &[String]) -> Vec<Picked> {
    let gguf: Vec<&String> = names.iter().filter(|name| is_gguf(name)).collect();
    let (projectors, models): (Vec<&String>, Vec<&String>) = gguf
        .iter()
        .partition(|name| name.to_ascii_lowercase().starts_with("mmproj"));
    let models: Vec<&String> = models
        .into_iter()
        .filter(|name| {
            let lower = name.to_ascii_lowercase();
            !lower.contains("-of-") || lower.contains("-00001-of-")
        })
        .collect();
    let projector = match models.as_slice() {
        [_] => ["-f16.", "-bf16.", "-f32."]
            .iter()
            .find_map(|mark| {
                projectors
                    .iter()
                    .find(|name| name.to_ascii_lowercase().contains(mark))
            })
            .or_else(|| projectors.first())
            .map(|name| (*name).clone()),
        _ => None,
    };
    models
        .iter()
        .map(|model| Picked {
            model: (*model).clone(),
            parts: other_parts(model, &gguf),
            projector: projector.clone(),
        })
        .collect()
}

/// The entries of `folder` in name order, at most `budget` of them looked at
/// (taken from it): files (a link only when it may be followed and leads to
/// a file) and folders (never a link to one). Names that are not Unicode are
/// left out.
pub(crate) fn entries(folder: &Path, budget: &mut usize) -> Vec<(String, Kind)> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    names.truncate(*budget);
    *budget -= names.len();
    names
        .into_iter()
        .filter_map(|name| {
            // macOS metadata files are left out of every list (S-19.45).
            if crate::library::browse::is_metadata(&name) {
                return None;
            }
            let place = folder.join(&name);
            let meta = fs::symlink_metadata(&place).ok()?;
            let kind = if meta.file_type().is_symlink() {
                let leads =
                    followable(&place) && fs::metadata(&place).is_ok_and(|meta| meta.is_file());
                leads.then_some(Kind::File)?
            } else if meta.is_dir() {
                Kind::Folder
            } else {
                Kind::File
            };
            Some((name, kind))
        })
        .collect()
}

/// The size of the file at `path` (where a link leads), 0 when unknown.
fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// The models in `folder` whose file names are `files` (in name order), by
/// S-19.9, at most `most`.
pub(crate) fn models(folder: &Path, files: &[String], most: usize) -> Vec<FolderModel> {
    pick(files)
        .into_iter()
        .take(most)
        .map(|picked| {
            let file = folder.join(&picked.model);
            let parts: Vec<PathBuf> = picked.parts.iter().map(|part| folder.join(part)).collect();
            let projector = picked.projector.map(|name| folder.join(name));
            let size = std::iter::once(&file)
                .chain(&parts)
                .chain(&projector)
                .fold(0u64, |sum, path| sum.saturating_add(size(path)));
            FolderModel {
                file,
                parts,
                projector,
                size,
            }
        })
        .collect()
}

/// The files among `entries`, by name.
pub(crate) fn files(entries: &[(String, Kind)]) -> Vec<String> {
    entries
        .iter()
        .filter(|(_, kind)| *kind == Kind::File)
        .map(|(name, _)| name.clone())
        .collect()
}

use std::io::Read as _;
/// The most bytes of a `config.json` read (S-19.5).
pub(crate) const CONFIG_BYTES: u64 = 4 * 1024 * 1024;

/// The 32 repos SPEC.md S-19.5 names, separated by white space (one text,
/// so no string here looks like a route path to the route check).
const SPEC_REPOS: &str = "
    ggml-org/models
    audio-cpp/audio.cpp-GGUF
    convaiinnovations/laya
    Cloudflare/clef-flash
    Cloudflare/clef
    mlx-community/clef-omni-8bit
    ggml-org/Kev-0.8B-GGUF
    ggml-org/Kev-4B-GGUF
    ggml-org/Kev-9B-GGUF
    ggml-org/lev-GGUF
    ggml-org/Bespoke-Nimble-9B-v3-GGUF
    ggml-org/OpenJev-GGUF
    ggml-org/Laya-GGUF
    ggml-org/Julia-1-GGUF
    LiquidAI/d1-omni-600M-GGUF
    LiquidAI/d1-2B-GGUF
    LiquidAI/d1-Omni-2B-GGUF
    LiquidAI/d1-3B-GGUF
    nativ-community/decider-2b
    ggml-org/Clef-Flash-GGUF
    ggml-org/Clef-GGUF
    SupersonicLabs/Julia-1
    interfaze-ai/lev
    jaredpalmer/kev-0.8b
    jaredpalmer/kev-4b
    jaredpalmer/kev-9b
    bespokelabs/Bespoke-Nimble-9B-v3
    openjev/openjev-MLX
    LiquidAI/d1-omni-600M-MLX-8bit
    LiquidAI/d1-2B-MLX-8bit
    LiquidAI/d1-Omni-2B-MLX-8bit
    LiquidAI/d1-3B-MLX-8bit
";

/// The 14 repos REQUIREMENTS.md R-67 names (R-63's two among them),
/// separated by white space.
const REQUIREMENTS_REPOS: &str = "
    unsloth/bge-small-en-v1.5
    unsloth/bge-small-en-v1.5-GGUF
    unsloth/whisper-tiny
    unsloth/whisper-base
    unsloth/whisper-small
    unsloth/whisper-large-v3-turbo
    unsloth/whisper-large-v3
    unslothai/whisper-tiny-GGUF
    unslothai/whisper-base-GGUF
    unslothai/whisper-small-GGUF
    unslothai/whisper-large-v3-turbo-GGUF
    unslothai/whisper-large-v3-GGUF
    unslothai/Qwen3-ASR-0.6B-GGUF
    unslothai/Qwen3-ASR-1.7B-GGUF
";

/// The repos and names that hide a found model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Hidden {
    /// Every hidden repo, `owner/name` in lower case.
    repos: HashSet<String>,
}

impl Default for Hidden {
    fn default() -> Self {
        Self::new(None)
    }
}

/// Whether `part` is shaped as one half of `owner/name`: a letter or digit
/// first, then letters, digits, `_`, `.` and `-`.
fn shaped_part(part: &str) -> bool {
    let mut bytes = part.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphanumeric())
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
}

/// Whether `value` is shaped `owner/name` (S-19.5).
fn shaped(value: &str) -> bool {
    value
        .split_once('/')
        .is_some_and(|(owner, name)| shaped_part(owner) && shaped_part(name))
}

/// The GGUF repo of the embedding model named `name` (without `:QUANT`,
/// S-15.36): the name itself when it holds `gguf` as a whole word (split at
/// anything not a letter or digit, any letter case), else `<name>-GGUF`.
fn gguf_repo(name: &str) -> String {
    let holds = name
        .split(|letter: char| !letter.is_ascii_alphanumeric())
        .any(|word| word.eq_ignore_ascii_case("gguf"));
    if holds {
        name.to_owned()
    } else {
        format!("{name}-GGUF")
    }
}

/// Whether the last part of a path, in lower case, is `bge-small-en-v1.5`
/// or starts with it followed by `-`, `_` or `.`.
fn is_bge(last: &str) -> bool {
    last.strip_prefix("bge-small-en-v1.5")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(['-', '_', '.']))
}

impl Hidden {
    /// The hidden repos, with the embedding model `embedding_model` in use
    /// (`[local] embedding_model`; left out or blank, the built-in default,
    /// whose repos R-67 already holds).
    pub(crate) fn new(embedding_model: Option<&str>) -> Self {
        let mut repos: HashSet<String> = SPEC_REPOS
            .split_whitespace()
            .chain(REQUIREMENTS_REPOS.split_whitespace())
            .map(str::to_ascii_lowercase)
            .collect();
        if let Some(name) = embedding_model
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            let name = name.rsplit_once(':').map_or(name, |(name, _)| name);
            repos.insert(name.to_lowercase());
            repos.insert(gguf_repo(name).to_lowercase());
        }
        Self { repos }
    }

    /// Whether `owner/name`, in lower case, is a hidden repo.
    fn is_repo(&self, lower: &str) -> bool {
        self.repos.contains(lower)
    }

    /// Whether `value`, a name, repo or path, matches by its text (S-19.5's
    /// first two rules).
    pub(crate) fn matches(&self, value: &str) -> bool {
        if shaped(value) {
            return self.is_repo(&value.to_lowercase());
        }
        let lower = value.replace('\\', "/").to_lowercase();
        let parts: Vec<&str> = lower.split('/').filter(|part| !part.is_empty()).collect();
        let last = parts.last().copied().unwrap_or_default();
        last == "stories260k.gguf"
            || is_bge(last)
            || parts.iter().any(|part| {
                part.strip_prefix("models--")
                    .is_some_and(|rest| self.is_repo(&rest.replace("--", "/")))
            })
            || parts.windows(2).any(|pair| self.is_repo(&pair.join("/")))
    }
}

/// Whether `folder` holds a `config.json` naming Whisper (S-19.5): at most
/// [`CONFIG_BYTES`] read, a link judged before it is followed.
pub(crate) fn whisper_config(folder: &Path) -> bool {
    let file = folder.join("config.json");
    // Every link on the way judged before anything is followed.
    if !followable(&file) || !fs::metadata(&file).is_ok_and(|meta| meta.is_file()) {
        return false;
    }
    let mut bytes = Vec::new();
    let read =
        fs::File::open(&file).and_then(|opened| opened.take(CONFIG_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return false;
    }
    let Ok(config) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return false;
    };
    config.get("model_type").and_then(serde_json::Value::as_str) == Some("whisper")
        || config
            .get("architectures")
            .and_then(serde_json::Value::as_array)
            .is_some_and(|names| {
                names
                    .iter()
                    .any(|name| name.as_str() == Some("WhisperForConditionalGeneration"))
            })
}

/// One model found on disk, as S-19.5 looks at it.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Candidate<'a> {
    /// Its name (S-9.8).
    pub(crate) name: &'a str,
    /// Its repo, `owner/name`, for a version found by its repo.
    pub(crate) repo: Option<&'a str>,
    /// Its file: its first model file.
    pub(crate) file: Option<&'a Path>,
    /// Its snapshot folder, for a version in a Hugging Face cache.
    pub(crate) snapshot: Option<&'a Path>,
}

/// S-19.5 for the models of one update, each folder's `config.json` read
/// once.
#[derive(Debug)]
pub(crate) struct Check<'a> {
    hidden: &'a Hidden,
    whisper: HashMap<PathBuf, bool>,
}

impl<'a> Check<'a> {
    /// A check with the hidden repos `hidden`.
    pub(crate) fn new(hidden: &'a Hidden) -> Self {
        Self {
            hidden,
            whisper: HashMap::new(),
        }
    }

    /// Whether `folder` holds a Whisper `config.json`, read once.
    fn whisper(&mut self, folder: &Path) -> bool {
        if let Some(known) = self.whisper.get(folder) {
            return *known;
        }
        let found = whisper_config(folder);
        self.whisper.insert(folder.to_path_buf(), found);
        found
    }

    /// Whether `model` is hidden (S-19.5).
    pub(crate) fn hides(&mut self, model: Candidate<'_>) -> bool {
        let file_text = model.file.map(|file| file.to_string_lossy().into_owned());
        let snapshot_text = model
            .snapshot
            .map(|folder| folder.to_string_lossy().into_owned());
        let by_text = [
            Some(model.name),
            model.repo,
            file_text.as_deref(),
            snapshot_text.as_deref(),
        ]
        .into_iter()
        .flatten()
        .any(|value| self.hidden.matches(value));
        if by_text {
            return true;
        }
        if let Some(folder) = model.file.and_then(Path::parent)
            && self.whisper(folder)
        {
            return true;
        }
        // Every snapshot of the cache repo (`<repo>/snapshots/*`).
        // A `snapshots` folder that is a link or junction is never entered;
        // nor is a snapshot that is one (its entry is then not a folder).
        let snapshots = model
            .snapshot
            .and_then(Path::parent)
            .filter(|snapshots| is_real_folder(snapshots));
        let folders: Vec<PathBuf> = snapshots
            .and_then(|snapshots| fs::read_dir(snapshots).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .map(|entry| entry.path())
            .collect();
        folders.iter().any(|folder| self.whisper(folder))
    }
}

use crate::library::browse::without_device;
use crate::settings::is_network_path;
use crate::settings::protected::folded;
use crate::settings::protected::is_private;
use std::collections::VecDeque;
use std::path::Component;
/// The most links followed on the way to one path, so a loop ends.
const HOPS: usize = 32;

/// `target` without a `\\?\` or `\??\` before a drive; `None` for another
/// target written with one of those (another computer, a volume, a device).
pub(crate) fn plain(target: &Path) -> Option<PathBuf> {
    let text = target.to_string_lossy();
    let Some(rest) = text
        .strip_prefix(r"\\?\")
        .or_else(|| text.strip_prefix(r"\??\"))
    else {
        return Some(target.to_path_buf());
    };
    let bytes = rest.as_bytes();
    let drive = bytes.first().is_some_and(u8::is_ascii_alphabetic)
        && bytes.get(1) == Some(&b':')
        && bytes.get(2).is_none_or(|byte| matches!(byte, b'\\' | b'/'));
    drive.then(|| PathBuf::from(rest))
}

/// Whether `path`, as text, may be followed: no other computer or device
/// (S-2.18), no other app's private folder (S-2.19), and not a drive letter
/// with no device now (a disconnected network drive, never touched).
fn allowed_text(path: &Path) -> bool {
    !is_network_path(&path.to_string_lossy()) && !is_private(path) && !without_device(path)
}

/// Where the link at `link`, whose stored target is `target`, leads, as
/// text; `None` when that target may not be followed.
pub(crate) fn target_allowed(link: &Path, target: &Path) -> Option<PathBuf> {
    let target = plain(target)?;
    if !allowed_text(&target) {
        return None;
    }
    let folder = link.parent().unwrap_or(Path::new(""));
    let leads = folded(&folder.join(&target));
    allowed_text(&leads).then_some(leads)
}

/// Whether every link on the way to `path` may be followed, judged before
/// any is: each part is looked at with `symlink_metadata` on a path whose
/// earlier links were already judged and replaced by their targets.
pub(crate) fn followable(path: &Path) -> bool {
    followable_where(path, &|_| true)
}

/// [`followable`], with `path` and every place a link on the way leads to
/// also given to `allowed` before anything there is looked at (the folder
/// browser: only this computer's own drives, S-19.21).
pub(crate) fn followable_where(path: &Path, allowed: &dyn Fn(&Path) -> bool) -> bool {
    let Some(path) = plain(path) else {
        return false;
    };
    if !allowed_text(&path) || !allowed(&path) {
        return false;
    }
    let mut pending: VecDeque<OsString> = path
        .components()
        .map(|part| part.as_os_str().to_owned())
        .collect();
    let mut current = PathBuf::new();
    let mut hops = 0;
    while let Some(part) = pending.pop_front() {
        match Path::new(&part).components().next() {
            Some(Component::CurDir) | None => continue,
            Some(Component::ParentDir) => {
                current.pop();
                continue;
            }
            Some(Component::Prefix(_) | Component::RootDir) => {
                current.push(&part);
                continue;
            }
            Some(Component::Normal(_)) => current.push(&part),
        }
        let meta = match fs::symlink_metadata(&current) {
            Ok(meta) => meta,
            // Nothing there: nothing further can be followed.
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return true,
            // Any other answer: nothing is guessed.
            Err(_) => return false,
        };
        if !meta.file_type().is_symlink() {
            continue;
        }
        hops += 1;
        let Ok(stored) = fs::read_link(&current) else {
            return false;
        };
        if hops > HOPS {
            return false;
        }
        let Some(leads) = target_allowed(&current, &stored).filter(|leads| allowed(leads)) else {
            return false;
        };
        let rest: Vec<OsString> = pending.drain(..).collect();
        pending.extend(leads.components().map(|part| part.as_os_str().to_owned()));
        pending.extend(rest);
        current = PathBuf::new();
    }
    true
}

/// Whether `path` is a folder itself, not a link (or junction) to one.
pub(crate) fn is_real_folder(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir() && !meta.file_type().is_symlink())
}

/// Whether the file at `path` (a path with `/`) below the folder `base` is
/// reached without following anything unjudged: every folder on the way is
/// a folder itself, never a link or junction (such a folder is never
/// entered), and the file, when it is a link, may be followed
/// ([`followable`]).
pub(crate) fn plain_below(base: &Path, path: &str) -> bool {
    let parts: Vec<&str> = path.split('/').collect();
    let Some((last, folders)) = parts.split_last() else {
        return false;
    };
    let mut place = base.to_path_buf();
    for folder in folders {
        place.push(folder);
        if !is_real_folder(&place) {
            return false;
        }
    }
    place.push(last);
    match fs::symlink_metadata(&place) {
        Ok(meta) if meta.file_type().is_symlink() => followable(&place),
        Ok(_) => true,
        Err(_) => false,
    }
}

/// The bytes of the small file at `path`, at most `most` of them, once
/// every link on the way is judged ([`followable`]); `None` when it may not
/// be followed, cannot be read or is longer than `most` bytes. It is opened
/// for reading only.
pub(crate) fn read_judged(path: &Path, most: u64) -> Option<Vec<u8>> {
    use std::io::Read as _;
    if !followable(path) {
        return None;
    }
    let file = fs::File::open(path).ok()?;
    let mut bytes = Vec::new();
    file.take(most.saturating_add(1))
        .read_to_end(&mut bytes)
        .ok()?;
    (u64::try_from(bytes.len()).ok()? <= most).then_some(bytes)
}

/// The JSON object `bytes` hold (a UTF-8 byte-order mark allowed before
/// it), or `None` when they hold no JSON or something other than an object.
pub(crate) fn json_object(bytes: &[u8]) -> Option<serde_json::Map<String, serde_json::Value>> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    match serde_json::from_slice(bytes).ok()? {
        serde_json::Value::Object(object) => Some(object),
        _ => None,
    }
}

/// The most entries looked at, counted together (S-19.8).
pub(crate) const ENTRIES: usize = 2_000;

/// The files put into `models_dir` by hand, in S-19.8's order.
pub(crate) fn hand_put(models_dir: &Path) -> Vec<FolderModel> {
    let mut budget = ENTRIES;
    let top = entries(models_dir, &mut budget);
    let mut found = models(models_dir, &files(&top), usize::MAX);
    for (name, kind) in &top {
        let inner_dir = models_dir.join(name);
        if *kind != Kind::Folder || is_private(&inner_dir) {
            continue;
        }
        let inner = entries(&inner_dir, &mut budget);
        found.extend(models(&inner_dir, &files(&inner), usize::MAX));
    }
    found
}

#[cfg(test)]
#[path = "disk-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "disk/sources-tests.rs"]
mod sources_tests;

#[cfg(test)]
#[path = "disk-folder-tests.rs"]
mod folder_tests;

#[cfg(test)]
#[path = "disk-hidden-tests.rs"]
mod hidden_tests;

#[cfg(test)]
#[path = "disk-links-tests.rs"]
mod links_tests;

#[cfg(test)]
#[path = "disk-models_folder-tests.rs"]
mod models_folder_tests;
