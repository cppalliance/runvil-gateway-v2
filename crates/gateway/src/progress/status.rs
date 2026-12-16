//! Assembles `GET /admin/status` and per-model status rows behind the narrow
//! [`StatusSources`] trait, redacting disk paths and replacing location names
//! with `loc:` codes for non-cookie callers.

use crate::library::hide::hide_paths;
use crate::library::hide::public_name;
use crate::progress::routes::Row;
use crate::progress::routes::endpoints;
use gateway_platform::Summary;
use schemars::JsonSchema;
use serde::Serialize;

/// Narrow read-only capability projection required to assemble `GET /admin/status`
/// without importing `AppState`.
pub(crate) trait StatusSources {
    fn library(&self) -> &crate::library::Library;
    fn models(&self) -> &crate::llama::models::Models;
    fn loads(&self) -> &crate::llama::loads::Loads;
    fn online_models(&self) -> Vec<crate::settings::online::OnlineModel>;
    fn speech(&self) -> &crate::speech::Speech;
    fn progress(&self) -> &crate::progress::Progress;
    fn profiles(&self) -> &crate::settings::profiles::Selection;
}

impl<T: StatusSources> StatusSources for std::sync::Arc<T> {
    fn library(&self) -> &crate::library::Library {
        (**self).library()
    }
    fn models(&self) -> &crate::llama::models::Models {
        (**self).models()
    }
    fn loads(&self) -> &crate::llama::loads::Loads {
        (**self).loads()
    }
    fn online_models(&self) -> Vec<crate::settings::online::OnlineModel> {
        (**self).online_models()
    }
    fn speech(&self) -> &crate::speech::Speech {
        (**self).speech()
    }
    fn progress(&self) -> &crate::progress::Progress {
        (**self).progress()
    }
    fn profiles(&self) -> &crate::settings::profiles::Selection {
        (**self).profiles()
    }
}
/// `GET /admin/status`'s body: the contract's minimum, the
/// fields of S-10.24, `speech` and `version`.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusReport")]
pub(crate) struct Status {
    /// The running profile's name, or null with no profile.
    profile: Option<String>,
    progress: Summary,
    /// The ids `GET /v1/models` lists now, in its order.
    models: Vec<String>,
    /// The public names of the local models loading or downloading.
    loading_models: Vec<String>,
    /// A text that changes at every start of the Gateway.
    config_generation: String,
    /// Always false: the Gateway is restarted only by its owner.
    supervised: bool,
    /// The running profile's `models` list, or null with no profile. It
    /// does not limit which models may be loaded.
    model_allowlist: Option<Vec<String>>,
    /// How many model servers run now.
    local_children: usize,
    /// The graphics-card memory planned by the running local models, in
    /// GB; 0 until memory is planned.
    vram_gb: f64,
    /// The command queue.
    queue: Queue,
    /// One row per capability route.
    endpoints: Vec<Row>,
    /// Live transcription's state.
    speech: crate::speech::Report,
    /// The Gateway's version, as `--version` gives it.
    version: &'static str,
    /// Each configured local model's entry in the file's order, then each
    /// other local model not unloaded.
    local_models: Vec<LocalModelEntry>,
    /// The names of the local models that are ready.
    loaded: Vec<String>,
    /// `[local] max_loaded_models` in effect; 0 means no limit.
    max_loaded_models: usize,
    /// `[local] co_residency` in effect: `off`, `fit` or `always`.
    co_residency: &'static str,
}

/// The command queue's running and waiting commands.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusQueue")]
struct Queue {
    /// The running command that started last.
    active: Option<Active>,
    /// Every other running or waiting command, oldest first.
    pending: Vec<Pending>,
}

/// The running command that started last.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusActive")]
struct Active {
    /// The progress text's name for it.
    name: String,
    /// Seconds since 1970 when it started.
    started_at: u64,
}

/// Another running or waiting command.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusPending")]
struct Pending {
    /// The progress text's name for it.
    name: String,
    /// Seconds since 1970 when it was queued or started.
    queued_at: u64,
}

/// The command queue now.
fn queue(sources: &impl StatusSources) -> Queue {
    let listing = sources.progress().queue().listing();
    Queue {
        active: listing
            .active
            .map(|(name, started_at)| Active { name, started_at }),
        pending: (listing.pending.into_iter())
            .map(|(name, queued_at)| Pending { name, queued_at })
            .collect(),
    }
}

