//! Layer 2 local model library, defensive GGUF binary header parser, per-boot
//! HMAC path redactor, 6-app local model scanner, forgiving model resolver,
//! safe disk remover, cache manager, and guarded folder browser for
//! `runvil-gateway`.
//!
//! Depends only on `gateway-platform` and `gateway-hf` (zero `unsafe` code)
//! and exposes a single flat facade over private internal modules.

mod browse;
mod caches;
mod disk;
mod error;
mod found;
mod gguf;
mod hide;
mod links;
mod names;
mod remove;
mod reveal;
mod target;

pub use self::browse::{
    Entry as BrowseEntry, Folders as BrowseFolders, Listing as BrowseListing,
    Refusal as BrowseRefusal,
};
pub use self::caches::measure::{
    KEYS as CACHE_KEYS, Os as CacheOs, Own as OwnFolders, VARIABLES as CACHE_ENV_VARIABLES,
};
pub use self::caches::{
    CacheRow, ClearResult, Cleared as CachesCleared, Entry as CacheEntry, Setup as CacheSetup,
    Sizes as CacheSizes,
};
pub use self::disk::hf_cache::{cache_copy as hf_cache_copy, readable as is_hf_cache_readable};
pub use self::disk::ollama::Tag as OllamaTag;
pub use self::disk::others::OtherApps;
pub use self::disk::scan::{
    COMMAND_LINE as SCAN_DIR_FLAG, Folder as ScanFolder, FolderSource as ScanFolderSource, ScanDir,
    Status as ScanFolderStatus, checked_on_disk as check_scan_dir_on_disk,
    in_file as scan_dirs_in_file,
};
pub use self::error::LibraryError;
pub use self::found::{Version, version as find_downloaded_version};
pub use self::gguf::{Header as GgufHeader, Source as GgufWordSource, read as parse_header};
pub use self::hide::{Codes, hide_paths, is_location, public_name};
pub use self::links::{
    Made as PreparedOllamaLinks, folder as ollama_links_folder, prepare as prepare_ollama_links,
};
pub use self::names::{
    Forms, Keyed, Matcher, Missing as QuantMissing, Reached, missing as refusal_model_name, repo_of,
};
pub use self::remove::{
    Failure as RemoveFailure, Plan as RemovalPlan, Refusal as RemoveRefusal, plain as plain_path,
};
pub use self::reveal::{
    Asked as RevealAsked, Blocked as RevealBlocked, Place as ModelPlace, valid_repo, valid_version,
};
pub use self::target::{Named as ResolvedTarget, OnDisk, Source as TargetSource, Target};

use self::browse::{Setup as BrowseSetup, finished, has_extension, is_metadata, real_folder, same};
use self::disk::{FolderModel, Sources, ollama, others::downloads_folder};
use self::gguf::Header;
use self::names::shaped_part;
use self::target::HEADER_WAIT;
use gateway_hf::{RepoFacts, is_calibration, parse_source};
pub use gateway_platform::PathPolicy;
use gateway_platform::{Outcome, Shared};
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// Default request timeout when waiting for disk scans/headers.
pub const WAIT: Duration = Duration::from_secs(10);

/// Default context length used for discovered disk models unless their GGUF
/// header reports a smaller limit.
pub const FOUND_CONTEXT: u64 = 32_768;

const REMEMBERED: usize = 256;

/// Runtime lifecycle state of a local model.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RuntimeModelState {
    /// Not running.
    #[default]
    Unloaded,
    /// Downloading files.
    Downloading,
    /// Starting `llama-server`.
    Loading,
    /// Ready to serve requests.
    Ready,
    /// Last load or server run failed.
    Failed,
}

impl RuntimeModelState {
    /// Wire status string (`"unloaded"`, `"ready"`, etc.).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unloaded => "unloaded",
            Self::Downloading => "downloading",
            Self::Loading => "loading",
            Self::Ready => "ready",
            Self::Failed => "failed",
        }
    }

    /// Whether the model is downloading, loading, or ready.
    #[must_use]
    pub const fn is_active(self) -> bool {
        matches!(self, Self::Ready | Self::Loading | Self::Downloading)
    }
}

/// Summary of global runtime model activity used during cache clearing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuntimeActivity {
    /// Whether any known model is downloading, loading, or ready.
    pub any_active: bool,
    /// Whether any model load is currently in the `Loading` phase.
    pub any_loading: bool,
}

/// Live runtime status snapshot for one local model returned by
/// [`RuntimeState::model_status`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct RuntimeStatus {
    /// Current model state.
    pub state: RuntimeModelState,
    /// Last load/crash error message, if failed.
    pub error: Option<String>,
    /// Whether the running server differs from the current `[[local_model]]` settings.
    pub reload_required: bool,
    /// Load report warning (such as short native context), if any.
    pub memory_warning: Option<String>,
    /// Whether an apply removed this entry while in-flight requests finish.
    pub is_removed: bool,
    /// Whether this entry is the default embedding helper.
    pub is_helper: bool,
    /// Effective load settings (accounting for sticky load-route overrides).
    pub effective_settings: Option<LoadSettings>,
}

/// Narrow 4-method runtime observer decoupling `gateway-library` from
/// `gateway`'s multi-model state table and download job queue.
pub trait RuntimeState: Clone + Send + Sync + 'static {
    /// Returns live status, reload/helper flags, and effective load settings
    /// for `name` (given its configured/synthesized `base` entry when needed).
    fn model_status(&self, name: &str, base: Option<&ConfiguredModel>) -> RuntimeStatus;

    /// Returns global model activity flags (`any_active`, `any_loading`) for
    /// protecting active runtime directories during cache clearing.
    fn activity(&self) -> RuntimeActivity;

    /// Returns `(org, repo)` pairs of currently active download jobs.
    fn active_download_repos(&self) -> Vec<(String, String)>;

    /// Invoked when a previously discovered disk model `name` is no longer on
    /// disk; stops any idle server and returns `true` only if the
    /// model is still busy or starting and must linger.
    fn on_missing_from_disk(&self, name: &str) -> bool;
}

