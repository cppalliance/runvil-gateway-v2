//! Idle unload (S-10.14 to S-10.17) and the saving of conversations before
//! it (S-10.18, S-10.21), by a watcher that checks every 15 seconds (every
//! half of the idle time when that is shorter; every second while the idle
//! time that applies is 0, when it reads the settings again).
//!
//! The idle time that applies is `[local] idle_unload_seconds`, but 0 while
//! `pin_in_memory` is on or `load_on_request` is off (S-10.15). A due model
//! is saved (when keeping is on and the rules and checks allow it), then
//! unloaded as an ordinary unload without `force`, only if it is still due
//! after the save with the settings as they are by then; else the save is
//! deleted and it stays. The check itself ([`Loads::idle_check`]) takes no
//! clock of its own: a test moves a model's last-used time back instead.

use crate::library::gguf::Header;
use crate::llama::loads::Loads;
use crate::llama::loads::saves;
use crate::llama::loads::saves::Fingerprint;
use crate::llama::loads::saves::Kept;
use crate::llama::loads::saves::allowed;
use crate::llama::loads::saves::estimate;
use crate::llama::loads::saves::limit;
use crate::llama::loads::saves::not_saved;
use crate::llama::loads::stop;
use crate::llama::models::SaveFacts;
use crate::llama::models::Starter;
use crate::llama::models::Unload;
use crate::settings::Loading;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// How long what a save reads off the disk may take (S-8.5, R-7).
const READ_LIMIT: Duration = Duration::from_secs(60);

/// What a save reads off the disk, in one blocking job: the model file's
/// header, the fingerprint and the free space of the save folder.
pub(super) struct Prepared {
    header: Option<Header>,
    fingerprint: Fingerprint,
    free: Option<u64>,
}

/// A reader of what the save of a model needs of the disk.
pub(super) type Prepare = Arc<dyn Fn(&str, &SaveFacts) -> Prepared + Send + Sync>;

/// The blocking read.
pub(super) fn prepare(name: &str, facts: &SaveFacts) -> Prepared {
    let fingerprint = Fingerprint::of(name, &facts.file, &facts.program, &facts.args);
    Prepared {
        header: crate::library::gguf::read(&facts.file),
        free: fingerprint.folder().and_then(crate::system::free_space),
        fingerprint,
    }
}

/// How often the watcher checks while idle unload applies (S-10.14).
const CHECK_EVERY: Duration = Duration::from_secs(15);

/// The idle time that applies, in seconds (S-10.15): 0 with `pinned`
/// (`pin_in_memory`) or without `load_on_request`.
pub(super) fn idle_time(loading: &Loading, pinned: bool) -> u64 {
    if pinned || !loading.load_on_request {
        return 0;
    }
    loading.idle_unload_seconds
}

/// How long the watcher waits before its next check when the idle time
/// that applies is `idle` seconds (S-10.14).
pub(super) fn wait_for(idle: u64) -> Duration {
    if idle == 0 {
        return Duration::from_secs(1);
    }
    CHECK_EVERY.min(Duration::from_millis(idle.saturating_mul(500)))
}

/// What began a load: a load route call has a number, a request's load has
/// none (S-10.16).
pub(super) fn starter(call: Option<u64>) -> Starter {
    if call.is_some() {
        Starter::Route
    } else {
        Starter::Request
    }
}

impl Loads {
    /// The keys in effect and the idle time that applies now.
    fn idle_now(&self) -> (Loading, u64) {
        let loading = self.loading();
        let pinned = self.loader.hold_now().pin_in_memory;
        let idle = idle_time(&loading, pinned);
        (loading, idle)
    }

    /// Drops the kept save: clearing the working files (S-19.38).
    pub(crate) fn drop_kept_save(&self) {
        self.loader.saves.delete();
    }

    /// Keeps `kept` as the one save (S-10.20), for tests.
    #[cfg(test)]
    pub(super) fn keep_save(&self, kept: Kept) {
        self.loader.saves.keep(kept);
    }

    /// Whether a save is kept.
    #[cfg(test)]
    pub(super) fn kept_save(&self) -> bool {
        self.loader.saves.is_kept()
    }

