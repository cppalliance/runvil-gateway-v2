//! Live transcription coordination, download provisioning, and WebSocket route
//! wiring, backed by
//! [`gateway_speech`].

mod files;
pub(crate) mod load;
mod routes;
mod socket;

use gateway_speech::{Lease, Runtime, SessionRegistry};
use schemars::JsonSchema;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

/// Live transcription's state.
#[derive(Debug, Default)]
pub(crate) struct Speech {
    /// The speech models the profile chosen at start names, in its order.
    models: Vec<String>,
    /// Whether the speech load has finished.
    ready: AtomicBool,
    /// Whether the speech runtime in use runs on a graphics card.
    gpu: AtomicBool,
    /// Whether the speech load is running.
    loading: AtomicBool,
    /// Asked when the Gateway stops.
    stopping: crate::startup::stop::Stop,
    /// What the speech load needs; none when not set up.
    setup: Option<self::load::Setup>,
    /// The runtime the speech load publishes.
    runtime: Runtime,
    /// The open live sessions' places.
    sessions: SessionRegistry,
}

/// `speech` in `/admin/status`, in the existing Gateway's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "SpeechStatus")]
pub(crate) struct Report {
    /// Whether the profile chosen at start names a speech model.
    configured: bool,
    /// Whether the speech load has finished.
    ready: bool,
    /// Whether the speech runtime in use runs on a graphics card.
    gpu: bool,
}

impl Speech {
    /// Speech for the speech models `models` (none: not set up), with nothing
    /// to load.
    #[cfg(test)]
    pub(crate) fn new(models: Vec<String>) -> Self {
        Self {
            models,
            ..Self::default()
        }
    }

    /// Speech for the speech models `setup` names, to load once serving
    /// ([`Self::start`]).
    pub(crate) fn with_setup(setup: self::load::Setup) -> Self {
        Self {
            models: setup
                .models
                .iter()
                .map(|model| model.name.clone())
                .collect(),
            setup: (!setup.models.is_empty()).then_some(setup),
            ..Self::default()
        }
    }

    /// `speech` in `/admin/status` now.
    pub(crate) fn report(&self) -> Report {
        Report {
            configured: !self.models.is_empty(),
            ready: self.ready(),
            gpu: self.gpu.load(Ordering::Acquire),
        }
    }

    /// Whether the speech load has finished.
    pub(crate) fn ready(&self) -> bool {
        self.ready.load(Ordering::Acquire)
    }

    /// Whether the speech load is running (S-23.6's `provisioning`).
    pub(crate) fn loading(&self) -> bool {
        self.loading.load(Ordering::Acquire)
    }

    /// The speech models `GET /v1/models` lists now: the
    /// profile's, once the speech load has finished; none before.
    pub(crate) fn listed(&self) -> Vec<String> {
        if self.ready() {
            self.models.clone()
        } else {
            Vec::new()
        }
    }

    /// The speech load has finished, its runtime on a graphics card when `gpu`.
    pub(crate) fn finished(&self, gpu: bool) {
        self.gpu.store(gpu, Ordering::Release);
        self.loading.store(false, Ordering::Release);
        self.ready.store(true, Ordering::Release);
    }

    /// A session's borrow of the runtime, once speech is ready; `None` before,
    /// and once stopping (S-23.1's 503).
    fn lease(&self) -> Option<Lease> {
        self.ready().then(|| self.runtime.active()).flatten()
    }

    /// The stop's first step for speech: no new session, and the open
    /// ones end at once, since an upgraded connection is not one the connection
    /// drain waits for. [`Self::stop`] then waits for them.
    pub(crate) fn end_sessions(&self) {
        self.stopping.request();
        self.runtime.end_sessions();
    }
}

#[cfg(test)]
#[path = "speech/status-tests.rs"]
mod status_tests;
