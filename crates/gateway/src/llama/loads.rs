//! Loading and unloading local models while the Gateway runs: the load
//! route (S-10.5), the unload route (S-10.8) and load progress (S-10.22).
//! Its routes are in [`routes`]; llama-server's router routes, which load
//! and unload the same way, in `router` (S-4.13).
//!
//! A load route call finds the model ([`crate::library`], S-9.11), waits
//! for a load of the same model already running (S-10.4), and answers at
//! once when the model is ready, unless `reload` asks for a fresh start or
//! the call's settings would start its model server otherwise (S-10.7,
//! S-11.3): then it is stopped as an unload without `force` does (refused
//! with 409 `model_busy` while it answers requests) and loaded again; a
//! load that then fails leaves it stopped (S-10.6). Otherwise, one
//! decision at a time across all models, it makes room (S-10.11, S-10.12,
//! `room`): `plan` works out which other models give way, the least
//! recently used one that is ready and answering nothing first, for
//! `[local] max_loaded_models` (0 is no limit) and `co_residency`, with the
//! call's `keep_loaded`; with none left to unload
//! the call is refused. The start-up profile's loads are not limited
//! (S-10.32): they make no room.
//! Then the model's files are downloaded if needed (S-18) and its model
//! server started, on a thread of its own ([`super::load`]); a call whose
//! caller goes away leaves its load running, and the page follows it with
//! the load progress (OVERNIGHT-DECISIONS.md).
//!
//! An unload stops a ready model's server, or cancels its load (S-10.9),
//! refused while it answers requests unless `force` is given (S-10.10).
//! An unload through the routes deletes the kept saved conversations
//! (S-10.20, [`saves`]); idle unload is in [`idle`]. While llama.cpp is updated or switched,
//! new loads are refused (`gate`, S-13.27). A `chat_template` that
//! cannot be used refuses a load first of all (S-11.21).

#[cfg(test)]
mod fake_slots;
pub(crate) mod idle;
mod routes;
pub(crate) mod saves;

use self::idle::starter;
pub(crate) use self::saves::Saves;
use crate::hf::Whose;
use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::library::Library;
use crate::library::target::Named;
use crate::library::target::Target;
use crate::llama::load::Loader;
use crate::llama::load::Outcome;
use crate::llama::models::LoadProgress;
use crate::llama::models::State;
use crate::llama::models::Unload;
use crate::llama::options::template_used;
use crate::llama::server::Server;
use crate::llama::template_check::allowed;
use axum::http::StatusCode;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::Mutex;
use tokio::sync::watch;
/// Where downloads go and come from, and the Gateway's own Hugging Face
/// token (S-18.13).
pub(crate) struct Hub {
    /// The models folder.
    pub(crate) models_dir: PathBuf,
    /// `[hf] base_url`.
    pub(crate) base_url: String,
    /// The Gateway's own token, for the sign-in cookie only (S-3.8),
    /// swapped at apply (S-2.25).
    pub(crate) own_token: crate::hf::OwnToken,
    /// The Gateway's own folder of links to Ollama's files (S-19.12).
    pub(crate) ollama_links: PathBuf,
}

impl fmt::Debug for Hub {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Hub")
            .field("models_dir", &self.models_dir)
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// The loads and unloads; one per Gateway.
#[derive(Debug)]
pub(crate) struct Loads {
    loader: Arc<Loader>,
    library: Arc<Library>,
    hub: Hub,
    /// The model server program, or why there is none, once start-up has
    /// looked (S-1.4).
    program: watch::Sender<Option<Result<PathBuf, String>>>,
    /// The llama.cpp job: loads wait for no automatic install (S-13.41).
    job: crate::llama::manage::Job,
    /// One room decision at a time (S-10.11).
    room: Arc<Mutex<()>>,
    /// The `[local]` loading keys in effect (S-2.23).
    loading: std::sync::Mutex<crate::settings::Loading>,
    /// `[local] embedding_model` as written, fixed for the run (S-15.36).
    embedding_model: std::sync::Mutex<Option<String>>,
}

/// A load route's answer (S-10.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Loaded {
    /// The model's name.
    pub(crate) name: String,
    /// The models unloaded to make room, by their public names.
    pub(crate) evicted: Vec<String>,
    /// The context its model server runs with (S-10.25).
    pub(crate) context: Option<u32>,
    /// Its load report's warning (S-12.37), or `None`.
    pub(crate) memory_warning: Option<String>,
    /// Why it runs on the processor (S-13.40), or `None`.
    pub(crate) cpu_fallback: Option<&'static str>,
}

/// An error with `status`, `kind`, `code` and `message`.
fn error(status: StatusCode, kind: ErrorType, code: &'static str, message: String) -> ApiError {
    ApiError::new(status, kind, code, message)
}

/// 409 `model_busy` for `name` answering `count` requests (S-10.8).
fn busy(name: &str, count: usize) -> ApiError {
    error(
        StatusCode::CONFLICT,
        ErrorType::InvalidRequest,
        "model_busy",
        format!("`{name}` is answering {count} request(s); wait, or unload with force"),
    )
}

/// 502 `model_load_failed` with `reason` (S-10.28).
fn load_failed(reason: String) -> ApiError {
    error(
        StatusCode::BAD_GATEWAY,
        ErrorType::Server,
        "model_load_failed",
        reason,
    )
}

/// 503 `load_cancelled` for `name` (S-10.9).
fn load_cancelled(name: &str) -> ApiError {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "load_cancelled",
        format!("model \"{name}\": loading was cancelled"),
    )
}

/// 503 `gateway_stopping`: no load begins once the stop sequence has
/// (S-1.24, S-8.7).
fn stopping() -> ApiError {
    error(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "gateway_stopping",
        "the Gateway is shutting down".to_owned(),
    )
}

/// Stops `server` off the async threads (S-1.20).
async fn stop(server: Arc<Server>) {
    let stopped = tokio::task::spawn_blocking(move || server.stop()).await;
    if let Err(error) = stopped {
        tracing::warn!("stopping a model server failed: {error}");
    }
}

impl Loads {
    /// The loads, starting models with `loader`, finding them in `library`
    /// and downloading through `hub`, refused during `job`'s automatic
    /// install (S-13.41).
    pub(crate) fn new(
        loader: Arc<Loader>,
        library: Arc<Library>,
        hub: Hub,
        job: crate::llama::manage::Job,
    ) -> Self {
        Self {
            loader,
            library,
            hub,
            program: watch::Sender::new(None),
            job,
            room: Arc::new(Mutex::new(())),
            loading: std::sync::Mutex::default(),
            embedding_model: std::sync::Mutex::default(),
        }
    }

    /// Loads of `models`, found in `library`, that start nothing, for unit
    /// tests.
    #[cfg(test)]
    pub(crate) fn for_tests(models: crate::llama::models::Models, library: Arc<Library>) -> Self {
        let loader = Loader {
            logs_dir: PathBuf::new(),
            secrets: gateway_platform::Secrets::default(),
            ports: crate::llama::server::Ports::default(),
            limits: std::sync::Mutex::new(crate::llama::server::Limits {
                stall: std::time::Duration::from_secs(1),
                max: std::time::Duration::from_secs(1),
            }),
            models,
            progress: crate::progress::Progress::new(),
            help: crate::llama::help::Cache::default(),
            slots_dir: PathBuf::new(),
            jobs: crate::downloads::Jobs::default(),
            record: crate::llama::children::Record::default(),
            fallback: crate::llama::fallback::Fallback::default(),
            home: PathBuf::new(),
            templates_dir: PathBuf::new(),
            hold: std::sync::Mutex::default(),
            saves: self::saves::Saves::default(),
        };
        let hub = Hub {
            models_dir: PathBuf::new(),
            base_url: String::new(),
            own_token: crate::hf::OwnToken::default(),
            ollama_links: PathBuf::new(),
        };
        Self::new(
            Arc::new(loader),
            library,
            hub,
            crate::llama::manage::Job::default(),
        )
    }

    /// A waiter's fresh load never begins in a stopping Gateway.
    fn not_stopping(&self) -> Result<(), ApiError> {
        if self.loader.models.is_stopping() {
            return Err(stopping());
        }
        Ok(())
    }

    /// Start-up has looked for the model server program: `program`, or why
    /// there is none.
    pub(crate) fn program_found(&self, program: Result<PathBuf, String>) {
        self.program.send_replace(Some(program));
    }