/// Configured GPU layer placement on a [`ConfiguredModel`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(from = "LayersValue")]
pub enum ConfiguredLayers {
    /// `"auto"` or omitted.
    #[default]
    Auto,
    /// `-1` (`llama.cpp` places layers).
    LlamaCpp,
    /// Explicit non-negative layer count.
    Layers(u32),
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum LayersValue {
    Number(i64),
    Text(serde::de::IgnoredAny),
}

impl From<LayersValue> for ConfiguredLayers {
    fn from(value: LayersValue) -> Self {
        match value {
            LayersValue::Number(-1) => Self::LlamaCpp,
            LayersValue::Number(n) => u32::try_from(n).map_or(Self::Auto, Self::Layers),
            LayersValue::Text(_) => Self::Auto,
        }
    }
}

/// Pure `[[local_model]]` view consumed by `gateway-library`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
pub struct ConfiguredModel {
    /// Model identifier.
    #[serde(default)]
    pub name: String,
    /// Source (`org/repo:QUANT`, local `.gguf` path, or `https://` URL).
    #[serde(default)]
    pub source: String,
    /// Context size in tokens.
    #[serde(default)]
    pub context: Option<u32>,
    /// GPU layer setting.
    #[serde(default)]
    pub gpu_layers: ConfiguredLayers,
    /// Parallel request slot count.
    #[serde(default)]
    pub parallel: Option<u32>,
    /// KV key cache quantization format, if set.
    #[serde(default)]
    pub cache_type_k: Option<String>,
    /// KV value cache quantization format, if set.
    #[serde(default)]
    pub cache_type_v: Option<String>,
    /// Extra `llama-server` CLI arguments.
    #[serde(default)]
    pub extra_args: Vec<String>,
}

/// One `[[alias]]` entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AliasEntry {
    /// Alias name (trimmed).
    pub name: String,
    /// Target model name (trimmed).
    pub model: String,
}

/// Model file facts read at load time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FileFacts {
    /// Whether the model is an embedding model.
    pub embedding: bool,
    /// Quantization label (`Q4_K_M`, `F16`, etc.), if known.
    pub quant: Option<String>,
    /// Native context length from the GGUF header, if positive.
    pub native_context: Option<u64>,
}

/// One row of `GET /admin/library`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-9.7)"
)]
#[schemars(rename = "LibraryModel")]
pub struct Row {
    name: String,
    title: String,
    author: String,
    quant: String,
    repo: Option<String>,
    downloaded: bool,
    size_bytes: u64,
    location: Option<&'static str>,
    removable: bool,
    files: Option<Vec<String>>,
    added_by: &'static str,
    state: &'static str,
    error: Option<String>,
    loaded: bool,
    reload_required: bool,
    memory_warning: Option<String>,
}

/// `GET /admin/model-info`'s answer.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-9.17)"
)]
#[schemars(rename = "ModelInfo")]
pub struct Details {
    model: String,
    name: Option<String>,
    vision: bool,
    embedding: bool,
    gguf: bool,
    quant: Option<String>,
    native_context: Option<u64>,
    size_bytes: Option<u64>,
    downloaded: bool,
    loaded: bool,
    load_settings: Option<LoadSettings>,
}

type Remembered = (u64, Option<SystemTime>, Option<Header>);

/// Local model library handle parameterized over [`RuntimeState`]. All fields
/// are private.
#[derive(Debug)]
pub struct Library<R: RuntimeState> {
    models_dir: PathBuf,
    sources: self::disk::Sources,
    scan: self::disk::scan::InEffect,
    disk: self::disk::Disk,
    local_models: RwLock<Arc<Vec<ConfiguredModel>>>,
    local_models_write: Mutex<()>,
    aliases: RwLock<Arc<Vec<AliasEntry>>>,
    runtime: R,
    codes: Codes,
    headers: Mutex<HashMap<PathBuf, Remembered>>,
    scans: Shared<(), Vec<Known>>,
    reads: Shared<PathBuf, Option<Header>>,
    templates: Shared<PathBuf, Option<String>>,
    word_sources: Shared<PathBuf, Option<self::gguf::Source>>,
    last: Mutex<Option<Vec<Known>>>,
    wait: Duration,
    opener: self::reveal::Opener,
    folders: self::browse::Folders,
    caches: self::caches::Caches,
    walks: self::disk::scan::Walks,
}

pub(crate) fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

impl<R: RuntimeState> Library<R> {
    /// Creates a new [`Library`] scanning `models_dir` with `local_models` and
    /// `runtime`.
    ///
    /// # Errors
    /// Returns [`LibraryError::Codes`] if generating the per-boot HMAC secret
    /// fails.
    pub fn new(
        models_dir: PathBuf,
        local_models: Vec<ConfiguredModel>,
        runtime: R,
    ) -> Result<Self, LibraryError> {
        Ok(Self {
            models_dir,
            sources: self::disk::Sources::default(),
            scan: self::disk::scan::InEffect::default(),
            disk: self::disk::Disk::default(),
            local_models: RwLock::new(Arc::new(local_models)),
            local_models_write: Mutex::new(()),
            aliases: RwLock::new(Arc::new(Vec::new())),
            runtime,
            codes: Codes::new()?,
            headers: Mutex::new(HashMap::new()),
            scans: Shared::new(),
            reads: Shared::new(),
            templates: Shared::new(),
            word_sources: Shared::new(),
            last: Mutex::new(None),
            wait: WAIT,
            opener: self::reveal::Opener::default(),
            folders: self::browse::Folders::default(),
            caches: self::caches::Caches::default(),
            walks: self::disk::scan::Walks::default(),
        })
    }

