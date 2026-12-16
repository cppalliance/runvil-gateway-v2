//! Binary-shell application state (`AppState`) passed to thin route adapters,
//! pairing [`HttpPolicy`] with domain service handles and implementing narrow
//! capability traits (`StatusSources`, `ApplyTargets`, `ProviderLookup`) for
//! cross-area orchestrators.

use super::policy::HttpPolicy;
use super::sites::AllowList;
use crate::progress::Progress;
use crate::startup::stop::Stop;
use std::sync::Arc;

/// Shared binary-shell state from which route adapters project only the narrow
/// services they need.
#[derive(Debug)]
pub(crate) struct AppState {
    /// Transport, authentication, CORS, and body-size policy for `http::dispatch`.
    pub(crate) policy: Arc<HttpPolicy>,
    /// Live progress summary stream (`GET /admin/events`, `GET /admin/status`).
    pub(crate) progress: Progress,
    /// Local model runtime state table (`GET /v1/models`).
    pub(crate) models: crate::llama::models::Models,
    /// Shutdown signal coordinator (`POST /shutdown`).
    pub(crate) stop: Stop,
    /// Chat, embeddings, rerank, and web-search relay.
    pub(crate) chat: crate::chat::Relay,
    /// Host hardware and GPU report (`GET /admin/system`).
    pub(crate) system: Arc<gateway_platform::System>,
    /// Local model library, GGUF inspector, caches, and folder browser.
    pub(crate) library: Arc<crate::library::Library>,
    /// Hugging Face Hub discovery and metadata service (`/admin/hf/*`).
    pub(crate) hf: Arc<crate::hf::Hf>,
    /// Local model load/unload/eviction coordinator.
    pub(crate) loads: Arc<crate::llama::loads::Loads>,
    /// Model download job queue (`/admin/downloads*`).
    pub(crate) downloads: Arc<crate::downloads::Downloads>,
    /// Managed `llama.cpp` release installer/updater (`/admin/llama/*`).
    pub(crate) llama: Arc<crate::llama::manage::Manage>,
    /// Configured profiles and active selection (`/admin/profiles*`, `/switch`).
    pub(crate) profiles: Arc<crate::settings::profiles::Selection>,
    /// Settings file and staged-edit view (`/admin/config*`).
    pub(crate) view: Arc<crate::settings::view::View>,
    /// Live log-level handle (`[server] log_level`).
    pub(crate) log_level: gateway_platform::Level,
    /// Cloud provider model catalog (`/admin/cloud-models*`).
    pub(crate) sheets: Arc<crate::download::sheet::Sheets>,
    /// Log reader and ZIP exporter (`/admin/logs*`).
    pub(crate) logs: Arc<gateway_platform::Logs>,
    /// In-memory chat request monitor (`/admin/requests*`).
    pub(crate) monitor: Arc<crate::log::monitor::Monitor>,
    /// Periodic `llama-server` speed poller (`[local] stats_interval_seconds`).
    pub(crate) speed: crate::llama::speed::Speed,
    /// Quick public tunnel coordinator (`server.public_tunnel`).
    pub(crate) tunnel: Arc<crate::tunnel::Tunnel>,
    /// Live speech transcription service (`GET /v1/realtime`).
    pub(crate) speech: Arc<crate::speech::Speech>,
}

impl AppState {
    /// Primary Gateway bearer key.
    pub(crate) fn key(&self) -> &str {
        self.policy.key()
    }

    /// Scoped named API keys handle.
    pub(crate) fn named_keys(&self) -> &Arc<gateway_secrets::NamedKeys> {
        &self.policy.named_keys
    }

    /// Per-run browser session cookie handle.
    pub(crate) fn session(&self) -> &gateway_secrets::Session {
        &self.policy.session
    }