/// One local model's entry.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "LocalModelEntry")]
pub(crate) struct LocalModelEntry {
    /// The model's name; a location is shown as its code to key holders.
    name: String,
    /// `unloaded`, `downloading`, `loading`, `ready` or `failed`.
    state: &'static str,
    /// The last failure's message.
    error: Option<String>,
    /// Its model server runs and it is ready.
    loaded: bool,
    /// Its model server's process id.
    pid: Option<u32>,
    /// Requests in progress on it.
    in_progress: usize,
    /// Whole seconds since it was last used.
    idle_seconds: u64,
    /// How many times its model server was started again after dying.
    restarts: u32,
    /// The bytes loaded.
    bytes_loaded: u64,
    /// The bytes to load, 0 when not known.
    bytes_total: u64,
    /// Its request slots; null until its first load.
    slots: Option<u32>,
    /// The slots in use.
    running: Option<usize>,
    /// The requests waiting in its line.
    waiting: Option<usize>,
    /// Whether it runs with other load settings than a load would use now.
    reload_required: bool,
    /// Always null in this version.
    recommended_sampling: Option<Sampling>,
    /// The context its model server runs with; null when not running.
    context: Option<u32>,
    /// Always null in this version.
    max_context: Option<u32>,
    /// The load report's warning.
    memory_warning: Option<String>,
    /// Why it runs on the processor.
    cpu_fallback: Option<&'static str>,
}

/// The five sampling values recommended for a model; built
/// with section 6's recommendation.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "RecommendedSampling")]
struct Sampling {
    temperature: f64,
    top_p: f64,
    top_k: i64,
    min_p: f64,
    presence_penalty: f64,
}

/// The status now; `paths` is whether the caller may see paths (the
/// sign-in cookie).
pub(super) fn build(sources: &impl StatusSources, paths: bool) -> Status {
    let (order, online) = (sources.library().order(), sources.online_models());
    let (aliases, speech) = (sources.library().aliases(), sources.speech().listed());
    let (models, kinds) = sources
        .models()
        .listed_now(&order, &online, &aliases, &speech);
    let entries = sources.library().local_models();
    let configured: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    let others = sources.models().not_unloaded_beside(&configured);
    let loading = sources.loads().loading();
    Status {
        profile: sources.profiles().running().map(str::to_owned),
        progress: sources.progress().snapshot(),
        models,
        loading_models: sources
            .models()
            .loading_names()
            .iter()
            .map(|name| public_name(name))
            .collect(),
        config_generation: format!("{}-{}", sources.models().started_at(), std::process::id()),
        supervised: false,
        model_allowlist: sources.profiles().allowlist().map(|names| {
            (names.iter())
                .map(|name| sources.loads().shown(name, paths))
                .collect()
        }),
        local_children: sources.models().live_servers(),
        vram_gb: 0.0,
        queue: queue(sources),
        endpoints: endpoints(
            sources.library(),
            sources.models(),
            sources.speech(),
            &kinds,
        ),
        speech: sources.speech().report(),
        version: env!("CARGO_PKG_VERSION"),
        local_models: configured
            .iter()
            .chain(&others)
            .map(|name| entry(sources, name, paths))
            .collect(),
        loaded: (sources.models().running().iter())
            .map(|name| sources.loads().shown(name, paths))
            .collect(),
        max_loaded_models: loading.max_loaded_models,
        co_residency: loading.co_residency.name(),
    }
}

/// `name`'s entry.
pub(super) fn entry(sources: &impl StatusSources, name: &str, paths: bool) -> LocalModelEntry {
    let row = sources.models().status_row(name);
    let configured = sources.library().local_models();
    let reload_required = sources
        .models()
        .reload_required(name, configured.iter().find(|entry| entry.name == name));
    LocalModelEntry {
        name: sources.loads().shown(name, paths),
        state: row.state.name(),
        error: row
            .error
            .map(|error| if paths { error } else { hide_paths(&error) }),
        loaded: row.loaded,
        pid: row.pid,
        in_progress: row.in_progress,
        idle_seconds: row.idle_seconds,
        restarts: row.restarts,
        bytes_loaded: row.bytes_loaded,
        bytes_total: row.bytes_total,
        slots: row.slots,
        running: row.running,
        waiting: row.waiting,
        reload_required,
        recommended_sampling: None,
        context: row.context,
        max_context: None,
        memory_warning: row.memory_warning,
        cpu_fallback: row.cpu_fallback,
    }
}
