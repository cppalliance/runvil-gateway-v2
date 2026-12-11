//! The settings in effect (feature 26, part 26f): read at start-up, then
//! replaced whole at each apply (S-2.9 step 4) by the settings file as the
//! apply wrote it, except what waits for the next start.
//!
//! What waits for the next start: the settings only a hand edit changes
//! (S-2.11: `bind`, the key, `trust_loopback`, `llama_server_path`,
//! `[hf] base_url`, `cache_dir`), and, until this build makes them take
//! effect while running, the home-network listener (S-2.28), the models
//! folder and the Hugging Face cache (S-2.17) ([`NOT_YET_LIVE`]; the
//! conductor's decision for 13.6). Those keep the
//! values they ran with, and a change to them answers `restart_required`.
//! The Hugging Face token is used from the next request to Hugging Face
//! (S-2.25, milestone 14.7). The scan folders take effect at apply (S-19.15,
//! milestone 16.45). The embedding model takes effect at apply too (S-15.37,
//! milestone 24.11): a helper that no longer matches is removed.

use crate::settings::Settings;
use crate::settings::stage::review::Change;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;
/// The settings whose changes this build does not yet make take effect
/// while it runs, by the names the review's rows give them (S-2.8): they
/// wait for the next start.
pub(crate) const NOT_YET_LIVE: &[&str] = &[
    "server.lan_access",
    "server.lan_port",
    "local.model_storage_dir",
    "hf.cache_dir",
];

/// Whether `name` (a setting's name in `GET /admin/config`) waits for the
/// next start in this build though the spec has it take effect sooner.
pub(crate) fn not_yet_live(name: &str) -> bool {
    NOT_YET_LIVE.contains(&name)
}

/// Whether the applied change `change` waits for the next start: its
/// `applies` says so (the review's rows count [`NOT_YET_LIVE`] there).
pub(crate) fn waits_for_start(change: &Change) -> bool {
    change.needs_restart()
}

/// The settings in effect; shared, replaced whole at apply.
#[derive(Debug)]
pub(crate) struct Live(RwLock<Arc<Settings>>);

impl Live {
    /// The settings in effect at start-up.
    pub(crate) fn new(settings: Settings) -> Self {
        Self(RwLock::new(Arc::new(settings)))
    }

    /// The settings in effect now.
    pub(crate) fn get(&self) -> Arc<Settings> {
        Arc::clone(&self.0.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Takes `applied`, the settings file as an apply wrote it, into effect:
    /// what waits for the next start keeps its value ([`in_effect`]). The
    /// settings before and after.
    pub(crate) fn apply(&self, applied: Settings) -> (Arc<Settings>, Arc<Settings>) {
        let mut current = self.0.write().unwrap_or_else(PoisonError::into_inner);
        let before = Arc::clone(&current);
        let after = Arc::new(in_effect(&before, applied));
        *current = Arc::clone(&after);
        (before, after)
    }
}

/// The settings in effect after an apply: `applied`, with what waits for
/// the next start as it was in `running`.
pub(crate) fn in_effect(running: &Settings, applied: Settings) -> Settings {
    // The scan folders are taken; the other folders wait for the next start.
    let folders = crate::settings::Folders {
        scan_dirs: applied.folders.scan_dirs.clone(),
        scan_subfolders: applied.folders.scan_subfolders.clone(),
        ..running.folders.clone()
    };
    Settings {
        bind: running.bind,
        api_key: running.api_key.clone(),
        trust_loopback: running.trust_loopback,
        home_network: running.home_network,
        llama_server_path: running.llama_server_path.clone(),
        hf_base_url: running.hf_base_url.clone(),
        folders,
        ..applied
    }
}

use serde::Deserialize;
/// `[local] co_residency` (S-10.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CoResidency {
    /// `max_loaded_models` alone decides.
    Off,
    /// A load keeps the other models while graphics memory allows.
    Fit,
    /// A load keeps them or is refused.
    Always,
}

impl CoResidency {
    /// Its name as the settings file and `/admin/status` write it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Fit => "fit",
            Self::Always => "always",
        }
    }
}

/// `[local] embedding_device` (S-15.37): where the default embedding helper
/// runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EmbeddingDevice {
    /// On a graphics card when one has room (decided when the helper is
    /// added).
    Auto,
    /// On the processor.
    Cpu,
    /// On the graphics card.
    Gpu,
}

impl EmbeddingDevice {
    /// Its name as the settings file and `GET /admin/embedding-model` write
    /// it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        }
    }
}

/// The loading keys in effect.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Loading {
    /// `max_loaded_models`: 0 means no limit (default 1).
    pub(crate) max_loaded_models: usize,
    /// `co_residency` (default `off`).
    pub(crate) co_residency: CoResidency,
    /// `load_on_request` (default `false`).
    pub(crate) load_on_request: bool,
    /// `idle_unload_seconds`: 0 means never (default 0).
    pub(crate) idle_unload_seconds: u64,
    /// `idle_unload_save_slots` (default `true`).
    pub(crate) idle_unload_save_slots: bool,
    /// `idle_unload_requested_only` (default `false`).
    pub(crate) idle_unload_requested_only: bool,
    /// `embedding_device` (default `auto`).
    pub(crate) embedding_device: EmbeddingDevice,
}

impl Default for Loading {
    /// Every key left out.
    fn default() -> Self {
        Self {
            max_loaded_models: 1,
            co_residency: CoResidency::Off,
            load_on_request: false,
            idle_unload_seconds: 0,
            idle_unload_save_slots: true,
            idle_unload_requested_only: false,
            embedding_device: EmbeddingDevice::Auto,
        }
    }
}

