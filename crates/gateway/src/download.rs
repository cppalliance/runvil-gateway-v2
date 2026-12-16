//! Start-up profile model downloads and load-time file resolution glue,
//! delegating Hub communication, repo listing, version picking, and resumable
//! file/link transfers to [`gateway_hf`].

pub(crate) mod sheet;

use crate::llama::install::percent;
use crate::llama::load::Loader;
use crate::llama::loads::Loads;
use crate::llama::models::State;
use crate::settings::LocalModel;
use gateway_hf::{
    Advice, HfError, HfSource, Hub, OwnToken, Pinned, Wanted, check_pinned_path, ensure_pinned,
    fetch_file, has_counted_copy, inside, is_link, link_file_name, list_repo, parse_source,
    remove_download_mark, version_files, write_download_record,
};
use gateway_platform::Task;
use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Sentinel error text returned when a download or load is cancelled before
/// placement.
pub(crate) const CANCELLED: &str = "the load was cancelled";

/// S-17.7's refusal of a load whose token Hugging Face refused while the
/// read without it failed too; also the reason the model is `failed` with.
pub(crate) const TOKEN_REJECTED: &str = "Hugging Face rejected the saved token (HTTP 401); it may be expired or revoked. Update or clear it in Settings, then try again.";

/// What the start-up downloads and loads need.
#[derive(Debug)]
pub(crate) struct StartUp {
    pub(crate) models_dir: PathBuf,
    pub(crate) hf_base_url: String,
    pub(crate) token: OwnToken,
    pub(crate) local_models: Vec<LocalModel>,
    pub(crate) profile_models: Vec<String>,
    pub(crate) loader: Arc<Loader>,
    pub(crate) loads: Arc<Loads>,
}

/// What a load's download brings.
#[derive(Debug, Clone, Copy)]
pub(crate) enum What<'a> {
    /// A Hugging Face model's version, `org/repo:QUANT`.
    Hub(&'a str),
    /// The file of an `https` link with its SHA-256 pin.
    Link { link: &'a str, pin: &'a str },
}

impl What<'_> {
    pub(crate) fn shown(&self, name: &str) -> String {
        match self {
            Self::Hub(_) => name.to_owned(),
            Self::Link { link, .. } => link_file_name(link),
        }
    }
}

/// Progress text while `name` downloads (`done` of `total` bytes).
pub(crate) fn progress_text(name: &str, done: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 && done < total => {
            format!("Downloading {name} {}%", percent(done, total))
        }
        _ => format!("Downloading {name}"),
    }
}

/// Whether `source` names a local path or URL link rather than a Hugging Face
/// `org/repo:QUANT` model.
pub(crate) fn is_path_or_link(source: &str) -> bool {
    let bytes = source.as_bytes();
    is_link(source)
        || source.starts_with(['/', '\\'])
        || (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && matches!(bytes.get(2), Some(b'\\' | b'/')))
        || source.to_ascii_lowercase().ends_with(".gguf")
}