    /// The model `given` names on the load routes, or with no name the
    /// only one known.
    async fn find(&self, given: Option<&str>) -> Result<Target, ApiError> {
        match Arc::clone(&self.library).target(given).await {
            Ok(Named::Model(target)) => Ok(*target),
            Ok(Named::NotFound) => Err(error(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "model_not_found",
                format!("The model `{}` does not exist.", given.unwrap_or_default()),
            )),
            Ok(Named::QuantMissing(missing)) => Err(error(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                "model_not_found",
                missing.message(),
            )),
            Ok(Named::NotOne) => Err(ApiError::malformed(
                "`model` is required when more than one model is configured",
            )),
            Err(reason) => {
                let message = format!("finding the model failed: {reason}");
                tracing::error!("{message}");
                Err(error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    ErrorType::Server,
                    "blocking_task_failed",
                    message,
                ))
            }
        }
    }

    /// `name` as a caller is shown it (S-3.9).
    pub(crate) fn shown(&self, name: &str, paths: bool) -> String {
        self.library.shown(name, paths)
    }

    /// Loads the model `given` names (S-10.5) with the settings in effect
    /// (S-10.6); `reload` starts a ready one again (S-10.7); a download
    /// uses `whose` Hugging Face token (S-3.8, S-10.30, S-18.13). Calls
    /// `began` once this very call has begun the load (not when it waits
    /// on another caller's, S-1.19).
    pub(crate) async fn load_noting(
        self: &Arc<Self>,
        given: &str,
        (reload, whose): (bool, Whose),
        began: &(dyn Fn() + Sync),
    ) -> Result<Loaded, ApiError> {
        self.load_as(given, (reload, whose), (None, true), began)
            .await
    }

    /// [`Self::load_noting`] for the load route call numbered `call`, if
    /// any, with `keep_loaded` (S-10.12; a request that loads counts as
    /// keeping the others, S-10.2): the calls that began after it do not count (S-10.6), and a
    /// ready model the call's settings would start otherwise is started
    /// again (S-10.7).
    async fn load_as(
        self: &Arc<Self>,
        given: &str,
        (reload, whose): (bool, Whose),
        (call, keep_loaded): (Option<u64>, bool),
        began: &(dyn Fn() + Sync),
    ) -> Result<Loaded, ApiError> {
        let models = &self.loader.models;
        let Target { name, model, .. } = self.find(Some(given)).await?;
        // With what load route calls left behind (S-10.6).
        let model = models.in_effect_for(&name, model, call);
        // Before anything is stopped, unloaded or started, and before the
        // model's state changes (S-11.21).
        allowed(&model).await?;
        self.refused()?; // S-13.27
        crate::llama::load::notice_if_exited(models, &name); // S-1.17
        let program = match self.program().await {
            Ok(program) => program,
            Err(NoProgram::Installing) => return Err(self::installing()),
            Err(NoProgram::Missing(reason)) => {
                let reason = format!("model \"{name}\": {reason}");
                self.loader.fail(&name, &reason);
                return Err(load_failed(reason));
            }
        };
        let mut changes = models.changes();
        let mut evicted = Vec::new();
        loop {
            let room = self.room.lock().await;
            // Checked under the lock an update or switch waits for before
            // it unloads every model (S-13.27).
            self.refused()?;
            // A call an unload ended stops here (the conductor's ruling).
            if call.is_some_and(|number| models.call_cancelled(&name, number)) {
                return Err(load_cancelled(&name));
            }
            let state = models.state(&name).map(|(state, _)| state);
            match state {
                // A load of this model is running: wait for it (S-10.4).
                Some(State::Loading | State::Downloading) => {
                    drop(room);
                    self.wait_for_load(&name, &mut changes).await;
                    continue;
                }
                // Left running unless the call would start it otherwise
                // (S-10.7, S-11.3).
                Some(State::Ready)
                    if !reload && (call.is_none() || !models.runs_otherwise(&name, &model)) =>
                {
                    return Ok(Loaded {
                        context: models.context(&name),
                        memory_warning: models.memory_warning(&name),
                        cpu_fallback: models
                            .cpu_fallback(&name)
                            .map(crate::llama::fallback::Reason::name),
                        name,
                        evicted,
                    });
                }
                // Started again, keeping a processor fallback (S-13.39).
                Some(State::Ready) => match models.unload_keeping_fallback(&name) {
                    Unload::Busy(count) => return Err(busy(&name, count)),
                    Unload::Stop(server) => stop(server).await,
                    Unload::Nothing | Unload::Cancel(_) => {}
                },
                _ => {}
            }
            // Its files are looked for under the lock, so a load that
            // waited behind a removal (S-19.24) fetches them again.
            // A load failing here forgets a kept fallback (S-13.39).
            let mut target =
                (self.find(Some(given)).await).inspect_err(|_| models.forget_fallback(&name))?;
            target.model = models.in_effect_for(&name, target.model, call);
            // An apply changed the template meanwhile: checked again.
            if template_used(&target.model) != template_used(&model) {
                allowed(&target.model).await?;
            }
            // A waiter's fresh load never begins in a stopping Gateway.
            self.not_stopping()?;
            // Checked and begun at once: the start-up profile may begin it
            // meanwhile (S-10.4). From here it reads `loading` (S-10.1).
            let Some(mine) = models.begin_for(&name, State::Loading, call, starter(call)) else {
                return Err(load_cancelled(&name)); // ended by an unload
            };
            if !mine {
                drop(room);
                self.wait_for_load(&name, &mut changes).await;
                continue;
            }
            began();
            // In S-10.5's order: room is made, then the files are looked
            // for (S-1.7).
            let made = self.make_room(&name, keep_loaded, &mut evicted).await;
            if models.is_cancelled(&name) {
                models.cancelled(&name, false);
                return Err(load_cancelled(&name));
            }
            if let Err(refused) = made {
                // Back to `unloaded` (S-10.11).
                models.cancelled(&name, false);
                return Err(refused);
            }
            self.check_files(&target)?;
            // A link's copy is checked against its pin, and fetched again
            // when it no longer matches (S-18.37).
            if target.needs_download() {
                models.downloading(&name);
            }
            drop(room);
            return match self.run(target, program, whose).await {
                Outcome::Ready => Ok(Loaded {
                    context: models.context(&name),
                    memory_warning: models.memory_warning(&name),
                    cpu_fallback: models
                        .cpu_fallback(&name)
                        .map(crate::llama::fallback::Reason::name),
                    name,
                    evicted,
                }),
                Outcome::Failed(reason) => Err(load_failed(reason)),
                Outcome::Cancelled => Err(load_cancelled(&name)),
                Outcome::TokenRejected => Err(self::token_rejected()),
                Outcome::Stopping => Err(load_failed(format!(
                    "model \"{name}\": the Gateway is stopping"
                ))),
            };
        }
    }

    /// Unloads the model `given` names (S-10.8), cancelling its load
    /// (S-10.9); its name and whether a running model server was stopped,
    /// a half-started one included.
    pub(crate) async fn unload(
        &self,
        given: &str,
        force: bool,
    ) -> Result<(String, bool), ApiError> {
        let name = self.find(Some(given)).await?.name;
        let stopped = self.unload_known(&name, force).await?;
        // Whether or not it was running, and whichever model the kept save
        // belongs to (S-10.20).
        self.loader.saves.delete();
        Ok((name, stopped))
    }

    /// The load progress of the model `given` names, or with no name the
    /// only one known (S-10.22): its name and progress; a model never
    /// loaded has none. A name the states know is answered without reading
    /// the disk.
    pub(crate) async fn progress(
        &self,
        given: Option<&str>,
    ) -> Result<(String, Option<LoadProgress>), ApiError> {
        let models = &self.loader.models;
        let name = match given {
            Some(given) => self.known(given).await?,
            None => self.find(None).await?.name,
        };
        let progress = models.progress(&name);
        Ok((name, progress))
    }

    /// Waits while `name` is `loading` or `downloading`, woken by
    /// `changes`.
    async fn wait_for_load(&self, name: &str, changes: &mut watch::Receiver<u64>) {
        loop {
            changes.borrow_and_update();
            let state = self.loader.models.state(name).map(|(state, _)| state);
            if !matches!(state, Some(State::Loading | State::Downloading)) {
                return;
            }
            if changes.changed().await.is_err() {
                return;
            }
        }
    }
}

