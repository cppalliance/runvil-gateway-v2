//! The Gateway's shared state, which every route answers from. It holds
//! each area's service; that is state, not a list of routes (PLAN-MVP2.md,
//! milestone 4.1), so it is the one file of `http` that names other areas.

use crate::progress::Progress;
use crate::settings::ApiKey;
use crate::startup::stop::Stop;
use std::sync::Arc;
/// What every request is checked against, and what the routes answer
/// from.
#[derive(Debug)]
pub(crate) struct Gate {
    /// The port the Gateway listens on.
    pub(crate) port: u16,
    /// The bearer key.
    pub(crate) key: ApiKey,
    /// The named keys (S-3.16), checked after the Gateway's own key.
    pub(crate) named_keys: Arc<crate::auth::named_keys::NamedKeys>,
    /// This run's sign-in secret, which makes and checks the sign-in
    /// cookie (S-3.3).
    pub(crate) session: crate::auth::Session,
    /// Whether the `Host` check applies: only while listening on a loopback
    /// address (C-1.5).
    pub(crate) check_host: bool,
    /// `[server] trust_loopback`: whether programs on this computer may use
    /// the routes S-3.2 lists without a key (C-10.2).
    pub(crate) trust_loopback: bool,
    /// The progress summary (C-7.4).
    pub(crate) progress: Progress,
    /// The local models' states (S-10.1): `GET /v1/models` and
    /// `loading_models` (S-10.24).
    pub(crate) models: crate::llama::models::Models,
    /// Where `POST /shutdown` asks for the stop (C-3.7).
    pub(crate) stop: Stop,
    /// The chat relay (`POST /v1/chat/completions`).
    pub(crate) chat: crate::chat::Relay,
    /// The computer and its cards (`GET /admin/system`, S-12.10).
    pub(crate) system: Arc<gateway_platform::System>,
    /// Every local model (`GET /admin/library`, S-9.7) and their
    /// details (`GET /admin/model-info`, S-9.17).
    pub(crate) library: Arc<crate::library::Library>,
    /// Hugging Face through the Gateway (`/admin/hf/*`, S-17).
    pub(crate) hf: Arc<crate::hf::Hf>,
    /// The largest request body, in bytes (`[server] max_request_mb`,
    /// S-2.29).
    /// Replaced at apply (S-2.9), read at each request.
    pub(crate) request_limit: std::sync::atomic::AtomicUsize,
    /// The websites allowed to call the Gateway from a browser (`[server]
    /// cors_origins`, S-3.19). Replaced at apply (S-2.9), read at each
    /// request.
    pub(crate) allowed_sites: super::sites::AllowList,
    /// Loading and unloading models (S-10.5, S-10.8, S-10.22).
    pub(crate) loads: Arc<crate::llama::loads::Loads>,
    /// The download manager (`/admin/downloads`, S-18.15 to S-18.17).
    pub(crate) downloads: Arc<crate::downloads::Downloads>,
    /// The program's own llama.cpp (`/admin/llama/*`, S-13.22 to S-13.26).
    pub(crate) llama: Arc<crate::llama::manage::Manage>,
    /// The profiles and the saved selection (C-7.1 to C-7.3).
    pub(crate) profiles: Arc<crate::settings::profiles::Selection>,
    /// The settings file the settings routes read (S-2.3, S-2.6).
    pub(crate) view: Arc<crate::settings::view::View>,
    /// How much the log records (`[server] log_level`, E-1.23), changed at
    /// apply unless `RUST_LOG` decides.
    pub(crate) log_level: gateway_platform::Level,
    /// The Runvil cloud model sheet (`/admin/cloud-models`, S-16.29).
    pub(crate) sheets: Arc<crate::download::sheet::Sheets>,
    /// The logs the log routes read (`/admin/logs*`, S-21.2 to S-21.10).
    pub(crate) logs: Arc<gateway_platform::Logs>,
    /// The request monitor (`/admin/requests*`, S-21.14 to S-21.24).
    pub(crate) monitor: Arc<crate::log::monitor::Monitor>,
    /// The speed lines' interval (`[local] stats_interval_seconds`,
    /// S-21.25), changed at apply.
    pub(crate) speed: crate::llama::speed::Speed,
    /// The public address through Cloudflare (S-3.21, S-3.22).
    pub(crate) tunnel: Arc<crate::tunnel::Tunnel>,
    /// Live transcription (S-23.1, S-23.6).
    pub(crate) speech: Arc<crate::speech::Speech>,
}