    pub(crate) fn local_models(&self) -> Arc<Vec<ConfiguredModel>> {
        Arc::clone(
            &self
                .local_models
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// Replaces the configured `[[local_model]]` entries at apply,
    /// preserving any active default embedding helper.
    pub fn set_local_models(&self, mut entries: Vec<ConfiguredModel>) {
        let _guard = self
            .local_models_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let current = self.local_models();
        let helper = current
            .iter()
            .find(|entry| self.runtime.model_status(&entry.name, None).is_helper)
            .filter(|helper| !entries.iter().any(|entry| entry.name == helper.name))
            .cloned();
        entries.extend(helper);
        *self
            .local_models
            .write()
            .unwrap_or_else(PoisonError::into_inner) = Arc::new(entries);
    }

    /// Removes the helper entry `name` from the configured list.
    pub fn remove_helper(&self, name: &str) {
        let _guard = self
            .local_models_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut list = self
            .local_models
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let entries: Vec<ConfiguredModel> = list
            .iter()
            .filter(|entry| entry.name != name)
            .cloned()
            .collect();
        *list = Arc::new(entries);
    }

    /// Appends `helper` to the configured list unless an entry with its name
    /// already exists.
    pub fn add_helper(&self, helper: ConfiguredModel) {
        let _guard = self
            .local_models_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut list = self
            .local_models
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        if list.iter().any(|entry| entry.name == helper.name) {
            return;
        }
        let mut entries = list.as_ref().clone();
        entries.push(helper);
        *list = Arc::new(entries);
    }

    /// Synchronously refreshes the discovered disk models on the calling thread.
    pub fn update_now(&self) {
        let _ = self.updated();
    }

    pub(crate) fn updated(&self) -> Vec<Known> {
        let scan = || {
            let entries = self.local_models();
            let mut all = self::scan(&self.models_dir, &self.sources(), &entries);
            let found = all.split_off(entries.len().min(all.len()));
            (all, found)
        };
        let publish = |list: &[Known]| {
            *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(list.to_vec());
        };
        self.disk.update(scan, &self.runtime, publish)
    }

    /// Names in the most recent cached scan, for tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn last_names(&self) -> Vec<String> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .flatten()
            .map(|known| known.name.clone())
            .collect()
    }

    /// Overrides the disk wait timeout, for tests.
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Per-boot location code signer.
    #[must_use]
    pub const fn codes(&self) -> &Codes {
        &self.codes
    }

    /// Models folder root.
    #[must_use]
    pub fn models_dir(&self) -> &Path {
        &self.models_dir
    }

    pub(crate) async fn current(self: &Arc<Self>, deadline: Instant) -> Result<Vec<Known>, String> {
        let library = Arc::clone(self);
        let scan = move || library.updated();
        match self.scans.run((), left(deadline), scan).await {
            Outcome::Done(list) => Ok(list),
            Outcome::Failed(reason) => Err(reason),
            Outcome::TimedOut => {
                tracing::warn!("the models folder did not answer in time; listing what is known");
                let last = self
                    .last
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .clone();
                Ok(last
                    .unwrap_or_else(|| self::settings_only(&self.models_dir, &self.local_models())))
            }
        }
    }

    /// Lists every local model (`GET /admin/library`, `S-9.7`).
    ///
    /// # Errors
    /// Returns [`LibraryError::Task`] if the disk scan worker fails.
    pub async fn rows(self: Arc<Self>, paths: bool) -> Result<Vec<Row>, LibraryError> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await.map_err(LibraryError::task)?;
        Ok(known
            .into_iter()
            .map(|known| self.row(known, paths))
            .collect())
    }

    fn row(&self, known: Known, paths: bool) -> Row {
        let entries = self.local_models();
        let entry = (known.added_by == "config")
            .then(|| entries.iter().find(|model| model.name == known.name))
            .flatten();
        let status = self.runtime.model_status(&known.name, entry);
        let shown = |path: &PathBuf| {
            if paths {
                path.to_string_lossy().into_owned()
            } else {
                String::new()
            }
        };
        Row {
            name: if !paths && is_location(&known.name) {
                self.codes.code(&known.name).unwrap_or_default()
            } else {
                known.name.clone()
            },
            title: known.title,
            author: known.author,
            quant: known.quant,
            repo: known.repo,
            downloaded: known.files.is_some(),
            size_bytes: if known.files.is_some() { known.size } else { 0 },
            location: known.location,
            removable: known.removable,
            files: known
                .files
                .as_ref()
                .map(|files| files.iter().map(shown).collect()),
            added_by: known.added_by,
            state: status.state.name(),
            error: if paths {
                status.error
            } else {
                status.error.as_deref().map(hide_paths)
            },
            loaded: status.state == RuntimeModelState::Ready,
            reload_required: if known.added_by == "config" {
                status.reload_required
            } else {
                false
            },
            memory_warning: status.memory_warning,
        }
    }

    pub(crate) fn is_loaded(&self, name: &str) -> bool {
        self.runtime.model_status(name, None).state == RuntimeModelState::Ready
    }