use crate::llama::models::Given;
use crate::settings::GpuLayers;
use crate::settings::TEMPLATE_LIMIT;
use crate::settings::Written;
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::Map;
use serde_json::Value;
/// A load body (S-10.5), for the OpenAPI document only: [`parse`] and
/// [`settings`] read the body themselves, so their refusals keep the
/// spec's words.
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The model to load (S-10.5), and its load settings for this load.")]
pub(crate) struct LoadRequest {
    /// The model's name, as list_library gives it.
    pub(crate) model: String,
    /// Load it afresh even when it is loaded.
    #[serde(default)]
    pub(crate) reload: bool,
    /// Read and ignored by this version.
    #[serde(default)]
    pub(crate) keep_loaded: bool,
    /// Read and ignored by this version.
    #[serde(default)]
    pub(crate) allow_partial_fit: bool,
    /// Layers on the graphics card for this load, whatever the model's
    /// settings say: "auto", null or left out to let the Gateway fit them,
    /// -1 to leave them to llama.cpp, or a whole number from 0 to
    /// 2147483647 (text holding one is read too).
    #[serde(default)]
    pub(crate) gpu_layers: Option<Layers>,
    /// Memory format of the conversation memory's keys: f16, bf16, q8_0,
    /// q4_0, q4_1, q5_0, q5_1, iq4_nl or f32 (other text is not passed).
    #[serde(default)]
    pub(crate) cache_type_k: Option<String>,
    /// Memory format of the conversation memory's values, as cache_type_k.
    #[serde(default)]
    pub(crate) cache_type_v: Option<String>,
    /// Batch size, 1 to 65536.
    #[serde(default)]
    pub(crate) n_batch: Option<u32>,
    /// Micro-batch size, 1 to 65536.
    #[serde(default)]
    pub(crate) n_ubatch: Option<u32>,
    /// Conversation checkpoints, 0 (off) to 256.
    #[serde(default)]
    pub(crate) ctx_checkpoints: Option<u32>,
    /// Prompt cache size in MiB: -1 (no limit), 0 (off) or up to 1048576.
    #[serde(default)]
    pub(crate) cache_ram: Option<i64>,
    /// How the model file is held in memory: auto, none, mmap, mlock,
    /// mmap-mlock or direct-io.
    #[serde(default)]
    pub(crate) memory_mapping: Option<String>,
    /// A chat template as text, at most 524,288 bytes, used in place of
    /// the model's own; blank means not set.
    #[serde(default)]
    pub(crate) chat_template: Option<String>,
}

/// `gpu_layers` on the load route, for the OpenAPI document only.
#[derive(Deserialize, JsonSchema)]
#[serde(untagged)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
pub(crate) enum Layers {
    /// A whole number from -1 to 2147483647.
    Number(i64),
    /// "auto", or text holding a whole number.
    Text(String),
}

/// An unload body (S-10.8), for the OpenAPI document only, as
/// [`LoadRequest`].
#[derive(Deserialize, JsonSchema)]
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "read only by the tests; the route reads the body itself"
    )
)]
#[schemars(description = "The model to unload (S-10.8).")]
pub(crate) struct UnloadRequest {
    /// The model's name.
    pub(crate) model: String,
    /// Unload it even while chats are using it.
    #[serde(default)]
    pub(crate) force: bool,
}

/// A load or unload body (S-10.5, S-10.8): its `model`, and each of
/// `flags` (`true` or `false`, `false` when left out). Other fields are
/// ignored.
pub(crate) fn parse(bytes: &[u8], flags: &[&str]) -> Result<(String, Vec<bool>), ApiError> {
    read(bytes, flags).map(|(model, flags, _)| (model, flags))
}

/// A body's model, flags and object.
type Body = (String, Vec<bool>, Map<String, Value>);

/// [`parse`], with the body's object.
pub(crate) fn read(bytes: &[u8], flags: &[&str]) -> Result<Body, ApiError> {
    let expected =
        |detail: &str| ApiError::malformed(format!("expected {{\"model\": \"<name>\"}}: {detail}"));
    let value: Value =
        serde_json::from_slice(bytes).map_err(|error| expected(&error.to_string()))?;
    let Value::Object(object) = value else {
        return Err(expected("the body is not a JSON object"));
    };
    let model = match object.get("model") {
        Some(Value::String(model)) => model.clone(),
        Some(_) => return Err(expected("`model` is not a string")),
        None => return Err(expected("`model` is missing")),
    };
    let mut values = Vec::with_capacity(flags.len());
    for flag in flags {
        match object.get(*flag) {
            None => values.push(false),
            Some(Value::Bool(value)) => values.push(*value),
            Some(_) => {
                return Err(ApiError::malformed(format!(
                    "`{flag}` must be true or false"
                )));
            }
        }
    }
    Ok((model, values, object))
}

/// The load settings a load route call gives, as read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Call {
    /// The layers it decides (S-11.7).
    pub(crate) layers: GpuLayers,
    /// The other settings it sets; `None` when it sets none.
    pub(crate) given: Option<Given>,
    /// S-11.2's problems, in S-11.1's order.
    pub(crate) problems: Vec<String>,
}

impl Call {
    /// The layers and settings, once the template given has been checked
    /// by S-11.20 on a blocking task (S-11.21); else 400
    /// `invalid_load_settings` with every problem, joined by `; `.
    async fn checked(self) -> Result<(GpuLayers, Option<Given>), ApiError> {
        let mut problems = self.problems;
        let template = self
            .given
            .as_ref()
            .and_then(|given| match &given.chat_template {
                Some(Written::Text(text)) => Some(text.clone()),
                _ => None,
            });
        if let Some(template) = template {
            let checked =
                tokio::task::spawn_blocking(move || crate::llama::template_check::check(&template))
                    .await
                    .unwrap_or_else(|error| {
                        Err(format!("the template could not be checked ({error})"))
                    });
            if let Err(problem) = checked {
                problems.push(format!("Chat template can't be used: {problem}"));
            }
        }
        if problems.is_empty() {
            Ok((self.layers, self.given))
        } else {
            Err(ApiError::new(
                StatusCode::BAD_REQUEST,
                ErrorType::InvalidRequest,
                "invalid_load_settings",
                problems.join("; "),
            ))
        }
    }
}

/// The text `gpu_layers` must be on the load route (S-11.7).
const LAYERS: &str = "`gpu_layers` must be \"auto\" or a whole number from -1 to 2147483647";

/// `memory_mapping`'s values (S-11.2).
const MAPPINGS: [&str; 6] = ["auto", "none", "mmap", "mlock", "mmap-mlock", "direct-io"];

/// The load settings `object`, a load body, gives. A setting that is
/// `null` is not given, nor is a blank `chat_template` (S-11.18).
pub(crate) fn settings(object: &Map<String, Value>) -> Call {
    let mut problems = Vec::new();
    let field = |key: &str| object.get(key).filter(|value| !value.is_null());
    let layers = layers(field("gpu_layers")).unwrap_or_else(|problem| {
        problems.push(problem);
        GpuLayers::Auto
    });
    let mut text = |key: &str| match field(key) {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        Some(_) => {
            problems.push(format!("`{key}` must be a string"));
            None
        }
    };
    let cache_type_k = text("cache_type_k");
    let cache_type_v = text("cache_type_v");
    let mut whole = |key: &str, low: i64, high: i64| match field(key) {
        None => None,
        Some(Value::Bool(_)) => {
            problems.push(format!("`{key}`: Expected a number, got a boolean."));
            None
        }
        Some(value) => {
            let number = value
                .as_i64()
                .filter(|number| (low..=high).contains(number));
            if number.is_none() {
                problems.push(format!(
                    "`{key}` must be a whole number from {low} to {high}"
                ));
            }
            number
        }
    };
    let count = |number: Option<i64>| number.and_then(|number| u32::try_from(number).ok());
    let batch = count(whole("n_batch", 1, 65_536));
    let micro_batch = count(whole("n_ubatch", 1, 65_536));
    let ctx_checkpoints = count(whole("ctx_checkpoints", 0, 256));
    let cache_ram = whole("cache_ram", -1, 1_048_576);
    let memory_mapping = match field("memory_mapping") {
        Some(Value::String(text))
            if MAPPINGS.contains(&text.trim().to_ascii_lowercase().as_str()) =>
        {
            Some(text.clone())
        }
        None => None,
        Some(_) => {
            problems.push(
                "`memory_mapping` must be one of auto, none, mmap, mlock, mmap-mlock, direct-io"
                    .to_owned(),
            );
            None
        }
    };
    let chat_template = match field("chat_template") {
        None => None,
        Some(Value::String(text)) if text.len() > TEMPLATE_LIMIT => {
            problems.push("Chat template exceeds the 524288-byte limit.".to_owned());
            None
        }
        Some(Value::String(text)) => (!text.trim().is_empty()).then(|| text.clone()),
        Some(_) => {
            problems.push("`chat_template` must be a string".to_owned());
            None
        }
    };
    let given = Given {
        cache_type_k: cache_type_k.map(Written::Text),
        cache_type_v: cache_type_v.map(Written::Text),
        n_batch: batch,
        n_ubatch: micro_batch,
        ctx_checkpoints,
        cache_ram,
        memory_mapping: memory_mapping.map(Written::Text),
        chat_template: chat_template.map(Written::Text),
    };
    Call {
        layers,
        given: (given != Given::default()).then_some(given),
        problems,
    }
}

