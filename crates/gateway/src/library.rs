//! Binary-shell adapter connecting [`gateway_library::Library`] to `gateway`'s
//! [`Models`], [`LocalModel`] settings, [`crate::downloads::Jobs`], and OpenAPI
//! routes (`routes`).

mod routes;

pub(crate) use gateway_library::{
    Checked, Details, FOUND_CONTEXT, FileFacts, Row, WAIT, repo_shape as shape, short_context_note,
};

pub(crate) mod browse {
    pub(crate) use gateway_library::{
        BrowseFolders as Folders, BrowseListing as Listing, BrowseRefusal as Refusal,
    };
}

pub(crate) mod caches {
    pub(crate) use gateway_library::{
        CacheEntry as Entry, CacheSetup as Setup, CacheSizes as Sizes, CachesCleared as Cleared,
    };
    pub(crate) mod measure {
        pub(crate) use gateway_library::{
            CACHE_ENV_VARIABLES as VARIABLES, CACHE_KEYS as KEYS, OwnFolders as Own,
        };
    }
}

pub(crate) mod disk {
    pub(crate) mod hf_cache {
        pub(crate) use gateway_library::{
            hf_cache_copy as cache_copy, is_hf_cache_readable as readable,
        };
    }
    pub(crate) mod others {
        pub(crate) use gateway_library::OtherApps;
    }
    pub(crate) mod scan {
        pub(crate) use gateway_library::{
            SCAN_DIR_FLAG as COMMAND_LINE, ScanDir, ScanFolder as Folder,
            ScanFolderSource as FolderSource, check_scan_dir_on_disk as checked_on_disk,
            scan_dirs_in_file as in_file,
        };
    }
}

pub(crate) mod found {
    pub(crate) use gateway_library::find_downloaded_version as version;
}

pub(crate) mod gguf {
    pub(crate) use gateway_library::{
        GgufHeader as Header, GgufWordSource as Source, parse_header as read,
    };
}

pub(crate) mod hide {
    pub(crate) use gateway_library::{hide_paths, is_location, public_name};
}

pub(crate) mod names {
    pub(crate) use gateway_library::{
        Forms, Keyed, Matcher, Reached, refusal_model_name as missing, repo_of,
    };
}

pub(crate) mod remove {
    pub(crate) use gateway_library::{
        RemoveFailure as Failure, RemoveRefusal as Refusal, plain_path as plain,
    };
}

pub(crate) mod reveal {
    pub(crate) use gateway_library::{RevealAsked as Asked, RevealBlocked as Blocked};
}

pub(crate) mod target {
    use crate::settings::LocalModel;
    pub(crate) use gateway_library::{OnDisk, QuantMissing as Missing, TargetSource as Source};
    use std::path::PathBuf;

    /// Resolved local model target enriched with the full [`LocalModel`].
    #[derive(Debug, Clone)]
    pub(crate) struct Target {
        pub(crate) name: String,
        pub(crate) model: LocalModel,
        pub(crate) source: Source,
        pub(crate) file: Option<PathBuf>,
        pub(crate) projector: Option<PathBuf>,
        pub(crate) own_limit: Option<u32>,
        pub(crate) quant: Option<String>,
    }

    impl Target {
        pub(crate) fn needs_download(&self) -> bool {
            self.file.is_none() || self.source == Source::Link
        }
    }

    #[derive(Debug)]
    pub(crate) enum Named {
        Model(Box<Target>),
        NotFound,
        QuantMissing(Missing),
        NotOne,
    }
}

use crate::downloads::Jobs;
use crate::llama::models::{Models, State, Unload};
use crate::settings::{Alias, GpuLayers, LocalModel, Written};
use gateway_library::{
    ConfiguredLayers, ConfiguredModel, LoadSettings, ResolvedTarget, RuntimeActivity,
    RuntimeModelState, RuntimeState, RuntimeStatus,
};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, RwLock};

fn to_configured(model: &LocalModel) -> ConfiguredModel {
    let gpu_layers = match model.gpu_layers {
        GpuLayers::Auto => ConfiguredLayers::Auto,
        GpuLayers::LlamaCpp => ConfiguredLayers::LlamaCpp,
        GpuLayers::Layers(n) => ConfiguredLayers::Layers(n),
    };
    ConfiguredModel {
        name: model.name.clone(),
        source: model.source.clone(),
        context: model.context,
        gpu_layers,
        parallel: model.parallel,
        cache_type_k: model.key_format().map(str::to_owned),
        cache_type_v: model.value_format().map(str::to_owned),
        extra_args: model.extra_args.clone(),
    }
}