    pub(crate) fn header(&self, file: &Path) -> Option<Header> {
        let meta = std::fs::metadata(file).ok()?;
        let stamp = (meta.len(), meta.modified().ok());
        {
            let headers = self.headers.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some((len, modified, header)) = headers.get(file)
                && (*len, *modified) == stamp
            {
                return header.clone();
            }
        }
        let header = self::gguf::read(file);
        let mut headers = self.headers.lock().unwrap_or_else(PoisonError::into_inner);
        if headers.len() >= REMEMBERED {
            headers.clear();
        }
        headers.insert(file.to_path_buf(), (stamp.0, stamp.1, header.clone()));
        header
    }

    /// Reads local model [`Details`] for `given` (`GET /admin/model-info`,
    /// `S-9.17`).
    ///
    /// # Errors
    /// Returns [`LibraryError::Task`] if the disk scan or header worker panics.
    pub async fn details(self: Arc<Self>, given: String) -> Result<Option<Details>, LibraryError> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await.map_err(LibraryError::task)?;
        let Ok(Some(known)) = self.named(known, &given, self::names::Forms::Aliases, false) else {
            return Ok(None);
        };
        let header = self
            .first_header(&known, deadline)
            .await
            .map_err(LibraryError::task)?;
        Ok(Some(self.describe(given, &known, header.as_ref())))
    }

    pub(crate) async fn first_header(
        self: &Arc<Self>,
        known: &Known,
        deadline: Instant,
    ) -> Result<Option<Header>, String> {
        let first = known
            .files
            .as_ref()
            .and_then(|files| files.first().cloned());
        let Some(file) = first else {
            return Ok(None);
        };
        let library = Arc::clone(self);
        let key = file.clone();
        let read = move || library.header(&file);
        match self.reads.run(key, left(deadline), read).await {
            Outcome::Done(header) => Ok(header),
            Outcome::Failed(reason) => Err(reason),
            Outcome::TimedOut => Ok(None),
        }
    }

    fn describe(&self, given: String, known: &Known, header: Option<&Header>) -> Details {
        let file_name = known
            .files
            .as_ref()
            .and_then(|files| files.first())
            .map(|file| file_title(&file.to_string_lossy()));
        let repo = known
            .repo
            .as_deref()
            .map(|repo| repo.rsplit_once(':').map_or(repo, |(repo, _)| repo));
        let names: Vec<&str> = repo.into_iter().chain(file_name.as_deref()).collect();
        let native_context = self::native_context(header);
        let entries = self.local_models();
        let entry = entries
            .iter()
            .find(|model| model.name == known.name && known.added_by == "config")
            .cloned()
            .unwrap_or_else(|| {
                let file = known.files.as_ref().and_then(|files| files.first());
                self::target::downloaded_entry(
                    &known.name,
                    file.map(PathBuf::as_path),
                    native_context,
                )
            });
        let status = self.runtime.model_status(&known.name, Some(&entry));
        let settings = status
            .effective_settings
            .unwrap_or_else(|| LoadSettings::of(&entry));
        Details {
            model: given,
            name: Some(public_name(&known.name)),
            vision: known.vision,
            embedding: self::embedding(header, &names),
            gguf: true,
            quant: known.source_quant.clone().or_else(|| {
                header
                    .and_then(|header| header.file_type)
                    .and_then(self::file_type_name)
                    .map(str::to_owned)
            }),
            native_context,
            size_bytes: known.files.is_some().then_some(known.size),
            downloaded: known.files.is_some(),
            loaded: status.state == RuntimeModelState::Ready,
            load_settings: Some(settings),
        }
    }

    /// Lists suggested model folders (`GET /admin/folders/suggestions`, `S-19.20`).
    ///
    /// # Errors
    /// Returns [`LibraryError::Task`] if the disk worker fails or times out.
    pub async fn suggested_folders(self: Arc<Self>) -> Result<Vec<PathBuf>, LibraryError> {
        let deadline = Instant::now() + self.wait;
        let setup = self.browse_setup();
        let work =
            tokio::task::spawn_blocking(move || suggested(&setup, &|name| std::env::var_os(name)));
        finished(work, deadline).await.map_err(LibraryError::task)
    }

    /// Reads the built-in GGUF chat template of `given`.
    ///
    /// # Errors
    /// Returns [`LibraryError::Task`] if the disk scan worker fails.
    pub async fn chat_template(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<String>, LibraryError> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await.map_err(LibraryError::task)?;
        let Ok(Some(known)) = self.named(known, given, Forms::Aliases, false) else {
            return Ok(None);
        };
        let Some(file) = known.files.and_then(|files| files.into_iter().next()) else {
            return Ok(None);
        };
        let key = file.clone();
        let read = move || gguf::read_template(&file);
        match self.templates.run(key, left(deadline), read).await {
            Outcome::Done(template) => Ok(template),
            Outcome::Failed(reason) => Err(LibraryError::task(reason)),
            Outcome::TimedOut => Ok(None),
        }
    }

    /// Reads GGUF delimiter-shaped vocabulary tokens and template for `given`.
    ///
    /// # Errors
    /// Returns [`LibraryError::Task`] if the disk read fails or times out.
    pub async fn control_source(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<gguf::Source>, LibraryError> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await.map_err(LibraryError::task)?;
        let Ok(Some(known)) = self.named(known, given, Forms::Aliases, false) else {
            return Ok(None);
        };
        let Some(file) = known.files.and_then(|files| files.into_iter().next()) else {
            return Ok(None);
        };
        let key = file.clone();
        let read = move || gguf::read_source(&file);
        match self.word_sources.run(key, left(deadline), read).await {
            Outcome::Done(source) => Ok(source),
            Outcome::Failed(reason) => Err(LibraryError::task(reason)),
            Outcome::TimedOut => Err(LibraryError::task("the disk did not answer in time")),
        }
    }

    /// Reads validation facts for `target` (`POST /admin/models/validate`,
    /// `S-9.21`).
    pub async fn validate_facts(self: &Arc<Self>, target: &Target, template: bool) -> Checked {
        let deadline = Instant::now() + HEADER_WAIT;
        let repo = match &target.source {
            TargetSource::Hub(repo) => {
                Some(repo.rsplit_once(':').map_or(repo.as_str(), |(r, _)| r))
            }
            _ => None,
        };
        let title = target
            .file
            .as_ref()
            .map(|file| file_title(&file.to_string_lossy()));
        let names: Vec<&str> = repo.into_iter().chain(title.as_deref()).collect();
        let mut header = None;
        let mut chat_template = None;
        if let Some(file) = &target.file {
            let path = file.clone();
            if !opened(left(deadline), move || can_open(&path)).await {
                return Checked::Unreadable;
            }
            let library = Arc::clone(self);
            let (key, path) = (file.clone(), file.clone());
            let read = move || library.header(&path);
            header = match self.reads.run(key, left(deadline), read).await {
                Outcome::Done(Some(header)) => Some(header),
                Outcome::Done(None) => return Checked::NotGguf,
                Outcome::Failed(_) | Outcome::TimedOut => return Checked::Unreadable,
            };
            if template {
                let (key, path) = (file.clone(), file.clone());
                let read = move || gguf::read_template(&path);
                chat_template = match self.templates.run(key, left(deadline), read).await {
                    Outcome::Done(text) => text,
                    Outcome::Failed(_) | Outcome::TimedOut => None,
                };
            }
        }
        Checked::Facts(Box::new(Facts {
            vision: target.projector.is_some(),
            embedding: self::embedding(header.as_ref(), &names),
            native_context: self::native_context(header.as_ref()),
            layer_count: header.as_ref().and_then(|header| header.block_count),
            expert_layer_count: header.as_ref().map(expert_layers),
            chat_template,
            quant: target.quant.clone().or_else(|| {
                header
                    .as_ref()
                    .and_then(|header| header.file_type)
                    .and_then(self::file_type_name)
                    .map(str::to_owned)
            }),
            downloaded: target.file.is_some(),
        }))
    }
}