    /// Starts the watcher on the running async runtime; it ends when the
    /// Gateway stops.
    pub(crate) fn watch_idle(self: &Arc<Self>) {
        let loads = Arc::clone(self);
        tokio::spawn(async move {
            loop {
                let (_, idle) = loads.idle_now();
                tokio::time::sleep(wait_for(idle)).await;
                if loads.loader.models.is_stopping() {
                    return;
                }
                loads.idle_check().await;
            }
        });
    }

    /// One check: unloads every model due for idle unload; the names of
    /// those unloaded (S-10.14).
    pub(crate) async fn idle_check(self: &Arc<Self>) -> Vec<String> {
        self.idle_check_with(&(Arc::new(prepare) as Prepare), READ_LIMIT)
            .await
    }

    /// [`Self::idle_check`] reading what a save needs of the disk with
    /// `prepare`, within `limit`.
    pub(super) async fn idle_check_with(
        self: &Arc<Self>,
        prepare: &Prepare,
        limit: Duration,
    ) -> Vec<String> {
        let (loading, idle) = self.idle_now();
        let due = self.loader.models.idle_models(
            Duration::from_secs(idle),
            loading.idle_unload_requested_only,
        );
        let mut unloaded = Vec::new();
        for name in due {
            if self.idle_unload(&name, prepare, limit).await {
                unloaded.push(name);
            }
        }
        unloaded
    }

    /// Saves the conversations of `name` if wanted, then unloads it if it
    /// is still due (S-10.18); whether it was unloaded. The save is kept
    /// before the unload, so that a load right after it finds the save,
    /// and a delete that happened since the save began wins (S-10.20).
    async fn idle_unload(self: &Arc<Self>, name: &str, prepare: &Prepare, limit: Duration) -> bool {
        let (models, saves) = (&self.loader.models, &self.loader.saves);
        let checked = Instant::now();
        let since = saves.generation();
        let made = if self.loading().idle_unload_save_slots {
            self.saved(name, checked, (prepare, limit)).await
        } else {
            None
        };
        // The settings as they are now, after the save.
        let (loading, idle) = self.idle_now();
        let (due, only) = (
            Duration::from_secs(idle),
            loading.idle_unload_requested_only,
        );
        let token = match made {
            Some(kept) if loading.idle_unload_save_slots && models.is_due(name, due, only) => {
                saves.keep_since(kept, since)
            }
            Some(kept) => {
                kept.delete_files();
                None
            }
            None => None,
        };
        let Some((unload, seconds)) = models.unload_if_due(name, due, only) else {
            if let Some(token) = token {
                saves.withdraw(token);
            }
            return false;
        };
        if let Unload::Stop(server) = unload {
            stop(server).await;
        }
        tracing::info!("model \"{name}\": unloaded after {seconds} s idle");
        true
    }

    /// The save of `name`'s conversations, when the rules and checks allow
    /// it and a slot was saved (S-10.18, S-10.21); `checked` is when it
    /// was found due. What it reads off the disk is one blocking job that
    /// `prepare` does within `within` (R-7): past it nothing is saved.
    async fn saved(
        &self,
        name: &str,
        checked: Instant,
        (prepare, within): (&Prepare, Duration),
    ) -> Option<Kept> {
        let models = &self.loader.models;
        let facts = models.save_facts(name)?;
        let (job, owned, wanted) = (Arc::clone(prepare), name.to_owned(), facts.clone());
        let read = tokio::task::spawn_blocking(move || job(&owned, &wanted));
        let Ok(Ok(Prepared {
            header,
            fingerprint,
            free,
        })) = tokio::time::timeout(within, read).await
        else {
            tracing::warn!(
                "model \"{name}\": reading its file for the save took too long; its conversations are not saved"
            );
            return None;
        };
        if let Some(reason) = not_saved(&facts.args, header.as_ref()) {
            tracing::info!("model \"{name}\": its conversations are not saved: {reason}");
            return None;
        }
        let folder = fingerprint.folder()?.to_path_buf();
        let estimate = header
            .as_ref()
            .and_then(|header| estimate(header, &facts.args, facts.context));
        let limit = limit(std::env::var("RUNVIL_SLOT_SAVE_MAX_BYTES").ok().as_deref());
        if let Err(reason) = allowed(estimate, limit, free) {
            tracing::info!("model \"{name}\": its conversations are not saved: {reason}");
            return None;
        }
        let quiet = || models.quiet_since(name, checked);
        let slots = saves::save(
            (facts.port, &facts.key),
            &folder,
            &quiet,
            (saves::ANSWER, limit),
        )
        .await;
        if slots.is_empty() {
            return None;
        }
        Some(Kept {
            fingerprint,
            folder,
            slots,
        })
    }
}