fn from_configured(configured: &ConfiguredModel) -> LocalModel {
    let gpu_layers = match configured.gpu_layers {
        ConfiguredLayers::Auto => GpuLayers::Auto,
        ConfiguredLayers::LlamaCpp => GpuLayers::LlamaCpp,
        ConfiguredLayers::Layers(n) => GpuLayers::Layers(n),
    };
    LocalModel {
        name: configured.name.clone(),
        source: configured.source.clone(),
        context: configured.context,
        gpu_layers,
        parallel: configured.parallel,
        cache_type_k: configured.cache_type_k.clone().map(Written::Text),
        cache_type_v: configured.cache_type_v.clone().map(Written::Text),
        extra_args: configured.extra_args.clone(),
        ..LocalModel::default()
    }
}

/// Reads load-time [`FileFacts`] for `model` and `file`.
pub(crate) fn at_load(model: &LocalModel, file: &Path, name_quant: Option<&str>) -> FileFacts {
    gateway_library::at_load(&model.source, file, name_quant)
}

#[derive(Debug, Clone)]
struct GatewayRuntime {
    models: Models,
    entries: Arc<RwLock<Arc<Vec<LocalModel>>>>,
    jobs: Arc<Mutex<Option<Jobs>>>,
}

impl RuntimeState for GatewayRuntime {
    fn model_status(&self, name: &str, base: Option<&ConfiguredModel>) -> RuntimeStatus {
        let (state, error) = match self.models.state(name) {
            Some((State::Unloaded, err)) => (RuntimeModelState::Unloaded, err),
            Some((State::Downloading, err)) => (RuntimeModelState::Downloading, err),
            Some((State::Loading, err)) => (RuntimeModelState::Loading, err),
            Some((State::Ready, err)) => (RuntimeModelState::Ready, err),
            Some((State::Failed, err)) => (RuntimeModelState::Failed, err),
            None => (RuntimeModelState::Unloaded, None),
        };
        let (reload_required, effective_settings) = match base {
            Some(base) => {
                let entries =
                    Arc::clone(&self.entries.read().unwrap_or_else(PoisonError::into_inner));
                let found = entries.iter().find(|model| model.name == name);
                let reload_required = self.models.reload_required(name, found);
                let effective = self.models.in_effect(name, from_configured(base));
                (
                    reload_required,
                    Some(LoadSettings::of(&to_configured(&effective))),
                )
            }
            None => (false, None),
        };
        RuntimeStatus {
            state,
            error,
            reload_required,
            memory_warning: self.models.memory_warning(name),
            is_removed: self.models.is_removed(name),
            is_helper: self.models.helper_layers(name).is_some(),
            effective_settings,
        }
    }

    fn activity(&self) -> RuntimeActivity {
        let any_active = self.models.names().iter().any(|name| {
            matches!(
                self.models.state(name).map(|(state, _)| state),
                Some(State::Downloading | State::Loading | State::Ready)
            )
        });
        RuntimeActivity {
            any_active,
            any_loading: !self.models.loading_names().is_empty(),
        }
    }

    fn active_download_repos(&self) -> Vec<(String, String)> {
        let jobs = self
            .jobs
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        jobs.into_iter()
            .flat_map(|jobs| jobs.active())
            .map(|job| (job.parsed.org().to_owned(), job.parsed.repo().to_owned()))
            .collect()
    }

    fn on_missing_from_disk(&self, name: &str) -> bool {
        match self.models.unload_if_idle(name) {
            None => true,
            Some(Unload::Stop(server) | Unload::Cancel(Some(server))) => {
                tracing::info!("model \"{name}\" is no longer on disk; unloading it");
                server.stop();
                false
            }
            Some(Unload::Busy(_) | Unload::Cancel(None) | Unload::Nothing) => false,
        }
    }
}