/// `gpu_layers` as the load route reads it (S-11.7, S-10.29): left out,
/// `null` or `"auto"` is fitting; else a whole number read loosely
/// ([`loose`]) from -1 to 2147483647.
fn layers(value: Option<&Value>) -> Result<GpuLayers, String> {
    let number = match value {
        None => return Ok(GpuLayers::Auto),
        Some(Value::String(text)) if text == "auto" => return Ok(GpuLayers::Auto),
        Some(Value::Bool(_)) => {
            return Err("`gpu_layers`: Expected a number, got a boolean.".to_owned());
        }
        Some(Value::Number(number)) => number.as_i64().or_else(|| {
            number
                .as_f64()
                .filter(|number| number.fract() == 0.0 && number.abs() < 9.2e18)
                .map(|number| {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "a whole number well inside 64 bits"
                    )]
                    let whole = number as i64;
                    whole
                })
        }),
        Some(Value::String(text)) => loose(text),
        Some(_) => None,
    };
    match number {
        Some(-1) => Ok(GpuLayers::LlamaCpp),
        Some(number) => u32::try_from(number)
            .ok()
            .filter(|layers| *layers <= 2_147_483_647)
            .map(GpuLayers::Layers)
            .ok_or_else(|| LAYERS.to_owned()),
        None => Err(LAYERS.to_owned()),
    }
}

/// Text holding a whole number, as S-11.7 reads it: spaces around it, a
/// leading `+` or `-`, `_` only between digits, and a `.` followed
/// only by zeros; `None` for anything else or beyond 64 bits.
fn loose(text: &str) -> Option<i64> {
    let text = text.trim();
    let (negative, text) = match text.as_bytes().first() {
        Some(b'-') => (true, text.get(1..)?),
        Some(b'+') => (false, text.get(1..)?),
        _ => (false, text),
    };
    let (digits, fraction) = text.split_once('.').unwrap_or((text, ""));
    if !fraction.bytes().all(|byte| byte == b'0') {
        return None;
    }
    let bytes = digits.as_bytes();
    let between = |at: usize| {
        at > 0
            && bytes.get(at - 1).is_some_and(u8::is_ascii_digit)
            && bytes.get(at + 1).is_some_and(u8::is_ascii_digit)
    };
    let well_formed = !bytes.is_empty()
        && bytes
            .iter()
            .enumerate()
            .all(|(at, byte)| byte.is_ascii_digit() || (*byte == b'_' && between(at)));
    if !well_formed {
        return None;
    }
    let plain: String = digits.chars().filter(|c| *c != '_').collect();
    let signed = if negative { format!("-{plain}") } else { plain };
    signed.parse().ok()
}

impl Loads {
    /// The load route's load (S-10.5) of the model `given` names, with
    /// `call`'s settings: in S-10.5's order, the model is found, then the
    /// settings are checked (400 `invalid_load_settings`, S-11.2, with a
    /// template that cannot be used among the problems, S-11.21), before
    /// anything is stopped, loaded or remembered. Then they are kept for
    /// the model's later loads (S-10.6) and it is loaded with them, on a
    /// task of its own, so a call whose caller goes away still ends and is
    /// dropped if it fails. Calls for one model load in the order they
    /// began. `keep_loaded` is S-10.12's ask.
    pub(crate) async fn load_calling(
        self: &Arc<Self>,
        given: &str,
        (reload, whose): (bool, Whose),
        (call, keep_loaded): (Call, bool),
    ) -> Result<Loaded, ApiError> {
        let name = self.find(Some(given)).await?.name;
        let (layers, kept) = call.checked().await?;
        let models = &self.loader.models;
        let ticket = models.called(&name, layers, kept);
        let loads = Arc::clone(self);
        let owned = given.to_owned();
        let loading = tokio::spawn(async move {
            let models = &loads.loader.models;
            // An earlier call for this model ends first, so this one loads
            // with what it leaves behind (S-10.4, S-10.6).
            // An unload ends it while it waits.
            let mut changes = models.changes();
            loop {
                changes.borrow_and_update();
                if models.call_cancelled(&name, ticket.number()) {
                    ticket.end(false);
                    return Err(self::load_cancelled(&name));
                }
                if !models.earlier_call(&name, ticket.number()) || changes.changed().await.is_err()
                {
                    break;
                }
            }
            let loaded = loads
                .load_as(
                    &owned,
                    (reload, whose),
                    (Some(ticket.number()), keep_loaded),
                    &|| {},
                )
                .await;
            ticket.end(loaded.is_ok());
            loaded
        });
        loading.await.unwrap_or_else(|error| {
            Err(self::load_failed(format!(
                "model \"{given}\": its load ended ({error})"
            )))
        })
    }
}

use crate::download;
use crate::download::Place;
use crate::download::TOKEN_REJECTED;
use crate::download::What;
use crate::download::link::Pinned;
use crate::download::link::check_path;
use crate::library::target::Source;
use crate::llama::server::CANCELLED;
use gateway_platform::Task;
use std::path::Path;
use tokio::sync::oneshot;
/// 400 `hf_token_rejected` (S-17.7): Hugging Face refused the token, and
/// the read without it failed too.
pub(crate) fn token_rejected() -> ApiError {
    ApiError::new(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        "hf_token_rejected",
        TOKEN_REJECTED.to_owned(),
    )
}

/// The files a load starts with: the model file, its projector and the
/// progress entry of the download that fetched them, if one did.
type Files = (PathBuf, Option<PathBuf>, Option<Task>);

impl Loads {
    /// The model file and projector `target`'s load starts with, on the
    /// load's thread; a download uses `whose` Hugging Face token (S-10.30,
    /// S-18.13). Else how the load ended.
    pub(crate) fn files(&self, target: &Target, whose: &Whose) -> Result<Files, Outcome> {
        let name = &target.name;
        let failed = |reason: String| {
            let reason = format!("model \"{name}\": {reason}");
            self.loader.fail(name, &reason);
            Err(Outcome::Failed(reason))
        };
        // The token now: one an apply saved is used from this load on.
        let token = whose.token(&self.hub.own_token);
        let place = Place {
            models_dir: &self.hub.models_dir,
            hf_base_url: &self.hub.base_url,
            token: token.as_deref(),
            advice: whose.advice(),
        };
        let fetched = |what: What<'_>| match download::for_load(&place, &self.loader, name, what) {
            Ok((file, task)) => Ok((file, target.projector.clone(), Some(task))),
            Err(reason) if reason == CANCELLED => Err(Outcome::Cancelled),
            Err(reason) if reason == TOKEN_REJECTED => Err(Outcome::TokenRejected),
            Err(reason) => Err(Outcome::Failed(format!("model \"{name}\": {reason}"))),
        };
        let model = &target.model;
        match (&target.file, &target.source) {
            (_, Source::Ollama(tag)) => {
                match crate::llama::links::prepare(&self.hub.ollama_links, tag) {
                    Ok(made) => Ok((made.model, made.projector, None)),
                    Err(reason) => failed(reason.to_string()),
                }
            }
            // A copy on the computer is checked against its pin there.
            (_, Source::Link) => match model.sha256.as_deref() {
                Some(pin) => fetched(What::Link(Pinned {
                    link: &model.source,
                    pin,
                })),
                None => failed("an https source needs a sha256 pin".to_owned()),
            },
            (Some(file), Source::File) if model.sha256.is_some() => {
                let pin = model.sha256.as_deref().unwrap_or_default();
                // An unload stops the check at once (S-18.2).
                let stop = || self.loader.models.is_cancelled(name);
                match check_path(file, &model.source, pin, &stop) {
                    Ok(()) => Ok((file.clone(), target.projector.clone(), None)),
                    Err(reason) if reason == CANCELLED => {
                        self.loader.models.cancelled(name, false);
                        Err(Outcome::Cancelled)
                    }
                    Err(reason) => failed(reason),
                }
            }
            (Some(file), _) => Ok((file.clone(), target.projector.clone(), None)),
            (None, Source::Hub(source)) => fetched(What::Hub(source)),
            // Refused before the load began (`check_files`).
            (None, _) => Err(Outcome::Failed(format!("model \"{name}\": no file"))),
        }
    }
}