use crate::download::hub::Hub;
use crate::download::list;
use crate::download::pick;
use crate::http::error::ApiError;

use crate::llama::routes::EmbeddingState;
use crate::llama::routes::Resolved;
use crate::settings::LocalModel;
/// How long working out what a choice would download may take (S-8.3).
const RESOLVE_LIMIT: Duration = Duration::from_secs(60);

impl Loads {
    /// Takes the embedding model setting `setting` (`[local]
    /// embedding_model` as written), fixed for the run (S-15.36).
    pub(crate) fn set_embedding_model(&self, setting: Option<String>) {
        *self
            .embedding_model
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = setting;
    }

    /// The embedding model in effect and what it is downloaded as.
    pub(crate) fn embedding_names(&self) -> Names {
        let setting = self
            .embedding_model
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        Names::of(setting.as_deref())
    }

    /// Adds the helper for the embedding model in effect when it is not
    /// there yet, running with `layers` as its fixed `--n-gpu-layers`
    /// (S-15.37), and gives its name. Requests arriving together all get
    /// the same helper, with the layers the first decided. Its entry has
    /// the embedding model's name, what is downloaded as its `source` and
    /// no other setting but its kind, which makes it an embedding model
    /// before its file is read (S-9.2).
    pub(crate) fn add_helper(&self, layers: i64) -> String {
        let names = self.embedding_names();
        if self.loader.models.is_replaced(&names.name) {
            // Still going after a replacement: no second entry of its name.
            return names.name;
        }
        // In the model list before it is marked, so whoever finds it
        // marked finds its entry.
        self.library.add_helper(LocalModel {
            name: names.name.clone(),
            source: names.download(),
            kind: Some("embedding".to_owned()),
            ..LocalModel::default()
        });
        self.loader.models.add_helper_once(&names.name, layers)
    }

    /// What an apply does to the helper (S-15.37, S-2.9): when a configured
    /// entry of its name took its place it is an ordinary model from now
    /// on; else, when `changed` (the embedding model's name or download, or
    /// its device, no longer matches), it is taken off the model list and
    /// its name is given, for [`Self::unload_replaced_helper`].
    pub(crate) fn apply_embedding(
        &self,
        changed: bool,
        configured: &[LocalModel],
    ) -> Option<String> {
        let models = &self.loader.models;
        let name = models.helper_name()?;
        if configured.iter().any(|entry| entry.name == name) {
            models.unmark_helper(&name);
            return None;
        }
        if !changed {
            return None;
        }
        self.library.remove_helper(&name);
        models.drop_helper(&name);
        Some(name)
    }

    /// Unloads the helper `name` an apply took off the list, even
    /// mid-reply (as the unload route's `force` does), then forgets it.
    pub(crate) async fn unload_replaced_helper(&self, name: &str) {
        if let Err(error) = self.unload_known(name, true).await {
            tracing::warn!("the replaced embedding helper \"{name}\" was not unloaded: {error:?}");
        }
        self.loader.models.forget(name);
    }

    /// Whether a model with exactly the embedding model's name is in the
    /// list and is no helper: a configured model answers as configured
    /// (S-15.36).
    pub(crate) fn embedding_configured(&self) -> bool {
        let name = self.embedding_names().name;
        self.loader.models.helper_layers(&name).is_none()
            && self
                .library
                .local_models()
                .iter()
                .any(|entry| entry.name == name)
    }

