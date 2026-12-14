//! `GET /admin/status`'s body (S-10.24) and each local model's entry in it
//! (S-10.25), built from the Gateway's services. Names that are locations
//! are shown as location codes to key holders, and paths in error texts
//! are replaced (S-3.9, S-3.10); the sign-in cookie sees both as they are.
//!
//! Not built yet, so answered empty: `vram_gb` (the cards' planned memory, S-12,
//! feature 13), and an entry's `recommended_sampling` (S-6.11) and
//! `max_context` (S-12).

use crate::http::Gate;
use crate::library::hide::hide_paths;
use crate::library::hide::public_name;
use crate::progress::routes::Row;
use crate::progress::routes::endpoints;
use gateway_platform::Summary;
use schemars::JsonSchema;
use serde::Serialize;
/// `GET /admin/status`'s body: the contract's minimum (C-7.2), the
/// fields of S-10.24, `speech` (S-23.6) and `version` (S-4.14).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusReport")]
pub(crate) struct Status {
    /// The running profile's name, or null with no profile (C-7.2).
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
    /// does not limit which models may be loaded (S-10.26).
    model_allowlist: Option<Vec<String>>,
    /// How many model servers run now.
    local_children: usize,
    /// The graphics-card memory planned by the running local models, in
    /// GB; 0 until memory is planned (S-12).
    vram_gb: f64,
    /// The command queue (S-18.36).
    queue: Queue,
    /// One row per capability route (S-10.24, S-23.6).
    endpoints: Vec<Row>,
    /// Live transcription's state (S-23.6).
    speech: crate::speech::Report,
    /// The Gateway's version, as `--version` gives it (S-4.14).
    version: &'static str,
    /// Each configured local model's entry in the file's order, then each
    /// other local model not unloaded (S-10.25).
    local_models: Vec<LocalModelEntry>,
    /// The names of the local models that are ready.
    loaded: Vec<String>,
    /// `[local] max_loaded_models` in effect; 0 means no limit.
    max_loaded_models: usize,
    /// `[local] co_residency` in effect: `off`, `fit` or `always`.
    co_residency: &'static str,
}

/// The command queue's running and waiting commands (S-18.36).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusQueue")]
struct Queue {
    /// The running command that started last.
    active: Option<Active>,
    /// Every other running or waiting command, oldest first.
    pending: Vec<Pending>,
}

/// The running command that started last (S-18.36).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusActive")]
struct Active {
    /// The progress text's name for it (S-18.35).
    name: String,
    /// Seconds since 1970 when it started.
    started_at: u64,
}

/// Another running or waiting command (S-18.36).
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "StatusPending")]
struct Pending {
    /// The progress text's name for it (S-18.35).
    name: String,
    /// Seconds since 1970 when it was queued or started.
    queued_at: u64,
}

/// The command queue now (S-18.36).
fn queue(gate: &Gate) -> Queue {
    let listing = gate.progress.queue().listing();
    Queue {
        active: listing
            .active
            .map(|(name, started_at)| Active { name, started_at }),
        pending: (listing.pending.into_iter())
            .map(|(name, queued_at)| Pending { name, queued_at })
            .collect(),
    }
}

/// One local model's entry (S-10.25).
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
    /// The bytes loaded (S-10.22).
    bytes_loaded: u64,
    /// The bytes to load, 0 when not known.
    bytes_total: u64,
    /// Its request slots; null until its first load.
    slots: Option<u32>,
    /// The slots in use.
    running: Option<usize>,
    /// The requests waiting in its line.
    waiting: Option<usize>,
    /// Whether it runs with other load settings than a load would use now
    /// (S-10.7).
    reload_required: bool,
    /// Always null in this version (S-6.11).
    recommended_sampling: Option<Sampling>,
    /// The context its model server runs with; null when not running.
    context: Option<u32>,
    /// Always null in this version (S-12).
    max_context: Option<u32>,
    /// The load report's warning (S-12.37).
    memory_warning: Option<String>,
    /// Why it runs on the processor (S-13.40).
    cpu_fallback: Option<&'static str>,
}

/// The five sampling values recommended for a model (S-6.3, S-6.11); built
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
pub(super) fn build(gate: &Gate, paths: bool) -> Status {
    let (order, online) = (gate.library.order(), gate.chat.providers.get());
    let (aliases, speech) = (gate.library.aliases(), gate.speech.listed());
    let (models, kinds) = (gate.models).listed_now(&order, &online.models, &aliases, &speech);
    let entries = gate.library.local_models();
    let configured: Vec<String> = entries.iter().map(|entry| entry.name.clone()).collect();
    let others = gate.models.not_unloaded_beside(&configured);
    let loading = gate.loads.loading();
    Status {
        profile: gate.profiles.running().map(str::to_owned),
        progress: gate.progress.snapshot(),
        models,
        loading_models: gate
            .models
            .loading_names()
            .iter()
            .map(|name| public_name(name))
            .collect(),
        config_generation: format!("{}-{}", gate.models.started_at(), std::process::id()),
        supervised: false,
        model_allowlist: gate.profiles.allowlist().map(|names| {
            (names.iter())
                .map(|name| gate.loads.shown(name, paths))
                .collect()
        }),
        local_children: gate.models.live_servers(),
        vram_gb: 0.0,
        queue: queue(gate),
        endpoints: endpoints(gate, &kinds),
        speech: gate.speech.report(),
        version: env!("CARGO_PKG_VERSION"),
        local_models: configured
            .iter()
            .chain(&others)
            .map(|name| entry(gate, name, paths))
            .collect(),
        loaded: (gate.models.running().iter())
            .map(|name| gate.loads.shown(name, paths))
            .collect(),
        max_loaded_models: loading.max_loaded_models,
        co_residency: loading.co_residency.name(),
    }
}

/// `name`'s entry (S-10.25).
pub(super) fn entry(gate: &Gate, name: &str, paths: bool) -> LocalModelEntry {
    let row = gate.models.status_row(name);
    let configured = gate.library.local_models();
    let reload_required = gate
        .models
        .reload_required(name, configured.iter().find(|entry| entry.name == name));
    LocalModelEntry {
        name: gate.loads.shown(name, paths),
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