/// Start-up step 8: downloads and loads each profile model in order.
pub(crate) fn start_up_models(start: &StartUp, program: &Result<PathBuf, String>) {
    let loader = &start.loader;
    let mut seen: Vec<&str> = Vec::new();
    for name in &start.profile_models {
        if loader.models.is_stopping() {
            return;
        }
        if seen.contains(&name.as_str()) {
            tracing::warn!(
                "model \"{name}\": the profile names it more than once; it is loaded once"
            );
            continue;
        }
        seen.push(name);
        let Some(model) = start.local_models.iter().find(|model| &model.name == name) else {
            tracing::error!("model \"{name}\": the profile names no [[local_model]] of that name");
            continue;
        };
        let model = &loader.models.in_effect(name, model.clone());
        let program = match program {
            Ok(program) => program,
            Err(reason) => {
                loader.fail(name, &format!("model \"{name}\": {reason}"));
                continue;
            }
        };
        if let Err(refused) = crate::llama::loads::before_load(model) {
            tracing::error!("{refused}");
            loader.models.not_waiting(name);
            continue;
        }
        let link_spec = is_link(&model.source).then(|| {
            (
                model.source.as_str(),
                model.sha256.as_deref().unwrap_or_default(),
            )
        });
        let on_disk = link_spec.is_none() && is_path_or_link(&model.source);
        let first = if on_disk {
            State::Loading
        } else {
            State::Downloading
        };
        // Checked and begun at once, under the load routes' lock: a load
        // route may have loaded it, or begun loading it, before its turn,
        //   and none begins while files are removed.
        if !start.loads.begin_start_up(name, first) {
            continue;
        }
        let token = start.token.get();
        let place = Place {
            models_dir: &start.models_dir,
            hf_base_url: &start.hf_base_url,
            token: token.as_deref(),
            advice: Advice::Settings,
        };
        let (file, earlier) = if on_disk {
            let file = PathBuf::from(&model.source);
            let stop = || loader.models.is_cancelled(name);
            match model
                .sha256
                .as_deref()
                .map(|pin| check_pinned_path(&file, &model.source, pin, &stop))
            {
                Some(Err(err)) if err.is_cancelled() => {
                    loader.models.cancelled(name, false);
                    continue;
                }
                Some(Err(err)) => {
                    loader.fail(name, &format!("model \"{name}\": {err}"));
                    continue;
                }
                Some(Ok(())) | None => (file, None),
            }
        } else if let Some((link, pin)) = link_spec {
            match for_load(&place, loader, name, What::Link { link, pin }) {
                Ok((file, task)) => (file, Some(task)),
                Err(_) => continue,
            }
        } else if let Some(reason) = loader.jobs.refuses_load(&start.models_dir, &model.source) {
            loader.fail(name, &format!("model \"{name}\": {reason}"));
            continue;
        } else {
            match for_load(&place, loader, name, What::Hub(&model.source)) {
                Ok((file, task)) => (file, Some(task)),
                Err(_) => continue,
            }
        };
        loader.load(program, model, &file, (None, None, None), earlier);
    }
}

/// Where a load's files come from; `Debug` hides the token.
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) models_dir: &'a Path,
    pub(crate) hf_base_url: &'a str,
    pub(crate) token: Option<&'a str>,
    pub(crate) advice: Advice,
}

impl fmt::Debug for Place<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Place")
            .field("models_dir", &self.models_dir)
            .field("hf_base_url", &self.hf_base_url)
            .field("token", &self.token.map(|_| "<hidden>"))
            .field("advice", &self.advice)
            .finish()
    }
}

/// Ensures `what`'s files are present on disk on a dedicated runtime and
/// returns `(model_file_path, progress_task)`. Ownership of `Task` is handed
/// directly to `loader.load(...)` so the `/admin/status` progress summary
/// never flickers idle in the gap between download completion and
/// `llama-server` startup.
pub(crate) fn for_load(
    place: &Place<'_>,
    loader: &Loader,
    name: &str,
    what: What<'_>,
) -> Result<(PathBuf, Task), String> {
    let task = loader
        .progress
        .begin(progress_text(&what.shown(name), 0, None));
    let (fetched, read_without, failed_too) = in_runtime(place, loader, &task, name, what);
    let fetched = match (fetched, failed_too, what) {
        (Err(reason), true, What::Hub(source)) if reason != CANCELLED => {
            tracing::warn!("Load of {source} failed: Hugging Face rejected the token");
            Err(TOKEN_REJECTED.to_owned())
        }
        (fetched, _, _) => fetched,
    };
    match &fetched {
        Ok(file) => {
            if read_without {
                loader.models.read_without_token(name);
            }
            tracing::info!("model \"{name}\": its file is ready at {}", file.display());
        }
        Err(reason) if reason == CANCELLED => {
            loader.models.cancelled(name, false);
        }
        Err(reason) => {
            loader.fail(name, &format!("model \"{name}\": {reason}"));
        }
    }
    fetched.map(|file| (file, task))
}