impl Loads {
    /// The refusal of a load whose files cannot be had: a file on this
    /// computer that is missing (S-1.7, `failed`).
    pub(crate) fn check_files(&self, target: &Target) -> Result<(), ApiError> {
        let name = &target.name;
        match (&target.source, &target.file) {
            (Source::File, None) => {
                let reason = format!("model \"{name}\": file not found: {}", target.model.source);
                self.loader.fail(name, &reason);
                Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    ErrorType::InvalidRequest,
                    "model_file_missing",
                    reason,
                ))
            }
            _ => Ok(()),
        }
    }

    /// Runs the load of `target` with `program` on a thread of its own,
    /// downloading its files first when they are missing; how it ended.
    pub(crate) async fn run(
        self: &Arc<Self>,
        target: Target,
        program: PathBuf,
        whose: Whose,
    ) -> Outcome {
        let (done, ended) = oneshot::channel();
        let loads = Arc::clone(self);
        let name = target.name.clone();
        let started = std::thread::Builder::new()
            .name("load".to_owned())
            .spawn(move || {
                let outcome = loads.blocking_load(&target, &program, &whose);
                let _ = done.send(outcome);
            });
        if let Err(error) = started {
            let reason = format!("model \"{name}\": cannot start its load ({error})");
            self.loader.fail(&name, &reason);
            return Outcome::Failed(reason);
        }
        ended
            .await
            .unwrap_or_else(|_| Outcome::Failed(format!("model \"{name}\": its load ended")))
    }

    /// [`Loads::run`]'s work, on its thread.
    fn blocking_load(&self, target: &Target, program: &Path, whose: &Whose) -> Outcome {
        // A version the download manager writes (S-18.21).
        if let Source::Hub(source) = &target.source
            && let Some(reason) = self.loader.jobs.refuses_load(&self.hub.models_dir, source)
        {
            let reason = format!("model \"{}\": {reason}", target.name);
            self.loader.fail(&target.name, &reason);
            return Outcome::Failed(reason);
        }
        let (file, projector, earlier) = match self.files(target, whose) {
            Ok(files) => files,
            Err(outcome) => return outcome,
        };
        self.loader.load(
            program,
            &target.model,
            &file,
            (
                projector.as_deref(),
                target.own_limit,
                target.quant.as_deref(),
            ),
            earlier,
        )
    }
}

/// S-13.27's words.
pub(crate) const UPDATING: &str = "llama.cpp is being updated; try again shortly";

/// The answer to a load while llama.cpp is updated or switched (S-13.27,
/// S-10.28).
pub(crate) fn updating() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "model_busy",
        UPDATING,
    )
    .retry_after()
}

impl Loads {
    /// S-13.27's refusal, while the llama.cpp job refuses loads.
    pub(crate) fn refused(&self) -> Result<(), ApiError> {
        if self.job.loads_refused() {
            Err(updating())
        } else {
            Ok(())
        }
    }

    /// The requests in progress on every local model (S-13.25).
    pub(crate) fn answering(&self) -> usize {
        self.loader.models.answering()
    }

    /// Unloads every local model that is ready or loading (S-13.25,
    /// S-13.33), cutting off replies when `force`, else refused with
    /// `model_busy` at a model answering requests; whether a model server
    /// was stopped. Called once the job refuses loads: a load past that
    /// check holds the room lock until it has begun (S-10.11), so after
    /// waiting for the lock every load has either begun, and is cancelled
    /// here, or will be refused.
    pub(crate) async fn unload_all(&self, force: bool) -> Result<bool, ApiError> {
        drop(self.room.lock().await);
        let mut stopped = false;
        for name in self.loader.models.occupying_names() {
            stopped |= self.unload_known(&name, force).await?;
        }
        Ok(stopped)
    }

    /// Unloads the known model `name` (S-10.8), cancelling its load
    /// (S-10.9); whether a running model server was stopped, a
    /// half-started one included.
    pub(crate) async fn unload_known(&self, name: &str, force: bool) -> Result<bool, ApiError> {
        let models = &self.loader.models;
        let mut changes = models.changes();
        let mut stopped = false;
        loop {
            match models.unload(name, force) {
                Unload::Busy(count) => return Err(busy(name, count)),
                Unload::Stop(server) => {
                    tracing::info!("unloading model \"{name}\"");
                    stop(server).await;
                    return Ok(true);
                }
                Unload::Cancel(server) => {
                    tracing::info!("cancelling the load of model \"{name}\"");
                    if let Some(server) = server {
                        stop(server).await;
                        stopped = true;
                    }
                    self.wait_for_load(name, &mut changes).await;
                    stopped |= models.take_cancel_stopped(name);
                }
                Unload::Nothing => return Ok(stopped),
            }
        }
    }

    /// The same loads sharing `job`, for unit tests.
    #[cfg(test)]
    pub(crate) fn with_job(mut self, job: crate::llama::manage::Job) -> Self {
        self.job = job;
        self
    }
}

use tokio::sync::OwnedMutexGuard;
/// How many times the model is unloaded when it is loaded again each time.
const TRIES: usize = 3;

impl Loads {
    /// Unloads the model named exactly `name`, not forced (S-19.24), and
    /// holds back every new load until the guard is dropped, the start-up
    /// profile's included; refused with 409 `model_busy` while it answers
    /// requests (S-10.28), while it waits for its start-up load (which
    /// would fetch its files again at once), or when it is loaded again
    /// each time it is unloaded.
    pub(crate) async fn unloaded_and_held(
        &self,
        name: &str,
    ) -> Result<OwnedMutexGuard<()>, ApiError> {
        for _ in 0..TRIES {
            self.unload(name, false).await?;
            // Loads begin only under this lock (S-10.11).
            let room = Arc::clone(&self.room).lock_owned().await;
            let found = self.loader.models.find(name);
            if found.as_ref().is_some_and(|found| found.waiting) {
                return Err(error(
                    StatusCode::CONFLICT,
                    ErrorType::InvalidRequest,
                    "model_busy",
                    format!(
                        "`{name}` is waiting for its start-up load; try again once it has loaded"
                    ),
                ));
            }
            let state = found.map(|found| found.state);
            if !matches!(
                state,
                Some(State::Ready | State::Loading | State::Downloading)
            ) {
                return Ok(room);
            }
        }
        Err(error(
            StatusCode::CONFLICT,
            ErrorType::InvalidRequest,
            "model_busy",
            format!("`{name}` was loaded again while it was being removed; try again"),
        ))
    }

    /// Holds back every new load, the start-up profile's included, until
    /// the guard is dropped, while the Gateway's own caches are cleared
    /// (S-19.38): no model server begins to use a file meanwhile. Loads
    /// already begun go on; Clear keeps what they use.
    pub(crate) async fn held(&self) -> OwnedMutexGuard<()> {
        Arc::clone(&self.room).lock_owned().await
    }

    /// The start-up profile's load of `name` begins in `first` (S-1.2),
    /// under the same lock as the load routes' (S-10.11), so it never
    /// begins while a model's files are removed; whether it began (a load
    /// route may have begun or ended one first, S-10.4). Waits for that
    /// lock, so it is called off the async threads. While llama.cpp is
    /// updated or switched it does not begin (S-13.27): the model is left
    /// `unloaded`, no longer waiting for its turn.
    pub(crate) fn begin_start_up(&self, name: &str, first: State) -> bool {
        let _room = self.room.blocking_lock();
        if self.refused().is_err() {
            tracing::info!(
                "model \"{name}\": not loaded at start-up, since llama.cpp is being updated"
            );
            self.loader.models.not_waiting(name);
            return false;
        }
        self.loader.models.try_begin(name, first)
    }
}

impl Loads {
    /// The name of the local model `given` names, as the Gateway knows
    /// it: a name the states know is answered without reading the disk
    /// (as [`Loads::progress`] does).
    pub(crate) async fn known(&self, given: &str) -> Result<String, ApiError> {
        if self.loader.models.state(given).is_some() {
            return Ok(given.to_owned());
        }
        Ok(self.find(Some(given)).await?.name)
    }
}

use crate::llama::help;
use crate::llama::help::Help;
/// S-13.41's words for a load during the automatic install.
pub(crate) const INSTALLING: &str = "llama.cpp is being installed; try again shortly";

/// The answer to a load during the automatic install (S-13.41, C-11.3).
pub(crate) fn installing() -> ApiError {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        ErrorType::Server,
        "model_provisioning",
        INSTALLING.to_owned(),
    )
    .retry_after()
}