/// Binary-shell wrapper pairing [`gateway_library::Library`] with the full
/// [`LocalModel`] settings slice.
#[derive(Debug)]
pub(crate) struct Library {
    inner: Arc<gateway_library::Library<GatewayRuntime>>,
    entries: Arc<RwLock<Arc<Vec<LocalModel>>>>,
    entries_write: Mutex<()>,
    jobs: Arc<Mutex<Option<Jobs>>>,
    models: Models,
}

impl Library {
    pub(crate) fn new(
        models_dir: PathBuf,
        local_models: Vec<LocalModel>,
        models: Models,
    ) -> Result<Self, String> {
        let configured: Vec<ConfiguredModel> = local_models.iter().map(to_configured).collect();
        let entries = Arc::new(RwLock::new(Arc::new(local_models)));
        let jobs = Arc::new(Mutex::new(None));
        let runtime = GatewayRuntime {
            models: models.clone(),
            entries: Arc::clone(&entries),
            jobs: Arc::clone(&jobs),
        };
        let inner = gateway_library::Library::new(models_dir, configured, runtime)
            .map_err(|error| error.to_string())?;
        Ok(Self {
            inner: Arc::new(inner),
            entries,
            entries_write: Mutex::new(()),
            jobs,
            models,
        })
    }

    fn map_inner(
        self,
        f: impl FnOnce(
            gateway_library::Library<GatewayRuntime>,
        ) -> gateway_library::Library<GatewayRuntime>,
    ) -> Self {
        let Self {
            inner,
            entries,
            entries_write,
            jobs,
            models,
        } = self;
        let inner = match Arc::try_unwrap(inner) {
            Ok(inner) => Arc::new(f(inner)),
            Err(arc) => {
                debug_assert!(false, "Library builder called after sharing");
                arc
            }
        };
        Self {
            inner,
            entries,
            entries_write,
            jobs,
            models,
        }
    }

    #[must_use]
    pub(crate) fn with_hf_cache(
        self,
        hf_cache: PathBuf,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        self.map_inner(|inner| inner.with_hf_cache(hf_cache, var))
    }

    #[must_use]
    pub(crate) fn with_default_hf_cache(
        self,
        default: PathBuf,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        self.map_inner(|inner| inner.with_default_hf_cache(default, var))
    }

    #[must_use]
    pub(crate) fn with_embedding_model(self, embedding_model: Option<&str>) -> Self {
        self.map_inner(|inner| inner.with_embedding_model(embedding_model))
    }

    #[must_use]
    pub(crate) fn with_other_apps(self, apps: self::disk::others::OtherApps) -> Self {
        self.map_inner(|inner| inner.with_other_apps(apps))
    }

    #[must_use]
    pub(crate) fn with_scan_dirs(self, dirs: Vec<self::disk::scan::ScanDir>) -> Self {
        self.map_inner(|inner| inner.with_scan_dirs(dirs))
    }

    #[must_use]
    pub(crate) fn with_jobs(self, jobs: Jobs) -> Self {
        *self.jobs.lock().unwrap_or_else(PoisonError::into_inner) = Some(jobs);
        self
    }

    #[must_use]
    pub(crate) fn with_folders(self, folders: self::browse::Folders) -> Self {
        self.map_inner(|inner| inner.with_folders(folders))
    }

    #[must_use]
    pub(crate) fn with_caches(self, setup: self::caches::Setup) -> Self {
        self.map_inner(|inner| inner.with_caches(setup))
    }

    #[cfg(debug_assertions)]
    #[must_use]
    pub(crate) fn with_recorded_reveals(self, path: PathBuf) -> Self {
        self.map_inner(|inner| inner.with_recorded_reveals(path))
    }

    pub(crate) fn local_models(&self) -> Arc<Vec<LocalModel>> {
        Arc::clone(&self.entries.read().unwrap_or_else(PoisonError::into_inner))
    }

    pub(crate) fn set_local_models(&self, mut entries: Vec<LocalModel>) {
        let _guard = self
            .entries_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let configured: Vec<ConfiguredModel> = {
            let mut list = self.entries.write().unwrap_or_else(PoisonError::into_inner);
            let helper = list
                .iter()
                .find(|entry| self.models.helper_layers(&entry.name).is_some())
                .filter(|helper| !entries.iter().any(|entry| entry.name == helper.name))
                .cloned();
            entries.extend(helper);
            let configured: Vec<ConfiguredModel> = entries.iter().map(to_configured).collect();
            *list = Arc::new(entries);
            configured
        };
        self.inner.set_local_models(configured);
    }