/// Formats S-11.4's short-context warning with thousands separators.
#[must_use]
pub fn short_context_note(limit: u32) -> String {
    format!(
        "This model's own limit is {} tokens, below the {} that Workshop's chat needs, so \
         Workshop's chat may not accept it.",
        grouped(u64::from(limit)),
        grouped(FOUND_CONTEXT)
    )
}

fn grouped(number: u64) -> String {
    let digits = number.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

const FILE_TYPES: [(u64, &str); 33] = [
    (0, "F32"),
    (1, "F16"),
    (2, "Q4_0"),
    (3, "Q4_1"),
    (7, "Q8_0"),
    (8, "Q5_0"),
    (9, "Q5_1"),
    (10, "Q2_K"),
    (11, "Q3_K_S"),
    (12, "Q3_K_M"),
    (13, "Q3_K_L"),
    (14, "Q4_K_S"),
    (15, "Q4_K_M"),
    (16, "Q5_K_S"),
    (17, "Q5_K_M"),
    (18, "Q6_K"),
    (19, "IQ2_XXS"),
    (20, "IQ2_XS"),
    (21, "Q2_K_S"),
    (22, "IQ3_XS"),
    (23, "IQ3_XXS"),
    (24, "IQ1_S"),
    (25, "IQ4_NL"),
    (26, "IQ3_S"),
    (27, "IQ3_M"),
    (28, "IQ2_S"),
    (29, "IQ2_M"),
    (30, "IQ4_XS"),
    (31, "IQ1_M"),
    (32, "BF16"),
    (36, "TQ1_0"),
    (37, "TQ2_0"),
    (38, "MXFP4_MOE"),
];

const EMBEDDING_ARCHITECTURES: [&str; 10] = [
    "modern-bert",
    "nomic-bert",
    "nomic-bert-moe",
    "neo-bert",
    "jina-bert-v2",
    "jina-bert-v3",
    "eurobert",
    "gemma-embedding",
    "pangu-embedded",
    "llama-embed",
];

const EMBEDDING_WORDS: [&str; 8] = [
    "nomic-embed",
    "llama-embed",
    "embed-text",
    "embedding",
    "bge-",
    "gte-",
    "e5-",
    "minilm",
];

pub(crate) fn file_type_name(file_type: u64) -> Option<&'static str> {
    FILE_TYPES
        .iter()
        .find(|(number, _)| *number == file_type)
        .map(|(_, name)| *name)
}

pub(crate) fn native_context(header: Option<&Header>) -> Option<u64> {
    header
        .and_then(|header| header.context_length)
        .filter(|length| *length > 0)
}

pub(crate) fn embedding(header: Option<&Header>, names: &[&str]) -> bool {
    if let Some(pooling) = header.and_then(|header| header.pooling_type) {
        return matches!(pooling, 1..=3);
    }
    let names: Vec<String> = names
        .iter()
        .copied()
        .chain(
            header
                .into_iter()
                .flat_map(|header| header.names.iter().map(String::as_str)),
        )
        .map(|name| name.rsplit('/').next().unwrap_or(name).to_lowercase())
        .collect();
    if names.iter().any(|name| name.contains("rerank")) {
        return false;
    }
    if let Some(header) = header {
        let architecture = header.architecture.as_deref().unwrap_or_default();
        if architecture == "bert" {
            return false;
        }
        if EMBEDDING_ARCHITECTURES.contains(&architecture) {
            return header.cls_tensor == Some(false);
        }
    }
    names
        .iter()
        .any(|name| EMBEDDING_WORDS.iter().any(|word| name.contains(word)))
}