    /// Maximum request body size in bytes.
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "paired with set_request_limit on AppState")
    )]
    pub(crate) fn request_limit(&self) -> usize {
        self.policy.request_limit()
    }

    /// Updates maximum request body size in bytes on config apply.
    pub(crate) fn set_request_limit(&self, bytes: usize) {
        self.policy.set_request_limit(bytes);
    }

    /// Cross-origin website allowlist.
    pub(crate) fn allowed_sites(&self) -> &AllowList {
        &self.policy.allowed_sites
    }

    /// Builds a [`crate::tunnel::RouterFactory`] serving the public tunnel listener
    /// without coupling `tunnel` back to `http` or `AppState`.
    pub(crate) fn public_router_factory(self: &Arc<Self>) -> crate::tunnel::RouterFactory {
        let state = Arc::clone(self);
        Arc::new(move || {
            super::router(Arc::clone(&state), super::Listener::Public)
                .map_err(|error| error.to_string())
        })
    }
}

impl crate::llama::loads::ProviderLookup for AppState {
    fn has_online_model(&self, name: &str) -> bool {
        self.chat.providers.has(name)
    }
}

impl crate::chat::ChatServices for AppState {
    fn relay(&self) -> &crate::chat::Relay {
        &self.chat
    }

    fn models(&self) -> &crate::llama::models::Models {
        &self.models
    }

    fn loads(&self) -> &Arc<crate::llama::loads::Loads> {
        &self.loads
    }

    fn library(&self) -> &Arc<crate::library::Library> {
        &self.library
    }

    fn monitor(&self) -> &Arc<crate::log::monitor::Monitor> {
        &self.monitor
    }

    fn system(&self) -> &Arc<gateway_platform::System> {
        &self.system
    }
}

impl crate::progress::status::StatusSources for AppState {
    fn library(&self) -> &crate::library::Library {
        &self.library
    }

    fn models(&self) -> &crate::llama::models::Models {
        &self.models
    }

    fn loads(&self) -> &crate::llama::loads::Loads {
        &self.loads
    }

    fn online_models(&self) -> Vec<crate::settings::online::OnlineModel> {
        self.chat.providers.get().models.clone()
    }

    fn speech(&self) -> &crate::speech::Speech {
        &self.speech
    }

    fn progress(&self) -> &Progress {
        &self.progress
    }

    fn profiles(&self) -> &crate::settings::profiles::Selection {
        &self.profiles
    }
}

impl crate::settings::apply::ApplyTargets for AppState {
    fn set_own_hf_token(&self, token: Option<String>) {
        self.hf.own_token().set(token);
    }

    fn set_online_providers(&self, online: crate::settings::online::Online) {
        self.chat.providers.set(online);
    }

    fn set_web_search(&self, web_search: Option<crate::settings::WebSearch>) {
        self.chat.search.set(web_search);
    }

    fn library(&self) -> &crate::library::Library {
        &self.library
    }

    fn models(&self) -> &crate::llama::models::Models {
        &self.models
    }

    fn loads(&self) -> &crate::llama::loads::Loads {
        &self.loads
    }

    fn set_chat_limits(&self, limits: crate::chat::Limits) {
        self.chat.set_limits(limits);
    }

    fn set_request_limit(&self, bytes: usize) {
        AppState::set_request_limit(self, bytes);
    }

    fn set_cors_origins(&self, origins: &[String]) {
        self.allowed_sites().set(origins);
    }

    fn stop_public_tunnel(&self) {
        self.tunnel.stop();
    }

    fn profiles(&self) -> &crate::settings::profiles::Selection {
        &self.profiles
    }

    fn set_log_level(&self, level: tracing::level_filters::LevelFilter) {
        self.log_level.set(level);
    }

    fn set_request_monitor(&self, enabled: bool) {
        self.monitor.set_enabled(enabled);
    }

    fn set_speed_interval(&self, seconds: u64) {
        self.speed.set(seconds);
    }

    fn set_cloud_models_url(&self, url: Option<String>) {
        self.sheets.set_file_address(url);
    }

    fn view(&self) -> &crate::settings::view::View {
        &self.view
    }
}

impl crate::settings::resources::ResourceState for AppState {
    fn view(&self) -> &Arc<crate::settings::view::View> {
        &self.view
    }

    fn profiles(&self) -> &crate::settings::profiles::Selection {
        &self.profiles
    }

    fn library(&self) -> &Arc<crate::library::Library> {
        &self.library
    }
}