    /// S-15.40's answer.
    pub(crate) fn embedding_state(&self) -> EmbeddingState {
        let names = self.embedding_names();
        let default = Names::of(None);
        let models = &self.loader.models;
        let loaded = models.is_ready(&names.name);
        let helper_loaded = loaded
            || models
                .helper_name()
                .is_some_and(|helper| models.is_ready(&helper));
        EmbeddingState {
            custom: names.custom(),
            embedding_model: names.name,
            gguf_repo: names.gguf_repo,
            default_model: default.name,
            default_gguf_repo: default.gguf_repo,
            loaded,
            helper_loaded,
            device: self.loading().embedding_device.name(),
        }
    }

    /// Unloads the helper, even mid-reply (S-15.42); a configured model
    /// that answers for the setting is not touched.
    pub(crate) async fn unload_helper(&self) -> Result<(), ApiError> {
        match self.loader.models.helper_name() {
            Some(name) => self.unload_known(&name, true).await.map(|_| ()),
            None => Ok(()),
        }
    }

    /// What choosing `name` (its shape checked) as the embedding model
    /// would download, without downloading anything (S-15.41).
    pub(crate) async fn resolve(&self, name: &str) -> Resolved {
        let names = Names::of(Some(name));
        let failed = |reason: String| Resolved {
            model: name.to_owned(),
            repo: None,
            files: None,
            on_disk: false,
            size_bytes: None,
            error: Some(format!(
                "No GGUF embedder found for \"{name}\" in {}: {reason}",
                names.gguf_repo
            )),
        };
        let planned = tokio::time::timeout(RESOLVE_LIMIT, self.plan(&names)).await;
        match planned {
            Ok(Ok(planned)) => Resolved {
                model: name.to_owned(),
                repo: Some(names.gguf_repo.clone()),
                ..planned
            },
            Ok(Err(reason)) => failed(reason),
            Err(_) => failed(format!(
                "Hugging Face did not answer within {} seconds",
                RESOLVE_LIMIT.as_secs()
            )),
        }
    }

    /// The files of `names`' download as a download plans them: the file
    /// list from Hugging Face, each file looked for in the models folder;
    /// when the list cannot be had, a version found on the computer (the
    /// models folder or the Hugging Face cache, S-19) answers.
    async fn plan(&self, names: &Names) -> Result<Resolved, String> {
        let source = pick::parse_source(&names.download())?;
        let listed = async {
            let hub = Hub::new(&self.hub.base_url, None)?;
            let files = list::list(&hub, &source.org, &source.repo)
                .await
                .map_err(|error| error.text(&source.repo_name(), list::Advice::Settings))?;
            pick::version_files(&files, &source.quant)
        }
        .await;
        match listed {
            Ok(version) => {
                let folder = self.hub.models_dir.join(&source.org).join(&source.repo);
                let on_disk = version
                    .iter()
                    .all(|file| crate::download::record::has_counted_copy(&folder, file));
                let size: u64 = version.iter().map(|file| file.size).sum();
                Ok(Resolved {
                    model: String::new(),
                    repo: None,
                    files: Some(version.into_iter().map(|file| file.path).collect()),
                    on_disk,
                    size_bytes: (!on_disk).then_some(size),
                    error: None,
                })
            }
            Err(reason) => {
                let found = self.find(Some(&names.download())).await;
                match found.ok().and_then(|target| target.file) {
                    Some(file) => Ok(Resolved {
                        model: String::new(),
                        repo: None,
                        files: Some(vec![repo_path(
                            &file,
                            &self.hub.models_dir.join(&source.org).join(&source.repo),
                        )]),
                        on_disk: true,
                        size_bytes: None,
                        error: None,
                    }),
                    None => Err(reason),
                }
            }
        }
    }
}