fn is_path_or_link(source: &str) -> bool {
    gateway_hf::is_link(source)
        || is_location(source)
        || source.to_ascii_lowercase().ends_with(".gguf")
}

/// Reads load-time [`FileFacts`] from `file` and `source`.
#[must_use]
pub fn at_load(source: &str, file: &Path, name_quant: Option<&str>) -> FileFacts {
    let header = gguf::read(file);
    let hub = (!is_path_or_link(source)).then_some(source);
    let (repo, source_quant) = match hub.map(|src| src.rsplit_once(':')) {
        Some(Some((repo, quant))) => (Some(repo), Some(quant)),
        Some(None) => (hub, None),
        None => (None, None),
    };
    let title = file_title(&file.to_string_lossy());
    let names: Vec<&str> = repo.into_iter().chain([title.as_str()]).collect();
    FileFacts {
        embedding: embedding(header.as_ref(), &names),
        quant: source_quant
            .or(name_quant)
            .filter(|quant| !quant.is_empty())
            .map(str::to_owned)
            .or_else(|| {
                header
                    .as_ref()
                    .and_then(|header| header.file_type)
                    .and_then(file_type_name)
                    .map(str::to_owned)
            }),
        native_context: native_context(header.as_ref()),
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) author: String,
    pub(crate) quant: String,
    pub(crate) repo: Option<String>,
    pub(crate) source_quant: Option<String>,
    pub(crate) files: Option<Vec<PathBuf>>,
    pub(crate) size: u64,
    pub(crate) location: Option<&'static str>,
    pub(crate) removable: bool,
    pub(crate) added_by: &'static str,
    pub(crate) vision: bool,
    pub(crate) ollama: Option<OllamaTag>,
    pub(crate) link_folder: Option<PathBuf>,
    pub(crate) scan_folder: Option<PathBuf>,
}

pub(crate) fn file_title(path: &str) -> String {
    let last = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match last.len().checked_sub(5) {
        Some(at)
            if last
                .get(at..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".gguf")) =>
        {
            last.get(..at).unwrap_or_default().to_owned()
        }
        _ => last.to_owned(),
    }
}

pub(crate) fn normalised(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let start = if text.starts_with("//") {
        "//"
    } else if text.starts_with('/') {
        "/"
    } else {
        ""
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in text.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.len() > 1 || parts.first().is_some_and(|first| !first.ends_with(':')) {
                    parts.pop();
                }
            }
            other => parts.push(other),
        }
    }
    let joined = format!("{start}{}", parts.join("/"));
    if cfg!(windows) {
        joined.to_lowercase()
    } else {
        joined
    }
}

pub(crate) fn entry(
    models_dir: &Path,
    cache: Option<&Path>,
    model: &ConfiguredModel,
    look: bool,
) -> Known {
    let source = model.source.as_str();
    let mut known = Known {
        name: model.name.clone(),
        title: file_title(source),
        author: "local file".to_owned(),
        quant: "GGUF".to_owned(),
        repo: None,
        source_quant: None,
        files: None,
        size: 0,
        location: None,
        removable: false,
        added_by: "config",
        vision: false,
        ollama: None,
        link_folder: None,
        scan_folder: None,
    };
    if gateway_hf::is_link(source) {
        known.link_folder = Some(gateway_hf::link_folder(models_dir, source));
        if look
            && let Some(file) = gateway_hf::own_link_copy(models_dir, source)
            && let Ok(meta) = std::fs::symlink_metadata(&file)
        {
            known.size = meta.len();
            known.location = Some("gateway");
            known.files = Some(vec![file]);
        }
        return known;
    }
    if is_location(source) || source.to_ascii_lowercase().ends_with(".gguf") {
        let file = PathBuf::from(source);
        let may_look = !PathPolicy::is_network_path(source) && !PathPolicy::without_device(&file);
        if look
            && may_look
            && let Ok(meta) = std::fs::metadata(&file)
            && meta.is_file()
        {
            known.size = meta.len();
            let inside = normalised(&file).starts_with(&format!("{}/", normalised(models_dir)));
            known.location = Some(if inside { "gateway" } else { "path" });
            known.files = Some(vec![file]);
        }
        return known;
    }
    let Ok(parsed) = parse_source(source) else {
        known.title.clone_from(&model.name);
        return known;
    };
    parsed.repo().clone_into(&mut known.title);
    parsed.org().clone_into(&mut known.author);
    parsed.quant().clone_into(&mut known.quant);
    known.repo = Some(source.to_owned());
    known.source_quant = Some(parsed.quant().to_owned());
    let version = look
        .then(|| {
            found::version(
                models_dir,
                cache,
                parsed.org(),
                parsed.repo(),
                parsed.quant(),
            )
        })
        .flatten();
    if let Some(version) = version {
        known.size = version.size;
        known.location = Some(location(&version));
        known.removable = !version.in_cache;
        known.vision = version.projector.is_some();
        known.files = Some(version.all_files());
    }
    known
}

fn location(version: &Version) -> &'static str {
    if version.in_cache {
        "hf_cache"
    } else {
        "gateway"
    }
}