/// Why a load has no program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum NoProgram {
    /// The automatic install is running.
    Installing,
    /// There is none: the reason (S-1.4).
    Missing(String),
}

impl Loads {
    /// The help of the model server program in use, read as loads read it
    /// (S-11.13: once per program file, 10-second limit), on a thread that
    /// may block; unread when start-up has found no program or has not yet
    /// looked (S-11.14). Never waits for start-up or an install.
    pub(crate) async fn help_now(&self) -> Arc<Help> {
        let Some(Ok(program)) = self.program.borrow().clone() else {
            return Arc::new(Help::unread());
        };
        let loader = Arc::clone(&self.loader);
        tokio::task::spawn_blocking(move || {
            loader
                .help
                .get(&program, |program| help::read(program, help::HELP_LIMIT))
        })
        .await
        .unwrap_or_else(|_| Arc::new(Help::unread()))
    }

    /// Whether the automatic llama.cpp install is running (S-13.41).
    pub(crate) fn installing(&self) -> bool {
        self.job.automatic_install_running()
    }

    /// The model server program once start-up has looked for it, or why a
    /// load gets none (S-1.4, S-13.41).
    pub(crate) async fn program(&self) -> Result<PathBuf, NoProgram> {
        let mut found = self.program.subscribe();
        let mut job = self.job.changes();
        loop {
            if let Some(program) = found.borrow_and_update().clone() {
                return program.map_err(NoProgram::Missing);
            }
            job.borrow_and_update();
            if self.installing() {
                return Err(NoProgram::Installing);
            }
            let changed = tokio::select! {
                changed = found.changed() => changed,
                changed = job.changed() => changed,
            };
            if changed.is_err() {
                return Err(NoProgram::Missing("the Gateway is stopping".to_owned()));
            }
        }
    }
}

use crate::llama::server::Limits;
use std::time::Duration;
impl Loads {
    /// Takes the load time limits `stall` and `max` from the next load on
    /// (S-1.11, S-2.9).
    pub(crate) fn set_load_limits(&self, stall: Duration, max: Duration) {
        *self
            .loader
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Limits { stall, max };
    }

    /// Takes `[local] pin_in_memory` and `reserve_ram` from the next load
    /// on (an apply, S-2.23, S-11.10).
    pub(crate) fn set_hold(&self, hold: crate::settings::Hold) {
        *self
            .loader
            .hold
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = hold;
    }

    /// Unloads `name`, removed by an apply, once it answers nothing
    /// (S-10.27), then forgets it; stops when an apply adds it back or the
    /// Gateway stops.
    pub(crate) async fn unload_removed(&self, name: &str) {
        let models = &self.loader.models;
        let mut changes = models.changes();
        loop {
            changes.borrow_and_update();
            let back = self
                .library
                .local_models()
                .iter()
                .any(|model| model.name == name);
            if back || models.is_stopping() {
                return;
            }
            match self.unload_known(name, false).await {
                Ok(stopped) => {
                    if stopped {
                        tracing::info!(
                            "model \"{name}\" was removed from the settings and is unloaded"
                        );
                    }
                    models.forget(name);
                    return;
                }
                // Answering: tried again when its requests change.
                Err(_) => {
                    if changes.changed().await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}

impl Loads {
    /// Loads `name` for a request (S-1.17, S-10.2), by the rules of any
    /// load (S-10.5), as asking to keep the other models (S-10.2): it
    /// joins a load of `name` already running (S-10.4) and starts a fresh
    /// one if that fails.
    pub(crate) async fn start_for_request(self: &Arc<Self>, name: &str) -> Result<(), ApiError> {
        let turn = Arc::new(Turn::default());
        let loads = Arc::clone(self);
        let (owned, noted) = (name.to_owned(), Arc::clone(&turn));
        let loading = tokio::spawn(async move {
            let models = loads.loader.models.clone();
            let began = || noted.began(&models, &owned);
            loads
                .load_noting(&owned, (false, Whose::Nobody), &began)
                .await
                .map(|_| ())
        });
        let mut request = RestartRequest {
            turn: &turn,
            models: &self.loader.models,
            name,
            here: true,
        };
        let ended = loading.await;
        request.here = false;
        ended.unwrap_or_else(|error| {
            Err(load_failed(format!(
                "model \"{name}\": its load ended ({error})"
            )))
        })
    }

    /// Whether loading `name` for a request would download files (S-18),
    /// so that a streamed request is not turned into an early stream
    /// (S-8.2): its model is downloading already, or its files are not on
    /// the computer. A model that cannot be found is not (its load answers).
    pub(crate) async fn would_download(&self, name: &str) -> bool {
        if self.loader.models.state(name).map(|(state, _)| state) == Some(State::Downloading) {
            return true;
        }
        self.find(Some(name))
            .await
            .is_ok_and(|target| target.needs_download())
    }
}

/// Whether the request's own call began the load, and whether the request
/// went away; once both, the load is abandoned, whichever came first.
#[derive(Debug, Default)]
struct Turn(std::sync::Mutex<(bool, bool)>);

impl Turn {
    /// The request's call began the load of `name`.
    fn began(&self, models: &crate::llama::models::Models, name: &str) {
        let mut turn = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        turn.0 = true;
        if turn.1 {
            models.abandon(name);
        }
    }

    /// The request went away before the load of `name` ended.
    fn gone(&self, models: &crate::llama::models::Models, name: &str) {
        let mut turn = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        turn.1 = true;
        if turn.0 {
            models.abandon(name);
        }
    }
}

/// The request waiting for the load; dropped while `here`, it has gone.
struct RestartRequest<'a> {
    turn: &'a Turn,
    models: &'a crate::llama::models::Models,
    name: &'a str,
    here: bool,
}

impl Drop for RestartRequest<'_> {
    fn drop(&mut self) {
        if self.here {
            self.turn.gone(self.models, self.name);
        }
    }
}

use crate::settings::Loading;
impl Loads {
    /// Takes the loading keys `loading` from now on (start-up, an apply).
    pub(crate) fn set_loading(&self, loading: Loading) {
        let before = std::mem::replace(
            &mut *self
                .loading
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
            loading,
        );
        // An apply that changes keeping, the idle time or `load_on_request`
        // deletes the kept save when afterwards keeping is off, the idle
        // time is 0 or requests load nothing (S-10.20).
        let changed = before.idle_unload_save_slots != loading.idle_unload_save_slots
            || before.idle_unload_seconds != loading.idle_unload_seconds
            || before.load_on_request != loading.load_on_request;
        let off = !loading.idle_unload_save_slots
            || loading.idle_unload_seconds == 0
            || !loading.load_on_request;
        if changed && off {
            self.loader.saves.delete();
        }
    }

    /// The loading keys in effect now.
    pub(crate) fn loading(&self) -> Loading {
        *self
            .loading
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

use self::idle::Refusal;
use self::idle::Rules;
use self::idle::would_unload;
use self::routes::ok;
use crate::http::Gate;
use crate::library::Checked;
use crate::library::hide::hide_paths;
use crate::library::hide::public_name;
use axum::response::Response;
use futures_util::future::BoxFuture;
use serde::Serialize;
/// A validate body (S-9.20), for the OpenAPI document only: the route reads
/// the body itself.
#[derive(Deserialize, JsonSchema)]
#[expect(
    dead_code,
    reason = "for the OpenAPI document only: the route reads the body itself"
)]
#[schemars(description = "The model to check (S-9.20).")]
pub(crate) struct ValidateRequest {
    /// The model's name, as list_library gives it.
    pub(crate) model: String,
    /// Count the load as keeping the other models (S-10.12).
    #[serde(default)]
    pub(crate) keep_loaded: bool,
    /// Read and ignored by this version.
    #[serde(default)]
    pub(crate) allow_partial_fit: bool,
    /// Give the model's built-in chat template in the answer.
    #[serde(default)]
    pub(crate) return_chat_template: bool,
}

/// `POST /admin/validate-model`'s answer (S-9.21).
#[derive(Debug, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-9.21)"
)]
#[schemars(rename = "ValidatedModel")]
pub(crate) struct Validated {
    /// Always true.
    valid: bool,
    /// Always `Model identifier is valid.`.
    message: &'static str,
    /// The model's name as the model lists show it.
    model: String,
    /// Whether it is loaded now.
    loaded: bool,
    /// Always true.
    gguf: bool,
    /// Whether it has a vision part.
    vision: bool,
    /// Whether it is an embedding model.
    embedding: bool,
    /// The header's context length; null when its file is not on the computer.
    native_context: Option<u64>,
    /// The header's block count; null when its file is not on the computer.
    layer_count: Option<u64>,
    /// The block count less the leading dense blocks when it has experts,
    /// else 0; null when its file is not on the computer.
    expert_layer_count: Option<u64>,
    /// Its built-in chat template, only with `return_chat_template`.
    chat_template: Option<String>,
    /// Its quantization, when known.
    quant: Option<String>,
    /// Whether its file is on the computer.
    downloaded: bool,
    /// The memory estimate's verdict: always null in this version.
    fits: Option<bool>,
    /// The memory estimate: always null in this version.
    estimate: Option<Map<String, Value>>,
    /// The models a load would unload, by the names the model lists show.
    would_unload: Vec<String>,
    /// Whether a load now would be refused as busy.
    busy: bool,
}

