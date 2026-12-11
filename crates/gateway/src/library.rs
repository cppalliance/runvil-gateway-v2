//! Every local model on the computer, `GET /admin/library` (S-9.7), one
//! model's details, `GET /admin/model-info?model=` (S-9.17), and its
//! built-in chat template (`template`, S-9.19). Its routes are in
//! [`routes`].
//!
//! The library is the `[[local_model]]` entries, in the file's order,
//! then the models found on disk ([`disk`]): the versions the Gateway
//! downloaded into its models folder ([`found`], S-19.7) and the files put
//! into it by hand (S-19.8), then those in the Hugging Face caches (S-19.6,
//! S-19.40), then LM Studio's, Ollama's and Hermes' (S-19.10 to S-19.13),
//! each listed once (S-19.3, `known`), hidden models left out (S-19.5);
//! the scan folders' models come last (S-19.15 to S-19.17). The models found
//! on disk are kept between updates (S-19.2); each call brings them up to
//! date with the disk first, as do start-up and a finished download.
//!
//! A model's details read its first file's GGUF header ([`gguf`], S-9.16,
//! [`facts`]), remembered while the file's size and modification time stay
//! the same. Every disk read runs on its own, one at a time per subject
//! ([`shared`]), and a request waits at most [`WAIT`] in all: past it, the
//! library answers with the last list it read (or the settings' models,
//! not looked for on disk) and the details without the header. Work that
//! fails answers 500 `blocking_task_failed`. Programs holding the key see
//! no paths ([`hide`], S-3.9).
//!
//! Remove from disk and what it would free (S-19.24 to S-19.28) are in
//! [`remove`]; a model's place and "Show in Explorer" (S-19.29 to S-19.32) in
//! [`reveal`]; the always empty unused companion files (S-19.27) beside the
//! library's own routes; the folder browser and suggested folders (S-19.20
//! to S-19.23) in [`browse`] and `suggested`; cache sizes (S-19.33 to
//! S-19.37) in [`caches`].

pub(crate) mod browse;
pub(crate) mod caches;
pub(crate) mod disk;
pub(crate) mod found;
pub(crate) mod gguf;
pub(crate) mod hide;
pub(crate) mod names;
pub(crate) mod remove;
pub(crate) mod reveal;
mod routes;
pub(crate) mod shared;
pub(crate) mod target;

use self::gguf::Header;
use self::hide::Codes;
use self::hide::hide_paths;
use self::hide::is_location;
use self::hide::public_name;
use self::shared::Outcome;
use self::shared::Shared;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::settings::Alias;
use crate::settings::LocalModel;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::RwLock;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
/// How long a request waits for the disk, in all.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// The most headers remembered.
const REMEMBERED: usize = 256;

/// One row of `GET /admin/library` (S-9.7), in its order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-9.7)"
)]
#[schemars(rename = "LibraryModel")]
pub(crate) struct Row {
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
    /// The load report's warning while loaded (S-12.37): only S-11.4's note
    /// on a model's own limit below 32,768 tokens is built; `null`
    /// otherwise.
    memory_warning: Option<String>,
}