/// The path in the repo of `file`, a file of a version found on the
/// computer: below the repo's folder in the models folder, or below a
/// `snapshots/<revision>/` folder of the Hugging Face cache; else its name.
fn repo_path(file: &std::path::Path, repo_dir: &std::path::Path) -> String {
    let joined = |path: &std::path::Path| {
        path.components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/")
    };
    if let Ok(inside) = file.strip_prefix(repo_dir) {
        return joined(inside);
    }
    let parts: Vec<_> = file.components().collect();
    let snapshot = parts
        .iter()
        .position(|part| part.as_os_str() == "snapshots");
    if let Some(at) = snapshot.filter(|at| at + 2 < parts.len()) {
        return joined(&parts[at + 2..].iter().collect::<std::path::PathBuf>());
    }
    file.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

use crate::llama::models::Slot;
use crate::settings::CoResidency;
/// What decides which models give way.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Rules {
    /// `max_loaded_models`; 0 is no limit.
    pub(crate) limit: usize,
    /// `co_residency`.
    pub(crate) co: CoResidency,
    /// The load's `keep_loaded` (S-10.12; a request that loads counts as
    /// `true`, S-10.2).
    pub(crate) keep_loaded: bool,
}

/// Why no room can be made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The limit is reached and no model can be unloaded (S-10.11).
    Busy {
        /// `max_loaded_models`.
        limit: usize,
    },
}

/// The next step of making room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Next {
    /// There is room.
    Done,
    /// This model is to be unloaded, then the step is taken again.
    Unload(String),
    /// More room is needed and no model can be unloaded.
    Stuck(Refusal),
}

/// The next step with `slots`, the other models that occupy room.
pub(crate) fn next(slots: &[Slot], rules: &Rules) -> Next {
    let least_recently_used = || {
        slots
            .iter()
            .filter(|slot| slot.candidate)
            .min_by_key(|slot| slot.last_used)
            .map(|slot| slot.name.clone())
    };
    // The limit first, in every mode (S-10.11).
    if rules.limit > 0 && slots.len() >= rules.limit {
        return least_recently_used().map_or(
            Next::Stuck(Refusal::Busy { limit: rules.limit }),
            Next::Unload,
        );
    }
    // Not asked to keep the others: every candidate goes (S-10.12 step 2).
    if rules.co != CoResidency::Off && !rules.keep_loaded {
        return least_recently_used().map_or(Next::Done, Next::Unload);
    }
    Next::Done
}

/// The models, in the order they would be unloaded, to make room with
/// `slots`; the refusal when that cannot be done, in which case nothing is
/// to be unloaded.
pub(crate) fn would_unload(mut slots: Vec<Slot>, rules: &Rules) -> Result<Vec<String>, Refusal> {
    let mut out = Vec::new();
    loop {
        match next(&slots, rules) {
            Next::Done => return Ok(out),
            Next::Stuck(refusal) => return Err(refusal),
            Next::Unload(name) => {
                slots.retain(|slot| slot.name != name);
                out.push(name);
            }
        }
    }
}

use crate::http::error::ErrorType;
use crate::library::hide::public_name;
use crate::llama::loads::error;
use axum::http::StatusCode;
/// The error for a refusal (S-10.11) of loading `name`.
fn refused(name: &str, refusal: Refusal) -> ApiError {
    let Refusal::Busy { limit } = refusal;
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "model_busy",
        format!(
            "cannot load `{name}`: {limit} model(s) may be loaded at once and all are busy; try again shortly"
        ),
    )
    .retry_after()
}

impl Loads {
    /// Unloads other models until `name` has room (S-10.11, S-10.12),
    /// adding their public names to `evicted`; or the refusal, with nothing
    /// unloaded. `keep_loaded` is the load's own ask.
    pub(super) async fn make_room(
        &self,
        name: &str,
        keep_loaded: bool,
        evicted: &mut Vec<String>,
    ) -> Result<(), ApiError> {
        self.make_room_stepping(name, keep_loaded, evicted, &mut || {})
            .await
    }