impl Loads {
    /// The answer for the local model `given` names (S-9.20, S-9.21);
    /// `keep_loaded` and `template` as the body gives them. `paths`: the
    /// caller may see paths (the sign-in cookie).
    async fn validate(
        &self,
        given: &str,
        (keep_loaded, template): (bool, bool),
        paths: bool,
    ) -> Result<Validated, ApiError> {
        let target = self.find(Some(given)).await?;
        let facts = match self.library.validate_facts(&target, template).await {
            Checked::Facts(facts) => facts,
            Checked::NotGguf => return Err(unusable("not_gguf", "is not a GGUF file", &target)),
            Checked::Unreadable => {
                return Err(unusable("model_unreadable", "cannot be read", &target));
            }
        };
        if let (Source::File, None) = (&target.source, &target.file) {
            let reason = format!(
                "model \"{}\": file not found: {}",
                target.name, target.model.source
            );
            return Err(error(
                StatusCode::BAD_REQUEST,
                ErrorType::InvalidRequest,
                "model_file_missing",
                if paths { reason } else { hide_paths(&reason) },
            ));
        }
        let loaded = self
            .loader
            .models
            .state(&target.name)
            .map(|(state, _)| state)
            == Some(State::Ready);
        // Nothing is unloaded when it is loaded; else the plan a load makes.
        let (would_unload, busy) = if loaded {
            (Vec::new(), false)
        } else {
            let loading = self.loading();
            let rules = Rules {
                limit: loading.max_loaded_models,
                co: loading.co_residency,
                keep_loaded,
            };
            match would_unload(self.loader.models.room_slots(&target.name), &rules) {
                Ok(names) => (names.iter().map(|name| public_name(name)).collect(), false),
                Err(Refusal::Busy { .. }) => (Vec::new(), true),
            }
        };
        Ok(Validated {
            valid: true,
            message: "Model identifier is valid.",
            model: public_name(&target.name),
            loaded,
            gguf: true,
            vision: facts.vision,
            embedding: facts.embedding,
            native_context: facts.native_context,
            layer_count: facts.layer_count,
            expert_layer_count: facts.expert_layer_count,
            chat_template: facts.chat_template,
            quant: facts.quant,
            downloaded: facts.downloaded,
            fits: None,
            estimate: None,
            would_unload,
            busy,
        })
    }
}

/// The 400 for a model file that is not usable, naming the model as
/// shown, never its path.
fn unusable(code: &'static str, what: &str, target: &Target) -> ApiError {
    error(
        StatusCode::BAD_REQUEST,
        ErrorType::InvalidRequest,
        code,
        format!("The file of `{}` {what}.", public_name(&target.name)),
    )
}

/// `POST /admin/validate-model` (S-9.20).
pub(crate) fn validate_model(
    gate: Arc<Gate>,
    request: axum::extract::Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let validated = async {
            let (bytes, cookie) = self::routes::read(request).await?;
            let (model, flags, _) = self::read(
                &bytes,
                &["keep_loaded", "allow_partial_fit", "return_chat_template"],
            )?;
            let alias = gate.library.alias_model(&model);
            let online = |name: &str| gate.chat.providers.has(name);
            if online(&model) || alias.as_deref().is_some_and(online) {
                return Err(ApiError::new(
                    StatusCode::BAD_REQUEST,
                    ErrorType::InvalidRequest,
                    "model_not_local",
                    format!("`{model}` is an online model; there is nothing to load"),
                ));
            }
            let flag = |at: usize| flags.get(at).copied().unwrap_or_default();
            gate.loads
                .validate(&model, (flag(0), flag(2)), cookie)
                .await
        };
        match validated.await {
            Ok(body) => ok(&body),
            Err(error) => error.into_response(),
        }
    })
}

#[cfg(test)]
mod gate_inline_tests {
    use super::*;
    use axum::http::StatusCode;
    use std::path::PathBuf;
    use std::sync::Arc;

    use axum::http::header::RETRY_AFTER;

    use crate::llama::manage::{Job, Operation, Start};
    use crate::llama::models::{Models, State};
    use crate::settings::LocalModel;

    /// Loads of `models` sharing `job`, each model a `[[local_model]]`
    /// whose file is missing.
    fn loads(models: &Models, job: &Job) -> Loads {
        let entries = models
            .names()
            .into_iter()
            .map(|name| LocalModel {
                source: format!("C:/missing/{name}.gguf"),
                name,
                ..LocalModel::default()
            })
            .collect();
        let library = Arc::new(
            crate::library::Library::new(PathBuf::new(), entries, models.clone()).unwrap(),
        );
        Loads::for_tests(models.clone(), library).with_job(job.clone())
    }

    fn update() -> Start<'static> {
        Start {
            operation: Operation::Update,
            requested_backend: None,
            from_tag: Some("b1"),
            automatic: false,
        }
    }

    #[tokio::test]
    async fn s13_27_loads_refused_503_during_update() {
        let models = Models::new(["tiny".to_owned()], 0);
        let job = Job::default();
        let loads = Arc::new(loads(&models, &job));
        assert!(loads.refused().is_ok());
        assert!(job.begin(update()));
        assert!(loads.refused().is_ok(), "only once the job says so");
        job.refuse_loads();
        let refused = loads.refused().unwrap_err();
        assert_eq!(refused.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            refused.object(),
            serde_json::json!({"message": UPDATING, "type": "server_error", "code": "model_busy"})
        );
        let answer = refused.into_response();
        assert_eq!(answer.headers()[RETRY_AFTER], "5");
        // The load route is refused too, before anything is begun.
        let route = loads
            .load_noting("tiny", (false, crate::hf::Whose::Nobody), &|| {})
            .await;
        assert_eq!(route.unwrap_err().code(), "model_busy");
        assert_eq!(
            models.state("tiny").map(|(state, _)| state),
            Some(State::Unloaded)
        );
        job.fail(
            "The update failed; the installed build was kept.",
            "no build",
        );
        assert!(loads.refused().is_ok(), "allowed again once the job ends");
    }

    #[test]
    fn s13_27_a_start_up_load_does_not_begin_during_an_update() {
        let models = Models::new(["tiny".to_owned()], 0);
        models.waiting_for_start_up(&["tiny".to_owned()]);
        let job = Job::default();
        let loads = loads(&models, &job);
        assert!(job.begin(update()));
        job.refuse_loads();
        assert!(!loads.begin_start_up("tiny", State::Loading));
        let found = models.find("tiny").unwrap();
        assert_eq!(found.state, State::Unloaded);
        assert!(!found.waiting);
        job.fail(
            "The update failed; the installed build was kept.",
            "no build",
        );
        assert!(loads.begin_start_up("tiny", State::Loading));
    }

    #[tokio::test]
    async fn s13_25_unload_all_stops_loads_and_counts_requests() {
        let models = Models::new(["a".to_owned(), "b".to_owned()], 0);
        let job = Job::default();
        let loads = loads(&models, &job);
        assert_eq!(loads.answering(), 0);
        let first = models.request("a");
        let second = models.request("b");
        assert_eq!(loads.answering(), 2);
        drop((first, second));
        assert_eq!(loads.answering(), 0);
        // A model that failed keeps its state; only ready or loading ones
        // are unloaded.
        models.failed("b", "it failed");
        assert!(!loads.unload_all(false).await.unwrap());
        assert_eq!(
            models.state("b"),
            Some((State::Failed, Some("it failed".to_owned())))
        );
    }
}

