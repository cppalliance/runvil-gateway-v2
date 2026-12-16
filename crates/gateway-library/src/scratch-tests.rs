//! Scratch folder and lightweight [`RuntimeState`] stand-in (`FakeModels`) for
//! `gateway-library` unit tests.

use crate::{
    ConfiguredLayers, ConfiguredModel, LoadSettings, RuntimeActivity, RuntimeModelState,
    RuntimeState, RuntimeStatus, short_context_note,
};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use tokio::sync::watch;

#[derive(Debug)]
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    pub(crate) fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-lib-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    pub(crate) fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.0.join(relative)
    }
}

impl AsRef<Path> for Scratch {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl std::ops::Deref for Scratch {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

#[derive(Debug, Clone, Default)]
struct ModelEntry {
    state: RuntimeModelState,
    error: Option<String>,
    own_limit: Option<u32>,
    in_progress: usize,
    reload_required: bool,
    removed: bool,
    helper: bool,
    sticky_layers: Option<ConfiguredLayers>,
}

#[derive(Debug)]
struct FakeInner {
    models: Mutex<HashMap<String, ModelEntry>>,
    downloads: Mutex<Vec<(String, String)>>,
    changes: watch::Sender<u64>,
}

/// Lightweight in-memory [`RuntimeState`] implementation for unit testing
/// `Library` without spinning up `llama-server` or `Gate`.
#[derive(Debug, Clone)]
pub(crate) struct FakeModels(Arc<FakeInner>);

impl Default for FakeModels {
    fn default() -> Self {
        Self::new(std::iter::empty::<String>(), 0)
    }
}

pub(crate) struct InFlightGuard {
    models: FakeModels,
    name: String,
}

impl Drop for InFlightGuard {
    fn drop(&mut self) {
        {
            let mut map = self
                .models
                .0
                .models
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            if let Some(entry) = map.get_mut(&self.name) {
                entry.in_progress = entry.in_progress.saturating_sub(1);
            }
        }
        self.models.bump();
    }
}

impl FakeModels {
    pub(crate) fn new(names: impl IntoIterator<Item = String>, _created: u64) -> Self {
        let mut map = HashMap::new();
        for name in names {
            map.insert(name, ModelEntry::default());
        }
        Self(Arc::new(FakeInner {
            models: Mutex::new(map),
            downloads: Mutex::new(Vec::new()),
            changes: watch::Sender::new(0),
        }))
    }

    fn bump(&self) {
        self.0.changes.send_modify(|n| *n = n.wrapping_add(1));
    }

    pub(crate) fn set(&self, name: &str, state: RuntimeModelState) {
        self.0
            .models
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name.to_owned())
            .or_default()
            .state = state;
        self.bump();
    }

    pub(crate) fn try_begin(&self, name: &str, state: RuntimeModelState) -> bool {
        self.set(name, state);
        true
    }

    pub(crate) fn ready_with_limit(&self, name: &str, own_limit: Option<u32>) -> bool {
        let mut map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = map.entry(name.to_owned()).or_default();
        entry.state = RuntimeModelState::Ready;
        entry.error = None;
        entry.own_limit = own_limit;
        drop(map);
        self.bump();
        true
    }

    pub(crate) fn memory_warning(&self, name: &str) -> Option<String> {
        let map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = map.get(name)?;
        (entry.state == RuntimeModelState::Ready)
            .then_some(entry.own_limit)
            .flatten()
            .map(short_context_note)
    }

    pub(crate) fn failed(&self, name: &str, reason: &str) {
        let mut map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = map.entry(name.to_owned()).or_default();
        entry.state = RuntimeModelState::Failed;
        entry.error = Some(reason.to_owned());
        drop(map);
        self.bump();
    }

    pub(crate) fn state(&self, name: &str) -> Option<(RuntimeModelState, Option<String>)> {
        let map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        map.get(name)
            .map(|entry| (entry.state, entry.error.clone()))
    }

    pub(crate) fn request(&self, name: &str) -> InFlightGuard {
        self.0
            .models
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name.to_owned())
            .or_default()
            .in_progress += 1;
        self.bump();
        InFlightGuard {
            models: self.clone(),
            name: name.to_owned(),
        }
    }

    pub(crate) fn set_sticky_layers(&self, name: &str, layers: ConfiguredLayers) {
        self.0
            .models
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(name.to_owned())
            .or_default()
            .sticky_layers = Some(layers);
    }

    pub(crate) fn add_active_download(&self, org: &str, repo: &str) {
        self.0
            .downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((org.to_owned(), repo.to_owned()));
    }

    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.0.changes.subscribe()
    }
}

impl RuntimeState for FakeModels {
    fn model_status(&self, name: &str, base: Option<&ConfiguredModel>) -> RuntimeStatus {
        let map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = map.get(name).cloned().unwrap_or_default();
        let effective_settings = base.map(|base| {
            let mut adjusted = base.clone();
            if let Some(layers) = entry.sticky_layers {
                adjusted.gpu_layers = layers;
            }
            LoadSettings::of(&adjusted)
        });
        RuntimeStatus {
            state: entry.state,
            error: entry.error,
            reload_required: entry.reload_required,
            memory_warning: (entry.state == RuntimeModelState::Ready)
                .then_some(entry.own_limit)
                .flatten()
                .map(short_context_note),
            is_removed: entry.removed,
            is_helper: entry.helper,
            effective_settings,
        }
    }

    fn activity(&self) -> RuntimeActivity {
        let map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        RuntimeActivity {
            any_active: map.values().any(|entry| entry.state.is_active()),
            any_loading: map
                .values()
                .any(|entry| entry.state == RuntimeModelState::Loading),
        }
    }

    fn active_download_repos(&self) -> Vec<(String, String)> {
        self.0
            .downloads
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    fn on_missing_from_disk(&self, name: &str) -> bool {
        let mut map = self.0.models.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = map.get_mut(name) else {
            return false;
        };
        if entry.in_progress > 0 || matches!(entry.state, RuntimeModelState::Loading) {
            return true;
        }
        entry.state = RuntimeModelState::Unloaded;
        entry.error = None;
        false
    }
}