/// The keys as written in `[local]`.
#[derive(Debug, Default, Deserialize)]
pub(super) struct Written {
    max_loaded_models: Option<usize>,
    co_residency: Option<String>,
    load_on_request: Option<bool>,
    idle_unload_seconds: Option<u64>,
    idle_unload_save_slots: Option<bool>,
    idle_unload_requested_only: Option<bool>,
    embedding_device: Option<String>,
}

impl Written {
    /// The keys in effect: what is written, else the default.
    pub(super) fn read(&self) -> Loading {
        let default = Loading::default();
        let co_residency = match self.co_residency.as_deref() {
            Some("fit") => CoResidency::Fit,
            Some("always") => CoResidency::Always,
            _ => CoResidency::Off,
        };
        let embedding_device = match self.embedding_device.as_deref() {
            Some("cpu") => EmbeddingDevice::Cpu,
            Some("gpu") => EmbeddingDevice::Gpu,
            _ => EmbeddingDevice::Auto,
        };
        Loading {
            max_loaded_models: self.max_loaded_models.unwrap_or(default.max_loaded_models),
            co_residency,
            load_on_request: self.load_on_request.unwrap_or(default.load_on_request),
            idle_unload_seconds: self
                .idle_unload_seconds
                .unwrap_or(default.idle_unload_seconds),
            idle_unload_save_slots: self
                .idle_unload_save_slots
                .unwrap_or(default.idle_unload_save_slots),
            idle_unload_requested_only: self
                .idle_unload_requested_only
                .unwrap_or(default.idle_unload_requested_only),
            embedding_device,
        }
    }
}

use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Duration;
use tokio::sync::Mutex;
/// The one lock of the settings edits.
#[derive(Debug, Clone, Default)]
pub(crate) struct Edits {
    /// Held by the edit running.
    lock: Arc<Mutex<()>>,
    /// How many cancels were asked for so far.
    cancels: Arc<AtomicU64>,
}

/// Why an edit's work gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Late {
    /// It did not end within the time limit (waiting for the lock
    /// included).
    TimedOut,
    /// The blocking task stopped; why.
    Stopped(String),
}

impl Edits {
    /// Runs `work` on a blocking task once no other edit runs, giving its
    /// result, or [`Late`] when that takes more than `wait` or the task
    /// stops.
    pub(crate) async fn run<T, F>(&self, wait: Duration, work: F) -> Result<T, Late>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let lock = Arc::clone(&self.lock);
        let ran = tokio::time::timeout(wait, async move {
            let guard = lock.lock_owned().await;
            tokio::task::spawn_blocking(move || {
                let _held = guard;
                work()
            })
            .await
        })
        .await;
        match ran {
            Ok(Ok(done)) => Ok(done),
            Ok(Err(error)) => Err(Late::Stopped(error.to_string())),
            Err(_) => Err(Late::TimedOut),
        }
    }

    /// The lock, when no edit holds it now: for reads that must never wait
    /// but may act only while no edit runs.
    pub(crate) fn try_hold(&self) -> Option<tokio::sync::OwnedMutexGuard<()>> {
        Arc::clone(&self.lock).try_lock_owned().ok()
    }

    /// A mark of the cancels so far, taken when an apply is asked for.
    pub(crate) fn ticket(&self) -> u64 {
        self.cancels.load(Ordering::SeqCst)
    }

    /// Cancels every apply asked for before now that has not begun writing.
    pub(crate) fn cancel_applies(&self) {
        self.cancels.fetch_add(1, Ordering::SeqCst);
    }

    /// Whether a cancel was asked for since `ticket` was taken.
    pub(crate) fn cancelled_since(&self, ticket: u64) -> bool {
        self.ticket() != ticket
    }
}

#[cfg(test)]
mod lock_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, mpsc};
    use std::time::Duration;

    use super::{Edits, Late};

    #[tokio::test]
    async fn s2_9_edits_run_one_at_a_time_and_a_late_one_keeps_the_lock() {
        let edits = Edits::default();
        let (release, held) = mpsc::channel::<()>();
        let inside = Arc::new(AtomicUsize::new(0));
        let first = {
            let inside = Arc::clone(&inside);
            edits.run(Duration::from_millis(200), move || {
                inside.fetch_add(1, Ordering::SeqCst);
                held.recv().ok();
                inside.fetch_sub(1, Ordering::SeqCst);
            })
        };
        // The first gives up waiting, but its work still holds the lock.
        assert_eq!(first.await, Err(Late::TimedOut));
        let second = {
            let inside = Arc::clone(&inside);
            edits.run(Duration::from_millis(200), move || {
                inside.load(Ordering::SeqCst)
            })
        };
        assert_eq!(second.await, Err(Late::TimedOut));
        release.send(()).unwrap();
        let third = {
            let inside = Arc::clone(&inside);
            edits.run(Duration::from_secs(10), move || {
                inside.load(Ordering::SeqCst)
            })
        };
        assert_eq!(third.await, Ok(0));
    }

    #[test]
    fn s2_9_a_cancel_counts_only_for_applies_asked_for_before_it() {
        let edits = Edits::default();
        let before = edits.ticket();
        assert!(!edits.cancelled_since(before));
        edits.clone().cancel_applies();
        assert!(edits.cancelled_since(before));
        assert!(!edits.cancelled_since(edits.ticket()));
    }
}

#[cfg(test)]
#[path = "live-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "live-loading-tests.rs"]
mod loading_tests;