#[cfg(test)]
mod hold_inline_tests {
    use super::*;
    use crate::library::Library;
    use crate::library::found::tests::download;
    use crate::llama::models::{Models, State};
    use crate::llama::scratch::Scratch;
    use crate::settings::LocalModel;
    use axum::http::StatusCode;
    use std::fs;
    use std::net::TcpListener;

    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[tokio::test]
    async fn s19_24_loads_wait_while_a_model_is_removed() {
        let scratch = Scratch::new("hold-loads");
        let models_dir = scratch.join("models");
        download(
            &models_dir,
            ("acme", "Tiny-GGUF", "Q8_0"),
            &[("Tiny-Q8_0.gguf", b"weights")],
            None,
            true,
        );
        let models = Models::new(Vec::<String>::new(), 0);
        let library = Arc::new(Library::new(models_dir, Vec::new(), models.clone()).unwrap());
        let loads = Loads::for_tests(models, library);
        let held = loads
            .unloaded_and_held("acme/Tiny-GGUF:Q8_0")
            .await
            .unwrap();
        assert!(loads.room.try_lock().is_err(), "no load begins meanwhile");
        drop(held);
        assert!(loads.room.try_lock().is_ok());
        let refused = loads
            .unloaded_and_held("acme/Other:Q8_0")
            .await
            .unwrap_err();
        assert_eq!(refused.object()["code"], "model_not_found");
    }

    #[tokio::test]
    async fn s19_24_a_start_up_load_waits_while_a_model_is_removed() {
        let scratch = Scratch::new("hold-start-up");
        let models_dir = scratch.join("models");
        download(
            &models_dir,
            ("acme", "Tiny-GGUF", "Q8_0"),
            &[("Tiny-Q8_0.gguf", b"weights")],
            None,
            true,
        );
        let models = Models::new(Vec::<String>::new(), 0);
        let library = Arc::new(Library::new(models_dir, Vec::new(), models.clone()).unwrap());
        let loads = Arc::new(Loads::for_tests(models.clone(), library));
        let held = loads
            .unloaded_and_held("acme/Tiny-GGUF:Q8_0")
            .await
            .unwrap();
        // The start-up profile's turn, on its own thread, as at start-up.
        let turn = {
            let loads = Arc::clone(&loads);
            std::thread::spawn(move || {
                loads.begin_start_up("acme/Tiny-GGUF:Q8_0", State::Downloading)
            })
        };
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!turn.is_finished(), "no start-up load begins meanwhile");
        assert_eq!(
            models.state("acme/Tiny-GGUF:Q8_0").map(|(state, _)| state),
            Some(State::Unloaded)
        );
        drop(held);
        assert!(turn.join().unwrap(), "it begins once the removal is done");
        assert_eq!(
            models.state("acme/Tiny-GGUF:Q8_0").map(|(state, _)| state),
            Some(State::Downloading)
        );
        // A load already begun is not begun twice.
        let again = std::thread::spawn(move || {
            loads.begin_start_up("acme/Tiny-GGUF:Q8_0", State::Downloading)
        });
        assert!(!again.join().unwrap());
    }

    #[tokio::test]
    async fn s19_24_a_model_waiting_for_its_start_up_load_is_not_removed() {
        let scratch = Scratch::new("hold-start-up-waiting");
        let models_dir = scratch.join("models");
        download(
            &models_dir,
            ("acme", "Tiny-GGUF", "Q8_0"),
            &[("Tiny-Q8_0.gguf", b"weights")],
            None,
            true,
        );
        let name = "acme/Tiny-GGUF:Q8_0".to_owned();
        let models = Models::new([name.clone()], 0);
        models.waiting_for_start_up(std::slice::from_ref(&name));
        let library = Arc::new(Library::new(models_dir, Vec::new(), models.clone()).unwrap());
        let loads = Loads::for_tests(models.clone(), library);
        let refused = loads.unloaded_and_held(&name).await.unwrap_err();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        let refused = refused.object();
        assert_eq!(refused["type"], "invalid_request_error");
        assert_eq!(refused["code"], "model_busy");
        assert_eq!(
            refused["message"],
            "`acme/Tiny-GGUF:Q8_0` is waiting for its start-up load; try again once it has loaded"
        );
        assert!(models.find(&name).unwrap().waiting, "its turn still comes");
        assert!(loads.room.try_lock().is_ok());
        // Once its turn has begun and ended, it may be removed.
        assert!(models.try_begin(&name, State::Loading));
        models.cancelled(&name, false);
        assert!(loads.unloaded_and_held(&name).await.is_ok());
    }

    /// Whether something connects to `listener` within ten seconds; the
    /// connection is closed at once.
    fn asked(listener: &TcpListener) -> bool {
        listener.set_nonblocking(true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if listener.accept().is_ok() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        false
    }

    #[tokio::test]
    async fn s19_24_s10_5_a_load_queued_behind_a_removal_downloads_again() {
        let scratch = Scratch::new("hold-queued-load");
        let models_dir = scratch.join("models");
        let repo_dir = download(
            &models_dir,
            ("acme", "Tiny-GGUF", "Q8_0"),
            &[("Tiny-Q8_0.gguf", b"weights")],
            None,
            true,
        );
        let entry = LocalModel {
            name: "tiny".to_owned(),
            source: "acme/Tiny-GGUF:Q8_0".to_owned(),
            ..LocalModel::default()
        };
        let models = Models::new(["tiny".to_owned()], 0);
        let library =
            Arc::new(Library::new(models_dir.clone(), vec![entry], models.clone()).unwrap());
        let mut loads = Loads::for_tests(models, library);
        // A stand-in Hugging Face that only notes it was asked.
        let hf = TcpListener::bind("127.0.0.1:0").unwrap();
        loads.hub.base_url = format!("http://{}", hf.local_addr().unwrap());
        loads.hub.models_dir = models_dir;
        loads.program_found(Ok(scratch.join("no-llama-server.exe")));
        let loads = Arc::new(loads);
        let held = loads.unloaded_and_held("tiny").await.unwrap();
        let load = tokio::spawn({
            let loads = Arc::clone(&loads);
            async move {
                loads
                    .load_noting("tiny", (false, crate::hf::Whose::Nobody), &|| {})
                    .await
            }
        });
        // The load waits behind the removal, which deletes the files.
        tokio::time::sleep(Duration::from_millis(500)).await;
        fs::remove_dir_all(&repo_dir).unwrap();
        let asked = std::thread::spawn(move || asked(&hf));
        drop(held);
        assert!(load.await.unwrap().is_err());
        assert!(
            asked.join().unwrap(),
            "the load fetches the files again rather than opening the deleted ones"
        );
    }
}

#[cfg(test)]
mod provisioning_inline_tests {
    use super::*;
    use axum::http::StatusCode;
    use std::path::PathBuf;
    use std::sync::Arc;

    use crate::llama::manage::{Job, Operation, Start};
    use crate::llama::models::Models;

    fn loads() -> Arc<Loads> {
        let models = Models::new(["tiny".to_owned()], 0);
        let library = Arc::new(
            crate::library::Library::new(PathBuf::new(), Vec::new(), models.clone()).unwrap(),
        );
        Arc::new(Loads::for_tests(models, library))
    }

    fn job(loads: &Loads) -> &Job {
        &loads.job
    }

    #[tokio::test]
    async fn s13_41_a_load_waiting_for_the_look_is_answered_once_the_install_runs() {
        let loads = loads();
        let waiting = tokio::spawn({
            let loads = Arc::clone(&loads);
            async move { loads.program().await }
        });
        tokio::task::yield_now().await;
        assert!(job(&loads).begin(Start {
            operation: Operation::Install,
            requested_backend: Some("auto"),
            from_tag: None,
            automatic: true,
        }));
        assert_eq!(waiting.await.unwrap(), Err(NoProgram::Installing));
        assert!(loads.installing());
        let error = installing();
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(error.code(), "model_provisioning");
        assert_eq!(error.object()["message"], INSTALLING);
        // A failed install: loads fail with its reason (S-1.4).
        job(&loads).fail("The automatic llama.cpp install failed.", "no build");
        loads.program_found(Err("no program because".to_owned()));
        assert_eq!(
            loads.program().await,
            Err(NoProgram::Missing("no program because".to_owned()))
        );
    }

    #[tokio::test]
    async fn s1_4_an_install_from_the_route_does_not_refuse_loads() {
        let loads = loads();
        assert!(job(&loads).begin(Start {
            operation: Operation::Install,
            requested_backend: Some("auto"),
            from_tag: None,
            automatic: false,
        }));
        assert!(!loads.installing());
        loads.program_found(Ok(PathBuf::from("llama-server.exe")));
        assert_eq!(loads.program().await, Ok(PathBuf::from("llama-server.exe")));
    }
}

#[cfg(test)]
#[path = "loads-body-tests.rs"]
mod body_tests;

#[cfg(test)]
#[path = "loads-restart-tests.rs"]
mod restart_tests;

#[cfg(test)]
#[path = "loads-settings-tests.rs"]
mod settings_tests;