    pub(crate) fn remove_helper(&self, name: &str) {
        let _guard = self
            .entries_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        {
            let mut list = self.entries.write().unwrap_or_else(PoisonError::into_inner);
            let kept: Vec<LocalModel> = list
                .iter()
                .filter(|entry| entry.name != name)
                .cloned()
                .collect();
            *list = Arc::new(kept);
        }
        self.inner.remove_helper(name);
    }

    pub(crate) fn add_helper(&self, helper: LocalModel) {
        let _guard = self
            .entries_write
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let configured = {
            let mut list = self.entries.write().unwrap_or_else(PoisonError::into_inner);
            if list.iter().any(|entry| entry.name == helper.name) {
                return;
            }
            let configured = to_configured(&helper);
            let mut updated = list.as_ref().clone();
            updated.push(helper);
            *list = Arc::new(updated);
            configured
        };
        self.inner.add_helper(configured);
    }

    pub(crate) fn update_now(&self) {
        self.inner.update_now();
    }

    #[cfg(test)]
    pub(crate) fn last_names(&self) -> Vec<String> {
        self.inner.last_names()
    }

    pub(crate) fn order(&self) -> Vec<String> {
        self.inner.order()
    }

    pub(crate) fn aliases(&self) -> Arc<Vec<Alias>> {
        self.inner.aliases()
    }

    pub(crate) fn set_aliases(&self, aliases: Vec<Alias>) {
        self.inner.set_aliases(aliases);
    }

    pub(crate) fn alias_model(&self, given: &str) -> Option<String> {
        self.inner.alias_model(given)
    }

    pub(crate) fn keyed(&self) -> Vec<self::names::Keyed> {
        self.inner.keyed()
    }

    pub(crate) fn shown(&self, name: &str, paths: bool) -> String {
        self.inner.shown(name, paths)
    }

    pub(crate) fn scan_dirs(&self) -> Arc<Vec<self::disk::scan::ScanDir>> {
        self.inner.scan_dirs()
    }

    pub(crate) fn set_file_scan_dirs(&self, file: Vec<self::disk::scan::ScanDir>) -> bool {
        self.inner.set_file_scan_dirs(file)
    }

    pub(crate) async fn follow_scan_change(self: Arc<Self>) {
        let changes = self.models.changes();
        let models = self.models.clone();
        Arc::clone(&self.inner)
            .follow_scan_change(changes, move || models.is_stopping())
            .await;
    }