enum Fetching {
    Hub(HfSource),
    Link(Pinned),
}

fn in_runtime(
    place: &Place<'_>,
    loader: &Loader,
    task: &Task,
    name: &str,
    what: What<'_>,
) -> (Result<PathBuf, String>, bool, bool) {
    let hub = match Hub::new(place.hf_base_url, place.token).map(|hub| hub.advising(place.advice)) {
        Ok(hub) if matches!(what, What::Hub(_)) => hub.retrying_for_load(),
        Ok(hub) => hub,
        Err(error) => return (Err(error.to_string()), false, false),
    };
    let fetched = fetch_in_runtime(&hub, (place, loader, task), name, what);
    (fetched, hub.token_read_without(), hub.token_failed_too())
}

fn fetch_in_runtime(
    hub: &Hub,
    (place, loader, task): (&Place<'_>, &Loader, &Task),
    name: &str,
    what: What<'_>,
) -> Result<PathBuf, String> {
    let wanted = match what {
        What::Hub(source) => Fetching::Hub(parse_source(source).map_err(|e| e.to_string())?),
        What::Link { link, pin } => {
            Fetching::Link(Pinned::parse(link, pin).map_err(|e| e.to_string())?)
        }
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the download's async runtime ({error})"))?;
    let shown = what.shown(name);
    let mut on_progress = |done: u64, total: u64| {
        loader.models.download_progress(name, done, total);
        task.say(progress_text(&shown, done, Some(total)));
    };
    let mut changes = loader.models.changes();
    runtime.block_on(async {
        let cancelled = async {
            while !loader.models.is_cancelled(name) {
                if changes.changed().await.is_err() {
                    std::future::pending::<()>().await;
                }
            }
        };
        let fetched = async {
            match &wanted {
                Fetching::Hub(source) => {
                    ensure_files(hub, place.models_dir, source, &mut on_progress)
                        .await
                        .map_err(|e| map_download_error(&e))
                }
                Fetching::Link(pinned) => {
                    let stop = || loader.models.is_cancelled(name);
                    ensure_pinned(hub, place.models_dir, pinned, &mut on_progress, &stop)
                        .await
                        .map_err(|e| map_download_error(&e))
                }
            }
        };
        tokio::select! {
            fetched = fetched => fetched,
            () = cancelled => Err(CANCELLED.to_owned()),
        }
    })
}

fn map_download_error(error: &HfError) -> String {
    if error.is_cancelled() {
        CANCELLED.to_owned()
    } else {
        error.to_string()
    }
}

pub(crate) async fn ensure_files(
    hub: &Hub,
    models_dir: &Path,
    source: &HfSource,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, HfError> {
    let repo = source.repo_name();
    let files = list_repo(hub, source.org(), source.repo()).await?;
    let version = version_files(&files, source.quant())?;
    let repo_dir = models_dir.join(source.org()).join(source.repo());
    let total: u64 = version.iter().map(|file| file.size).sum();
    let mut done = 0;
    progress(done, total);
    for file in &version {
        let target = inside(&repo_dir, &file.path);
        if !has_counted_copy(&repo_dir, file) {
            if let Some(folder) = target.parent() {
                fs::create_dir_all(folder).map_err(|error| HfError::DownloadFailed {
                    message: format!("saving {}: {error}", folder.display()),
                })?;
            }
            let wanted = Wanted {
                repo: &repo,
                file,
                target: &target,
            };
            fetch_file(
                hub,
                wanted,
                &mut |have| progress(done + have, total),
                &|| true,
            )
            .await?;
        }
        done += file.size;
        progress(done, total);
    }
    write_download_record(&repo_dir, source.quant(), &version, None);
    remove_download_mark(&repo_dir, source.quant());
    version
        .first()
        .map(|file| inside(&repo_dir, &file.path))
        .ok_or_else(|| HfError::VersionPick {
            message: format!("{repo} has no file for quant \"{}\"", source.quant()),
        })
}

#[cfg(test)]
#[path = "download-tests.rs"]
mod tests;