    /// [`Self::make_room`], calling `between` after each model is chosen
    /// and before it is unloaded, where unit tests change the models.
    pub(super) async fn make_room_stepping(
        &self,
        name: &str,
        keep_loaded: bool,
        evicted: &mut Vec<String>,
        between: &mut (dyn FnMut() + Send),
    ) -> Result<(), ApiError> {
        let models = &self.loader.models;
        // The default embedding helper is never refused for lack of room
        // and never unloads another model (S-10.13).
        if models.helper_layers(name).is_some() {
            return Ok(());
        }
        let loading = self.loading();
        let rules = Rules {
            limit: loading.max_loaded_models,
            co: loading.co_residency,
            keep_loaded,
        };
        // The whole plan first: a refusal unloads nothing (S-10.12).
        would_unload(models.room_slots(name), &rules).map_err(|refusal| refused(name, refusal))?;
        loop {
            // Never refused from here on: what cannot be unloaded any more
            // is left, and the load goes ahead.
            let Next::Unload(other) = next(&models.room_slots(name), &rules) else {
                return Ok(());
            };
            between();
            // `None`: it began answering meanwhile; choose again.
            let Some(server) = models.evict_named(&other) else {
                tokio::task::yield_now().await;
                continue;
            };
            tracing::info!("unloading model \"{other}\" to make room for \"{name}\"");
            stop(server).await;
            evicted.push(public_name(&other));
        }
    }
}

use crate::chat::online::not_local;
use crate::http::Gate;
use crate::llama::loads::parse;
use crate::llama::loads::routes::read;
use crate::llama::loads::routes::whose;
use crate::llama::loads::settings;
use axum::extract::Request;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
/// `POST /models/load`'s body (S-4.13), for the OpenAPI document only:
/// [`load`] reads the body itself.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The model to load (S-4.13).")]
pub(crate) struct RouterLoadRequest {
    /// The model's name; any other field is ignored.
    pub(crate) model: String,
}

/// The answer of `POST /models/load` and `POST /models/unload` (S-4.13).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "RouterDone")]
pub(crate) struct Done {
    /// Always true.
    success: bool,
    /// The model's public name.
    model: String,
}

impl Done {
    /// Done with the model named `name`.
    fn with(name: &str) -> Self {
        Self {
            success: true,
            model: public_name(name),
        }
    }
}

/// `POST /models/load` (S-4.13): as `POST /admin/load-model` with only
/// `model` (S-10.5).
pub(crate) async fn load(gate: Arc<Gate>, request: Request) -> Result<Done, ApiError> {
    let loads: &Arc<Loads> = &gate.loads;
    let whose = whose(&request)?;
    let (bytes, _) = read(request).await?;
    let (model, _) = parse(&bytes, &[])?;
    if gate.chat.providers.has(&model) {
        return Err(not_local(&model, true));
    }
    let loaded = loads
        .load_calling(&model, (false, whose), (settings(&Map::new()), false))
        .await?;
    Ok(Done::with(&loaded.name))
}

/// `POST /models/unload` (S-4.13): as `POST /admin/unload-model` (S-10.8).
pub(crate) async fn unload(gate: Arc<Gate>, request: Request) -> Result<Done, ApiError> {
    let loads: &Arc<Loads> = &gate.loads;
    let (bytes, _) = read(request).await?;
    let (model, flags) = parse(&bytes, &["force"])?;
    if gate.chat.providers.has(&model) {
        return Err(not_local(&model, true));
    }
    let force = flags.first().copied().unwrap_or_default();
    let (name, _) = loads.unload(&model, force).await?;
    Ok(Done::with(&name))
}

use crate::system::cards::Card;
/// The built-in default embedding model's Hugging Face name (R-63).
pub(crate) const DEFAULT_NAME: &str = "unsloth/bge-small-en-v1.5";

/// The quant downloaded when the name gives none (S-15.36).
const DEFAULT_QUANT: &str = "F16";

/// A card with at least this much memory free takes `auto`'s helper
/// (S-15.37): 1 GiB.
const FREE_FOR_CARD: u64 = 1_073_741_824;