/// `GET /admin/model-info`'s answer: a local model's details (S-9.17), or
/// what Hugging Face says about a repo not on the computer (S-9.18).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-9.17)"
)]
#[schemars(rename = "ModelInfo")]
pub(crate) struct Details {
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

/// A header read, with the file's size and modification time then.
type Remembered = (u64, Option<SystemTime>, Option<Header>);

/// The library's state.
#[derive(Debug)]
pub(crate) struct Library {
    models_dir: PathBuf,
    /// The Hugging Face caches (S-2.17, S-19.40), only ever read, and the
    /// hidden models (S-19.5); set by the builders in [`disk`].
    sources: self::disk::Sources,
    /// The scan folders in effect, replaced at apply (S-19.15).
    scan: self::disk::scan::InEffect,
    /// The models found on disk, kept between updates (S-19.2).
    disk: self::disk::Disk,
    /// The `[[local_model]]` entries in effect, replaced at apply (S-2.9).
    local_models: RwLock<Arc<Vec<LocalModel>>>,
    /// The `[[alias]]` entries in effect, replaced at apply (S-9.12).
    aliases: RwLock<Arc<Vec<Alias>>>,
    models: Models,
    codes: Codes,
    headers: Mutex<HashMap<PathBuf, Remembered>>,
    /// The scan of the disk under way, if any.
    scans: Shared<(), Vec<Known>>,
    /// The header reads under way, by file.
    reads: Shared<PathBuf, Option<Header>>,
    /// The chat template reads under way, by file (S-9.19).
    templates: Shared<PathBuf, Option<String>>,
    /// The control-word source reads under way, by file (S-5.23).
    word_sources: Shared<PathBuf, Option<self::gguf::Source>>,
    /// The last list a scan gave.
    last: Mutex<Option<Vec<Known>>>,
    /// How long a request waits for the disk.
    wait: Duration,
    /// What opens the file manager (S-19.32): never started by test builds.
    opener: self::reveal::Opener,
    /// The folder browser's home folder and drives (S-19.21).
    folders: self::browse::Folders,
    /// The cache sizes (S-19.36).
    caches: self::caches::Caches,
    /// The scan folders whose status walk runs now (S-19.18).
    walks: self::disk::scan::Walks,
}

/// The time left until `deadline`.
fn left(deadline: Instant) -> Duration {
    deadline.saturating_duration_since(Instant::now())
}

impl Library {
    /// The library of `local_models` and the downloads in `models_dir`,
    /// with the states in `models`; or why location codes cannot be made.
    pub(crate) fn new(
        models_dir: PathBuf,
        local_models: Vec<LocalModel>,
        models: Models,
    ) -> Result<Self, String> {
        Ok(Self {
            models_dir,
            sources: self::disk::Sources::default(),
            scan: self::disk::scan::InEffect::default(),
            disk: self::disk::Disk::default(),
            local_models: RwLock::new(Arc::new(local_models)),
            aliases: RwLock::new(Arc::new(Vec::new())),
            models,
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

    /// The `[[local_model]]` entries in effect.
    pub(crate) fn local_models(&self) -> Arc<Vec<LocalModel>> {
        Arc::clone(
            &self
                .local_models
                .read()
                .unwrap_or_else(PoisonError::into_inner),
        )
    }

    /// The entries an apply made take effect (S-2.9): a new entry can be
    /// loaded at once, a changed one loads with its new settings next time.
    ///
    /// The default embedding helper (S-15.37) stays in the list, unless an
    /// entry of the same name takes its place.
    pub(crate) fn set_local_models(&self, mut entries: Vec<LocalModel>) {
        let mut list = self
            .local_models
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let helper = list
            .iter()
            .find(|entry| self.models.helper_layers(&entry.name).is_some())
            .filter(|helper| !entries.iter().any(|entry| entry.name == helper.name))
            .cloned();
        entries.extend(helper);
        *list = Arc::new(entries);
    }

    /// Takes the helper's entry `name` off the list (S-15.37).
    pub(crate) fn remove_helper(&self, name: &str) {
        let mut list = self
            .local_models
            .write()
            .unwrap_or_else(PoisonError::into_inner);
        let entries: Vec<LocalModel> = list
            .iter()
            .filter(|entry| entry.name != name)
            .cloned()
            .collect();
        *list = Arc::new(entries);
    }

    /// Adds the helper's entry `helper` to the list, unless the list has
    /// an entry of its name (S-15.37).
    pub(crate) fn add_helper(&self, helper: LocalModel) {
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

    /// Brings the models found on disk up to date with the disk (S-19.2),
    /// one update at a time, on the calling thread (a download that has
    /// just ended, start-up).
    pub(crate) fn update_now(&self) {
        let _ = self.updated();
    }

    /// [`Self::update_now`]: every local model, in the library's order,
    /// kept as the last list read.
    fn updated(&self) -> Vec<Known> {
        let scan = || {
            let entries = self.local_models();
            let mut all = self::scan(&self.models_dir, &self.sources(), &entries);
            let found = all.split_off(entries.len().min(all.len()));
            (all, found)
        };
        let publish = |list: &[Known]| {
            *self.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(list.to_vec());
        };
        self.disk.update(scan, &self.models, publish)
    }

    /// The names in the last list read, for unit tests.
    #[cfg(test)]
    pub(crate) fn last_names(&self) -> Vec<String> {
        self.last
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .flatten()
            .map(|known| known.name.clone())
            .collect()
    }

    /// The same library, waiting `wait` for the disk.
    #[cfg(test)]
    pub(crate) fn with_wait(mut self, wait: Duration) -> Self {
        self.wait = wait;
        self
    }

    /// Every local model, read from the disk by `deadline`; else the last
    /// list read, or the settings' models not looked for on disk; or why
    /// the scan failed.
    async fn current(self: &Arc<Self>, deadline: Instant) -> Result<Vec<Known>, String> {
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

    /// The library's rows (S-9.7); `paths` says whether the caller may see
    /// paths (the sign-in cookie may, the key may not, S-3.9); or why the
    /// disk could not be read.
    pub(crate) async fn rows(self: Arc<Self>, paths: bool) -> Result<Vec<Row>, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
        Ok(known
            .into_iter()
            .map(|known| self.row(known, paths))
            .collect())
    }

    /// `known`'s row.
    fn row(&self, known: Known, paths: bool) -> Row {
        let (state, error) = self
            .models
            .state(&known.name)
            .unwrap_or((State::Unloaded, None));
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
            state: state.name(),
            error: if paths {
                error
            } else {
                error.as_deref().map(hide_paths)
            },
            loaded: state == State::Ready,
            reload_required: self.reload_required(&known.name, known.added_by),
            memory_warning: self.models.memory_warning(&known.name),
        }
    }

    /// Whether `name`'s model server is running and ready.
    fn is_loaded(&self, name: &str) -> bool {
        self.models.state(name).map(|(state, _)| state) == Some(State::Ready)
    }

    /// The header of `file`, remembered while its size and modification
    /// time stay the same.
    fn header(&self, file: &Path) -> Option<Header> {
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

    /// The details of the local model `given` names (S-9.17), `None` when
    /// it names none, or why the disk could not be read. The disk is
    /// waited for at most the library's wait in all.
    pub(crate) async fn details(self: Arc<Self>, given: String) -> Result<Option<Details>, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
        let Ok(Some(known)) = self.named(known, &given, self::names::Forms::Aliases, false) else {
            return Ok(None);
        };
        let header = self.first_header(&known, deadline).await?;
        Ok(Some(self.describe(given, &known, header.as_ref())))
    }

    /// The header of `known`'s first file, read by `deadline` (else not
    /// known), or why the read failed.
    async fn first_header(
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

    /// The details of `known`, asked for as `given`, with its header.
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
        // What it would load with now: its entry, or the one a model found
        // on disk loads with, then what load route calls keep (S-10.6).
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
        let settings = self.models.in_effect(&known.name, entry);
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
            loaded: self.is_loaded(&known.name),
            load_settings: Some(LoadSettings::of(&settings)),
        }
    }
}

/// The context a downloaded model loads with, unless its own maximum is
/// smaller (PLAN-MVP2.md, the owner's answer to question 1, over S-11.4).
pub(crate) const FOUND_CONTEXT: u64 = 32_768;

/// S-11.4's note for a model found on disk whose own context limit,
/// `limit` tokens, is below the 32,768 Workshop's chat needs (C-5.3,
/// DECISIONS.md D-122), numbers written with thousands separators.
pub(crate) fn short_context_note(limit: u32) -> String {
    format!(
        "This model's own limit is {} tokens, below the {} that Workshop's chat needs, so \
         Workshop's chat may not accept it.",
        grouped(u64::from(limit)),
        grouped(FOUND_CONTEXT)
    )
}

/// `number` with a comma between each group of three digits.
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

use crate::llama::models::FileFacts;
/// llama.cpp's `llama_ftype` names, by number (S-9.16).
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

/// Architectures that are embedding models only when no tensor is named
/// `cls.*` (S-9.16).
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

/// Words in a model's names that make it an embedding model (S-9.16).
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

/// The quant named by a header's `general.file_type`, if llama.cpp's table
/// names it.
pub(crate) fn file_type_name(file_type: u64) -> Option<&'static str> {
    FILE_TYPES
        .iter()
        .find(|(number, _)| *number == file_type)
        .map(|(_, name)| *name)
}

/// The header's context length, when above 0.
pub(crate) fn native_context(header: Option<&Header>) -> Option<u64> {
    header
        .and_then(|header| header.context_length)
        .filter(|length| *length > 0)
}

/// Whether the model is an embedding model (S-9.16), from its header, if
/// it could be read, and `names`: its `org/repo` and its file's name.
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

/// What the model list needs from the file `file` that `model` loads
/// from (S-9.2, S-9.16), read once, when it loads (decision 506): whether
/// its header and names (its `source`'s `org/repo`, its file's name)
/// make it an embedding model, its quant (a `source` `org/repo:QUANT`'s,
/// else `name_quant`, the `QUANT` of the `org/repo:QUANT` a model found on
/// disk was downloaded or cached as, else the header's file type) and its
/// native context. A file that cannot be read leaves them unknown, and only
/// the names decide embedding.
pub(crate) fn at_load(model: &LocalModel, file: &Path, name_quant: Option<&str>) -> FileFacts {
    let header = gguf::read(file);
    let hub = (!crate::download::is_path_or_link(&model.source)).then_some(model.source.as_str());
    let (repo, source_quant) = match hub.map(|source| source.rsplit_once(':')) {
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

use self::disk::FolderModel;
use self::disk::Sources;
use self::disk::ollama::Tag;
use self::found::Version;
use crate::download::pick;
/// A local model as the library knows it.
#[derive(Debug, Clone)]
pub(crate) struct Known {
    pub(crate) name: String,
    pub(crate) title: String,
    pub(crate) author: String,
    /// The library's `quant` (S-9.7).
    pub(crate) quant: String,
    /// `org/repo:QUANT`, for a model from Hugging Face.
    pub(crate) repo: Option<String>,
    /// The `QUANT` of an `org/repo:QUANT` source.
    pub(crate) source_quant: Option<String>,
    /// Its files, model files first, when every one is on disk.
    pub(crate) files: Option<Vec<PathBuf>>,
    pub(crate) size: u64,
    pub(crate) location: Option<&'static str>,
    pub(crate) removable: bool,
    pub(crate) added_by: &'static str,
    /// It has a vision part (S-9.16).
    pub(crate) vision: bool,
    /// The Ollama tag it is (S-19.11), loaded through links (S-19.12).
    pub(crate) ollama: Option<Tag>,
    /// For a model given by a pinned link (S-18.37): the Gateway's own
    /// folder of its file, in use as a whole while it loads (S-19.38).
    pub(crate) link_folder: Option<PathBuf>,
    /// For a model found in a scan folder: that folder, as placed, whose
    /// look found it (S-19.18).
    pub(crate) scan_folder: Option<PathBuf>,
}

/// `path`'s file name without a final `.gguf` (any letter case).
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

/// `path` written one way, without asking the disk: `\` read as `/`,
/// repeated separators, `.` parts and trailing separators removed, `..`
/// taking away the part before it, and in lower case on Windows.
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
                // A drive (`C:`) is never taken away.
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

/// A `[[local_model]]` entry as the library knows it; with `look`, its
/// files are looked for on disk (a download's copies also in the Hugging
/// Face cache `cache`, S-17.18), else it reads as not downloaded.
pub(crate) fn entry(
    models_dir: &Path,
    cache: Option<&Path>,
    model: &LocalModel,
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
    if crate::download::link::is_link(source) {
        // Its file once downloaded (S-18.37), in the Gateway's own place
        // for it, where no link or junction is followed. Not removable: an
        // entry names it.
        known.link_folder = Some(crate::download::link::link_folder(models_dir, source));
        if look
            && let Some(file) = crate::download::link::own_copy(models_dir, source)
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
        // Another computer, or a drive letter with no device now (a network
        // drive not connected), is never looked at: not downloaded.
        let may_look =
            !crate::settings::is_network_path(source) && !self::browse::without_device(&file);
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
    let Ok(parsed) = pick::parse_source(source) else {
        known.title.clone_from(&model.name);
        return known;
    };
    known.title.clone_from(&parsed.repo);
    known.author.clone_from(&parsed.org);
    known.quant.clone_from(&parsed.quant);
    known.repo = Some(source.to_owned());
    known.source_quant = Some(parsed.quant.clone());
    let version = look
        .then(|| found::version(models_dir, cache, &parsed.org, &parsed.repo, &parsed.quant))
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

/// Where a downloaded version is (S-19.14): `gateway`, or `hf_cache` when a
/// file is in the Hugging Face cache.
fn location(version: &Version) -> &'static str {
    if version.in_cache {
        "hf_cache"
    } else {
        "gateway"
    }
}

/// A downloaded version as the library knows it.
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
        // Only a version wholly in the models folder (S-19.14).
        removable: !version.in_cache,
        added_by: "download",
        vision: version.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

/// A file put into the models folder by hand as the library knows it
/// (S-19.8, S-19.14): named by its file's full path.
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
        // S-19.43; false when it sits in a kept place (`remove::kept`).
        removable: true,
        added_by: "models_folder",
        vision: model.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

/// The `[[local_model]]` entries, without looking at the disk.
pub(crate) fn settings_only(models_dir: &Path, local_models: &[LocalModel]) -> Vec<Known> {
    local_models
        .iter()
        .map(|model| entry(models_dir, None, model, false))
        .collect()
}

/// Every local model, in the library's order, read from the disk now:
/// the `[[local_model]]` entries, then the models found on disk that S-19.3
/// lets in (`super::disk`), looked for in `models_dir` and `sources`.
pub(crate) fn scan(
    models_dir: &Path,
    sources: &Sources,
    local_models: &[LocalModel],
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

use crate::settings::GpuLayers;
/// What a model would load with now (S-9.17).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct LoadSettings {
    /// The context size in tokens; null when the Gateway picks it.
    pub(crate) context: Option<u64>,
    /// Layers on the graphics card: "auto" to let the Gateway fit them, -1
    /// to leave them to llama.cpp, or a whole number.
    gpu_layers: ShownLayers,
    /// Requests answered at once; null for the model server's own number.
    parallel: Option<u32>,
    /// Extra model server options, as written.
    extra_args: Vec<String>,
    /// The graphics cards; null in this version.
    gpus: Option<Vec<u32>>,
    /// How the model is split across the cards; null in this version.
    tensor_split: Option<Vec<f64>>,
}

/// `gpu_layers` as the settings write it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[serde(untagged)]
enum ShownLayers {
    /// -1, or a whole number of layers from 0 up.
    Number(i64),
    /// "auto".
    Text(String),
}

impl LoadSettings {
    /// The settings `model`, the settings in effect, gives.
    pub(crate) fn of(model: &LocalModel) -> Self {
        Self {
            context: model.context.map(u64::from),
            gpu_layers: match model.gpu_layers {
                GpuLayers::Auto => ShownLayers::Text("auto".to_owned()),
                GpuLayers::LlamaCpp => ShownLayers::Number(-1),
                GpuLayers::Layers(layers) => ShownLayers::Number(i64::from(layers)),
            },
            parallel: model.parallel,
            extra_args: model.extra_args.clone(),
            gpus: None,
            tensor_split: None,
        }
    }
}

use self::names::shaped_part;
use crate::hf::RepoFacts;
/// A repo name's parts: `org/repo`, with the quant after `:` when given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shape {
    /// The part before `/`.
    pub(crate) org: String,
    /// The part after `/`.
    pub(crate) repo: String,
    /// The part after `:`, when given.
    pub(crate) quant: Option<String>,
}

/// `given`'s parts when it has the shape `org/repo` or `org/repo:QUANT`,
/// each part letters, digits, `-`, `_` and `.`, and not `.` or `..`
/// (S-9.18; the quant too, decision 1 of 16.37).
pub(crate) fn shape(given: &str) -> Option<Shape> {
    let (repo, quant) = match given.split_once(':') {
        Some((repo, quant)) => (repo, Some(quant)),
        None => (given, None),
    };
    let (org, model) = repo.split_once('/')?;
    (shaped_part(org) && shaped_part(model) && quant.is_none_or(shaped_part)).then(|| Shape {
        org: org.to_owned(),
        repo: model.to_owned(),
        quant: quant.map(str::to_owned),
    })
}

impl Details {
    /// The details of the repo `given` names, with its `quant` and what
    /// Hugging Face says (S-9.18).
    pub(crate) fn of_repo(given: String, quant: Option<String>, facts: RepoFacts) -> Self {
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

use self::browse::Setup;
use self::browse::finished;
use self::browse::has_extension;
use self::browse::is_metadata;
use self::browse::real_folder;
use self::browse::same;
use self::disk::ollama;
use self::disk::others::downloads_folder;
use crate::download::pick::is_calibration;
use crate::settings::protected::credential_folder;
use crate::settings::protected::never_walked;
use crate::settings::protected::system_folder;
use std::collections::VecDeque;
use std::ffi::OsString;
/// The most entries the walk looks at in one place.
const LOOKED: usize = 4_000;

/// Whether the file name `name` is a model's weights: a `.gguf` file that is
/// not a calibration file, a `.safetensors` file, or a `.bin` file named
/// `pytorch_model*`, `model*`, `adapter_model*` or `consolidated*` (letter
/// case ignored); never a macOS `._` file.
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

/// Whether a weights file is found breadth first under `folder`.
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
                    && !credential_folder(Path::new(&name))
                    && !never_walked(&place, links)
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

/// The suggested folders of `setup` (S-19.20), as the disk names them; the
/// system's variables read through `var`.
pub(crate) fn suggested(setup: &Setup, var: &dyn Fn(&str) -> Option<OsString>) -> Vec<PathBuf> {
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
        let refused = credential_folder(&place)
            || credential_folder(&real)
            || system_folder(&place, var).is_some()
            || system_folder(&real, var).is_some();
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

impl Library {
    /// The suggested folders (S-19.20), read from the disk by the
    /// library's wait; or why the disk work failed.
    pub(crate) async fn suggested_folders(self: Arc<Self>) -> Result<Vec<PathBuf>, String> {
        let deadline = Instant::now() + self.wait;
        let setup = self.browse_setup();
        let work =
            tokio::task::spawn_blocking(move || suggested(&setup, &|name| std::env::var_os(name)));
        finished(work, deadline).await
    }
}

use self::names::Forms;
impl Library {
    /// The built-in chat template of the local model `given` names (S-9.19):
    /// `None` when it names none, its file is not on disk, the header has
    /// none or it is over 512 KiB, or the disk did not answer in time; or
    /// why the disk could not be read.
    pub(crate) async fn chat_template(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<String>, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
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
            Outcome::Failed(reason) => Err(reason),
            Outcome::TimedOut => Ok(None),
        }
    }
}

impl Library {
    /// What S-5.23 reads of the first file of the local model `given`
    /// names: its vocabulary's delimiter-shaped tokens, special tokens and
    /// template, read as [`gguf::read_source`] says, one read at a time per
    /// file. `Ok(None)` when it names no model, its file is not on disk or
    /// is not GGUF; `Err` when the disk could not be read in time, so a
    /// caller does not keep what it built without it.
    pub(crate) async fn control_source(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<gguf::Source>, String> {
        let deadline = Instant::now() + self.wait;
        let known = self.current(deadline).await?;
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
            Outcome::Failed(reason) => Err(reason),
            Outcome::TimedOut => Err("the disk did not answer in time".to_owned()),
        }
    }
}

use self as facts;
use self::target::HEADER_WAIT;
use self::target::Source;
use self::target::Target;
/// What a model's file gives the validate answer (S-9.21).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Facts {
    /// Whether it has a vision part (S-9.16).
    pub(crate) vision: bool,
    /// Whether it is an embedding model (S-9.16).
    pub(crate) embedding: bool,
    /// The header's context length; `None` without a file on disk.
    pub(crate) native_context: Option<u64>,
    /// The header's block count.
    pub(crate) layer_count: Option<u64>,
    /// The block count less the leading dense blocks when the model has
    /// experts, else 0; `None` without a file on disk.
    pub(crate) expert_layer_count: Option<u64>,
    /// The built-in chat template, when asked for and the file has one.
    pub(crate) chat_template: Option<String>,
    /// Its quantization, when known.
    pub(crate) quant: Option<String>,
    /// Whether its file is on the computer.
    pub(crate) downloaded: bool,
}

/// What reading a model's file found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Checked {
    /// A GGUF file, or no file on the computer yet.
    Facts(Box<Facts>),
    /// The file cannot be opened or read in time.
    Unreadable,
    /// The file is not GGUF.
    NotGguf,
}

/// The expert layers of `header` (S-9.21): `block_count` less the leading
/// dense blocks when it has experts, else 0.
fn expert_layers(header: &Header) -> u64 {
    if header.expert_count.unwrap_or(0) == 0 {
        return 0;
    }
    header
        .block_count
        .unwrap_or(0)
        .saturating_sub(header.leading_dense_block_count.unwrap_or(0))
}

/// Whether `open` says a file can be opened as a file, within `limit`: a
/// file that does not answer in time is unreadable (S-8.5, R-7). The
/// opener is a parameter so that a test can give one that never returns.
async fn opened(limit: Duration, open: impl FnOnce() -> bool + Send + 'static) -> bool {
    tokio::time::timeout(limit, tokio::task::spawn_blocking(open))
        .await
        .is_ok_and(|done| done.unwrap_or(false))
}

/// Whether `file` can be opened as a file.
fn can_open(file: &Path) -> bool {
    std::fs::File::open(file)
        .and_then(|opened| opened.metadata())
        .is_ok_and(|meta| meta.is_file())
}

impl Library {
    /// What `target`'s first file gives (S-9.21), `template` asking for the
    /// built-in chat template too. A model with no file on the computer
    /// gives only what its name gives.
    pub(crate) async fn validate_facts(
        self: &Arc<Self>,
        target: &Target,
        template: bool,
    ) -> Checked {
        let deadline = Instant::now() + HEADER_WAIT;
        let repo = match &target.source {
            Source::Hub(repo) => Some(repo.rsplit_once(':').map_or(repo.as_str(), |(r, _)| r)),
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
            embedding: facts::embedding(header.as_ref(), &names),
            native_context: facts::native_context(header.as_ref()),
            layer_count: header.as_ref().and_then(|header| header.block_count),
            expert_layer_count: header.as_ref().map(expert_layers),
            chat_template,
            quant: target.quant.clone().or_else(|| {
                header
                    .as_ref()
                    .and_then(|header| header.file_type)
                    .and_then(facts::file_type_name)
                    .map(str::to_owned)
            }),
            downloaded: target.file.is_some(),
        }))
    }
}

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