pub(crate) fn download(version: &Version) -> Known {
    Known {
        name: version.name(),
        title: version.repo.clone(),
        author: version.org.clone(),
        quant: version.quant.clone(),
        repo: Some(version.name()),
        source_quant: Some(version.quant.clone()),
        files: Some(version.all_files()),
        size: version.size,
        location: Some(location(version)),
        removable: !version.in_cache,
        added_by: "download",
        vision: version.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

pub(crate) fn hand_put(model: &FolderModel) -> Known {
    let name = model.file.to_string_lossy().into_owned();
    Known {
        title: file_title(&name),
        name,
        author: "local file".to_owned(),
        quant: "GGUF".to_owned(),
        repo: None,
        source_quant: None,
        files: Some(model.all_files()),
        size: model.size,
        location: Some("gateway"),
        removable: true,
        added_by: "models_folder",
        vision: model.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

pub(crate) fn settings_only(models_dir: &Path, local_models: &[ConfiguredModel]) -> Vec<Known> {
    local_models
        .iter()
        .map(|model| entry(models_dir, None, model, false))
        .collect()
}

pub(crate) fn scan(
    models_dir: &Path,
    sources: &Sources,
    local_models: &[ConfiguredModel],
) -> Vec<Known> {
    let mut known: Vec<Known> = local_models
        .iter()
        .map(|model| entry(models_dir, sources.cache.as_deref(), model, true))
        .collect();
    let found = self::disk::listed(&known, local_models, self::disk::found(models_dir, sources));
    known.extend(found);
    self::disk::keep_held(models_dir, sources, &mut known);
    known
}

/// Effective load settings shown in `GET /admin/model-info`.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct LoadSettings {
    /// Context size in tokens; `null` when chosen automatically.
    pub context: Option<u64>,
    gpu_layers: ShownLayers,
    parallel: Option<u32>,
    extra_args: Vec<String>,
    gpus: Option<Vec<u32>>,
    tensor_split: Option<Vec<f64>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
enum ShownLayers {
    Number(i64),
    Text(String),
}

impl LoadSettings {
    /// Builds [`LoadSettings`] from a [`ConfiguredModel`].
    #[must_use]
    pub fn of(model: &ConfiguredModel) -> Self {
        Self {
            context: model.context.map(u64::from),
            gpu_layers: match model.gpu_layers {
                ConfiguredLayers::Auto => ShownLayers::Text("auto".to_owned()),
                ConfiguredLayers::LlamaCpp => ShownLayers::Number(-1),
                ConfiguredLayers::Layers(layers) => ShownLayers::Number(i64::from(layers)),
            },
            parallel: model.parallel,
            extra_args: model.extra_args.clone(),
            gpus: None,
            tensor_split: None,
        }
    }
}

/// Parsed `org/repo[:QUANT]` shape.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoShape {
    /// Owner before `/`.
    pub org: String,
    /// Repo name after `/`.
    pub repo: String,
    /// Optional quant after `:`.
    pub quant: Option<String>,
}

/// Parses `given` when shaped as `org/repo` or `org/repo:QUANT`.
#[must_use]
pub fn repo_shape(given: &str) -> Option<RepoShape> {
    let (repo, quant) = match given.split_once(':') {
        Some((repo, quant)) => (repo, Some(quant)),
        None => (given, None),
    };
    let (org, model) = repo.split_once('/')?;
    (shaped_part(org) && shaped_part(model) && quant.is_none_or(shaped_part)).then(|| RepoShape {
        org: org.to_owned(),
        repo: model.to_owned(),
        quant: quant.map(str::to_owned),
    })
}

impl Details {
    /// Builds remote Hugging Face repo [`Details`].
    #[must_use]
    pub fn of_repo(given: String, quant: Option<String>, facts: RepoFacts) -> Self {
        Self {
            model: given,
            name: None,
            vision: facts.vision,
            embedding: facts.embedding,
            gguf: facts.gguf,
            quant,
            native_context: None,
            size_bytes: None,
            downloaded: false,
            loaded: false,
            load_settings: None,
        }
    }
}

const LOOKED: usize = 4_000;

pub(crate) fn is_weights(name: &str) -> bool {
    if is_metadata(name) {
        return false;
    }
    if has_extension(name, "gguf") {
        return !is_calibration(name);
    }
    let lower = name.to_lowercase();
    has_extension(name, "safetensors")
        || (has_extension(name, "bin")
            && ["pytorch_model", "model", "adapter_model", "consolidated"]
                .iter()
                .any(|start| lower.starts_with(start)))
}

fn walk_finds_weights(folder: &Path, links: &Path) -> bool {
    let mut pending = VecDeque::from([folder.to_path_buf()]);
    let mut looked = 0;
    while let Some(folder) = pending.pop_front() {
        let Ok(read) = std::fs::read_dir(&folder) else {
            continue;
        };
        for entry in read {
            looked += 1;
            if looked > LOOKED {
                return false;
            }
            let Ok(entry) = entry else {
                continue;
            };
            let (Ok(name), Ok(kind)) = (entry.file_name().into_string(), entry.file_type()) else {
                continue;
            };
            if kind.is_dir() {
                let place = folder.join(&name);
                if !name.starts_with('.')
                    && !PathPolicy::credential_folder(Path::new(&name))
                    && !PathPolicy::never_walked(&place, links)
                {
                    pending.push_back(place);
                }
            } else if is_weights(&name) {
                return true;
            }
        }
    }
    false
}

pub(crate) fn suggested(
    setup: &BrowseSetup,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Vec<PathBuf> {
    let apps = &setup.apps;
    let mut places: Vec<PathBuf> = apps
        .lm_studio_settings
        .iter()
        .filter_map(|settings| downloads_folder(settings))
        .collect();
    places.extend(apps.lm_studio.iter().cloned());
    places.extend(apps.ollama.iter().cloned());
    let mut found: Vec<PathBuf> = Vec::new();
    for place in places {
        let Some(real) = real_folder(setup, &place) else {
            continue;
        };
        let refused = PathPolicy::credential_folder(&place)
            || PathPolicy::credential_folder(&real)
            || PathPolicy::system_folder(&place, var).is_some()
            || PathPolicy::system_folder(&real, var).is_some();
        if refused || found.iter().any(|known| same(known, &real)) {
            continue;
        }
        let holds = std::fs::read_dir(&real).is_ok()
            && (!ollama::tags(&real, &apps.links).is_empty()
                || walk_finds_weights(&real, &apps.links));
        if holds {
            found.push(real);
        }
    }
    found
}

/// Model file facts reported by `POST /admin/models/validate`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Facts {
    /// Whether the model has a multimodal projector.
    pub vision: bool,
    /// Whether the model is an embedding model.
    pub embedding: bool,
    /// Native context length from the GGUF header.
    pub native_context: Option<u64>,
    /// Total transformer block count.
    pub layer_count: Option<u64>,
    /// MoE expert layer count (`0` for dense models).
    pub expert_layer_count: Option<u64>,
    /// Built-in GGUF chat template, when requested and present.
    pub chat_template: Option<String>,
    /// Quantization label, when known.
    pub quant: Option<String>,
    /// Whether the model's files exist on disk.
    pub downloaded: bool,
}

/// Outcome of reading a model file for validation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Checked {
    /// Valid GGUF file (or not yet downloaded).
    Facts(Box<Facts>),
    /// File could not be opened or read in time.
    Unreadable,
    /// File is not GGUF.
    NotGguf,
}

fn expert_layers(header: &Header) -> u64 {
    if header.expert_count.unwrap_or(0) == 0 {
        return 0;
    }
    header
        .block_count
        .unwrap_or(0)
        .saturating_sub(header.leading_dense_block_count.unwrap_or(0))
}

async fn opened(limit: Duration, open: impl FnOnce() -> bool + Send + 'static) -> bool {
    tokio::time::timeout(limit, tokio::task::spawn_blocking(open))
        .await
        .is_ok_and(|done| done.unwrap_or(false))
}

fn can_open(file: &Path) -> bool {
    std::fs::File::open(file)
        .and_then(|opened| opened.metadata())
        .is_ok_and(|meta| meta.is_file())
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    pub use crate::hide::Codes;
    use std::path::{Path, PathBuf};

    /// Test GGUF v3 little-endian binary header builder.
    #[derive(Debug, Default)]
    pub struct GgufBuilder {
        kv: Vec<u8>,
        kv_count: u64,
        tensors: Vec<u8>,
        tensor_count: u64,
    }

    impl GgufBuilder {
        #[must_use]
        pub fn new() -> Self {
            Self::default()
        }

        fn key(&mut self, key: &str, kind: u32) {
            self.kv_count += 1;
            self.kv.extend((key.len() as u64).to_le_bytes());
            self.kv.extend(key.as_bytes());
            self.kv.extend(kind.to_le_bytes());
        }

        #[must_use]
        pub fn string(mut self, key: &str, value: &str) -> Self {
            self.key(key, 8);
            self.kv.extend((value.len() as u64).to_le_bytes());
            self.kv.extend(value.as_bytes());
            self
        }

        #[must_use]
        pub fn u32(mut self, key: &str, value: u32) -> Self {
            self.key(key, 4);
            self.kv.extend(value.to_le_bytes());
            self
        }

        #[must_use]
        pub fn bytes(&self) -> Vec<u8> {
            let mut out = b"GGUF".to_vec();
            out.extend(3u32.to_le_bytes());
            out.extend(self.tensor_count.to_le_bytes());
            out.extend(self.kv_count.to_le_bytes());
            out.extend(&self.kv);
            out.extend(&self.tensors);
            out
        }
    }

    /// Writes a synthetic downloaded version `org/repo:quant` under `models`
    /// for tests.
    #[must_use]
    pub fn write_download(
        models: &Path,
        (org, repo, quant): (&str, &str, &str),
        files: &[(&str, &[u8])],
        projector: Option<(&str, &[u8])>,
        record: bool,
    ) -> PathBuf {
        let repo_dir = models.join(org).join(repo);
        let entry = |(path, bytes): (&str, &[u8])| {
            let place = repo_dir.join(path);
            if let Some(parent) = place.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&place, bytes);
            serde_json::json!({"path": path, "size": bytes.len(), "sha256": null})
        };
        let model: Vec<_> = files.iter().map(|file| entry(*file)).collect();
        let mmproj = projector.map(entry);
        if record
            && let Ok(bytes) = serde_json::to_vec_pretty(
                &serde_json::json!({"model": model, "mmproj": mmproj, "helpers": []}),
            )
        {
            let _ = std::fs::write(repo_dir.join(format!(".runvil-{quant}.json")), bytes);
        }
        repo_dir
    }
}

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

#[cfg(test)]
#[path = "library-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "library-facts-tests.rs"]
mod facts_tests;

#[cfg(test)]
#[path = "library-load_settings-tests.rs"]
mod load_settings_tests;

#[cfg(test)]
#[path = "library-repo-tests.rs"]
mod repo_tests;

#[cfg(test)]
#[path = "library-suggested-tests.rs"]
mod suggested_tests;

#[cfg(test)]
#[path = "library-template-tests.rs"]
mod template_tests;

#[cfg(test)]
#[path = "library-validate-tests.rs"]
mod validate_tests;