/// The embedding model in effect and what it is downloaded as (S-15.36).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Names {
    /// Its name: `[local] embedding_model` without surrounding spaces, or
    /// the built-in default's when that is left out or blank. It is the
    /// helper's name too (S-15.37).
    pub(crate) name: String,
    /// Its GGUF repo: the name's own repo when it holds `gguf` as a whole
    /// word (split at anything that is not a letter or digit, any letter
    /// case), else `<repo>-GGUF`.
    pub(crate) gguf_repo: String,
    /// The quant downloaded: the name's `:QUANT`, else `F16`.
    pub(crate) quant: String,
}

impl Names {
    /// The names for the `[local] embedding_model` setting `setting`.
    pub(crate) fn of(setting: Option<&str>) -> Self {
        let name = setting
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .unwrap_or(DEFAULT_NAME);
        let (repo, quant) = match name.split_once(':') {
            Some((repo, quant)) => (repo, quant),
            None => (name, DEFAULT_QUANT),
        };
        let gguf = repo
            .split(|c: char| !c.is_ascii_alphanumeric())
            .any(|word| word.eq_ignore_ascii_case("gguf"));
        Self {
            name: name.to_owned(),
            gguf_repo: if gguf {
                repo.to_owned()
            } else {
                format!("{repo}-GGUF")
            },
            quant: quant.to_owned(),
        }
    }

    /// What is downloaded: `<GGUF repo>:<QUANT>`.
    pub(crate) fn download(&self) -> String {
        format!("{}:{}", self.gguf_repo, self.quant)
    }

    /// Whether the setting names a model other than the built-in default.
    pub(crate) fn custom(&self) -> bool {
        !self.name.eq_ignore_ascii_case(DEFAULT_NAME)
    }

    /// Whether `given` names the embedding model in a form a request may
    /// use (S-15.32): its name, its GGUF repo or `<GGUF repo>:<QUANT>`,
    /// letter case ignored.
    pub(crate) fn is_form(&self, given: &str) -> bool {
        given.eq_ignore_ascii_case(&self.name)
            || given.eq_ignore_ascii_case(&self.gguf_repo)
            || given.eq_ignore_ascii_case(&self.download())
    }
}

/// S-15.39 step 1's message for a name too short, too long or holding a
/// control character.
const LENGTH: &str = "local.embedding_model must be a Hugging Face repo id of 1 to 512 characters";

/// S-15.39 step 1's message for a name that is not `org/repo` or
/// `org/repo:QUANT`.
const SHAPE: &str = "local.embedding_model: the Gateway runs embedding models as GGUF files in the model server; give org/repo or org/repo:QUANT";

/// S-15.39's step 1 for `name`: 1 to 512 characters without control
/// characters once surrounding spaces are removed, and `org/repo` or
/// `org/repo:QUANT`; the problem's message when it fails.
pub(crate) fn name_problem(name: &str) -> Option<&'static str> {
    let name = name.trim();
    let length = name.chars().count();
    if !(1..=512).contains(&length) || name.chars().any(char::is_control) {
        return Some(LENGTH);
    }
    let with_quant = if name.contains(':') {
        name.to_owned()
    } else {
        format!("{name}:{DEFAULT_QUANT}")
    };
    crate::download::pick::parse_source(&with_quant)
        .is_err()
        .then_some(SHAPE)
}

/// The helper's `--n-gpu-layers` for `auto` (S-15.37): -1 (every layer on
/// the card) when some card the model server reports has at least 1 GiB
/// free or is an Apple chip, else 0.
pub(crate) fn auto_layers(cards: &[Card]) -> i64 {
    let room = cards
        .iter()
        .any(|card| card.vendor == "apple" || card.free_bytes >= FREE_FOR_CARD);
    if room { -1 } else { 0 }
}

#[cfg(test)]
#[path = "idle-races-tests.rs"]
mod races;

#[cfg(test)]
#[path = "idle-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "idle-loads_helper-tests.rs"]
mod loads_helper_tests;

#[cfg(test)]
#[path = "idle-plan-tests.rs"]
mod plan_tests;

#[cfg(test)]
#[path = "idle-room-tests.rs"]
mod room_tests;

#[cfg(test)]
#[path = "idle-router-tests.rs"]
mod router_tests;

#[cfg(test)]
#[path = "idle-helper-tests.rs"]
mod helper_tests_2;