    pub(crate) async fn rows(self: Arc<Self>, paths: bool) -> Result<Vec<Row>, String> {
        Arc::clone(&self.inner)
            .rows(paths)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn details(self: Arc<Self>, given: String) -> Result<Option<Details>, String> {
        Arc::clone(&self.inner)
            .details(given)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn chat_template(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<String>, String> {
        Arc::clone(&self.inner)
            .chat_template(given)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn control_source(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Option<self::gguf::Source>, String> {
        Arc::clone(&self.inner)
            .control_source(given)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn suggested_folders(self: Arc<Self>) -> Result<Vec<PathBuf>, String> {
        Arc::clone(&self.inner)
            .suggested_folders()
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn browse(
        self: Arc<Self>,
        asked: String,
        show_hidden: bool,
    ) -> Result<self::browse::Listing, self::browse::Refusal> {
        Arc::clone(&self.inner)
            .browse(asked, show_hidden)
            .await
            .map_err(|error| match error {
                gateway_library::LibraryError::Browse(refusal) => refusal,
                other => self::browse::Refusal::Task(other.to_string()),
            })
    }

    pub(crate) async fn cache_sizes(
        self: Arc<Self>,
        refresh: bool,
    ) -> Result<self::caches::Sizes, String> {
        Arc::clone(&self.inner)
            .cache_sizes(refresh)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn cache_entries(
        self: Arc<Self>,
        key: String,
    ) -> Result<Option<(Vec<self::caches::Entry>, bool)>, String> {
        Arc::clone(&self.inner)
            .cache_entries(key)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn clear_caches<H: Send + 'static>(
        self: Arc<Self>,
        keys: Vec<String>,
        holds: H,
    ) -> Result<Vec<gateway_library::ClearResult>, String> {
        Arc::clone(&self.inner)
            .clear_caches(keys, holds)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn removal(
        self: Arc<Self>,
        given: &str,
    ) -> Result<Result<gateway_library::RemovalPlan, self::remove::Refusal>, String> {
        match Arc::clone(&self.inner).removal(given).await {
            Ok(plan) => Ok(Ok(plan)),
            Err(gateway_library::LibraryError::RemoveRefused(refusal)) => Ok(Err(refusal)),
            Err(other) => Err(other.to_string()),
        }
    }

    pub(crate) async fn remove<H: Send + 'static>(
        self: Arc<Self>,
        name: String,
        holds: H,
    ) -> Result<u64, self::remove::Failure> {
        Arc::clone(&self.inner)
            .remove(name, holds)
            .await
            .map_err(|error| match error {
                gateway_library::LibraryError::Remove(failure) => failure,
                other => self::remove::Failure::Task(other.to_string()),
            })
    }

    pub(crate) async fn preview(
        self: Arc<Self>,
        repo: String,
        version: Option<String>,
    ) -> Result<u64, String> {
        Arc::clone(&self.inner)
            .preview(repo, version)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn model_path(
        self: Arc<Self>,
        model: String,
    ) -> Result<gateway_library::ModelPlace, self::reveal::Blocked> {
        Arc::clone(&self.inner)
            .model_path(model)
            .await
            .map_err(|error| match error {
                gateway_library::LibraryError::Reveal(blocked) => blocked,
                other => self::reveal::Blocked::Task(other.to_string()),
            })
    }

    pub(crate) async fn reveal(
        self: Arc<Self>,
        asked: self::reveal::Asked,
    ) -> Result<PathBuf, self::reveal::Blocked> {
        Arc::clone(&self.inner)
            .reveal(asked)
            .await
            .map_err(|error| match error {
                gateway_library::LibraryError::Reveal(blocked) => blocked,
                other => self::reveal::Blocked::Task(other.to_string()),
            })
    }

    pub(crate) async fn scan_folders(
        self: Arc<Self>,
        paths: bool,
    ) -> Vec<self::disk::scan::Folder> {
        Arc::clone(&self.inner).scan_folders(paths).await
    }

    pub(crate) async fn on_disk(
        self: Arc<Self>,
        name: &str,
    ) -> Result<Option<self::target::OnDisk>, String> {
        Arc::clone(&self.inner)
            .on_disk(name)
            .await
            .map_err(|error| error.to_string())
    }

    pub(crate) async fn target(
        self: Arc<Self>,
        given: Option<&str>,
    ) -> Result<self::target::Named, String> {
        let resolved = Arc::clone(&self.inner)
            .target(given)
            .await
            .map_err(|error| error.to_string())?;
        Ok(match resolved {
            ResolvedTarget::NotFound => self::target::Named::NotFound,
            ResolvedTarget::NotOne => self::target::Named::NotOne,
            ResolvedTarget::QuantMissing(missing) => self::target::Named::QuantMissing(missing),
            ResolvedTarget::Model(target) => {
                let entries = self.local_models();
                let model = if target.from_config {
                    let Some(found) = entries
                        .iter()
                        .find(|entry| entry.name == target.name)
                        .cloned()
                    else {
                        return Ok(self::target::Named::NotFound);
                    };
                    found
                } else {
                    from_configured(&target.model)
                };
                self::target::Named::Model(Box::new(self::target::Target {
                    name: target.name,
                    model,
                    source: target.source,
                    file: target.file,
                    projector: target.projector,
                    own_limit: target.own_limit,
                    quant: target.quant,
                }))
            }
        })
    }

    pub(crate) async fn validate_facts(
        self: &Arc<Self>,
        target: &self::target::Target,
        template: bool,
    ) -> Checked {
        let inner_target = gateway_library::Target {
            name: target.name.clone(),
            model: to_configured(&target.model),
            from_config: true,
            source: target.source.clone(),
            file: target.file.clone(),
            projector: target.projector.clone(),
            own_limit: target.own_limit,
            quant: target.quant.clone(),
        };
        self.inner.validate_facts(&inner_target, template).await
    }
}
