//! Downloading the start-up profile's Hugging Face models (S-1.2, S-18),
//! then handing each model's file to its load ([`crate::llama::load`]).
//!
//! Once the llama.cpp start-up work has ended (S-1.1 steps 6 and 7), the
//! same background thread takes each local model the profile names, in
//! order. A model whose `source` is `org/repo:QUANT` first has its files
//! made sure of (S-18.2 steps 1 to 3): the repo's file list is read
//! ([`list`], S-17.3), the version's files picked ([`pick`], S-17.16),
//! files with a counted copy in the models folder kept ([`record`],
//! S-17.18), and the others fetched one after another ([`fetch`], S-18.3
//! to S-18.5) into `<models>/<org>/<repo>/<path>` (S-18.1). Then the
//! download record is written (S-18.6) and any download mark of the
//! version removed (`mark`, S-18.29). Talking to Hugging Face is
//! [`hub`] (S-17.4). A load whose repo the download manager is writing
//! fails before fetching anything ([`crate::downloads`], S-18.21); the
//! download manager reuses these parts for its own jobs.
//!
//! While that runs, the model is `downloading` (S-10.1), listed in
//! `loading_models` of `GET /admin/status` (S-10.24), and the progress
//! summary is busy with `Downloading <name>`, or `Downloading <name> <p>%`
//! while the total is known and below done (S-18.35). The load uses the
//! Gateway's own token, `[hf] token`, else `HF_TOKEN` (S-18.13). When no
//! model server program was found, the model's load fails at once with the
//! reason and nothing is downloaded (S-1.4). Once its file is ready (the
//! log line `model "<name>": its file is ready at <path>`), its model server
//! is started. A model whose `source` is a GGUF file on this computer is
//! started from that file without a download, checked first against its
//! `sha256` pin when it has one; an `https` link with a pin has its file
//! made sure of ([`link`], S-18.37), the progress text naming that file. A
//! model a load route has loaded or begun loading before its
//! turn is left as it is. The load route's own downloads use [`for_load`]
//! too (S-10.5), and an unload cancels either (S-10.9). Models are kept in
//! the models folder (`[local] model_storage_dir`, S-2.16); the Hugging Face
//! cache is never read or written.

pub(crate) mod fetch;
pub(crate) mod hub;
pub(crate) mod label;
pub(crate) mod link;
pub(crate) mod list;
pub(crate) mod pick;
pub(crate) mod record;
pub(crate) mod sheet;

use self::hub::Hub;
use self::hub::Noted;
use self::hub::Retry;
use self::pick::HfSource;
use crate::llama::install::percent;
use crate::llama::load::Loader;
use crate::llama::loads::Loads;
use crate::llama::models::State;
use crate::settings::LocalModel;
use gateway_platform::Task;
use std::fmt;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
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
    /// The models folder.
    pub(crate) models_dir: PathBuf,
    /// `[hf] base_url`.
    pub(crate) hf_base_url: String,
    /// The Gateway's own Hugging Face token (S-18.13), read for each model
    /// so a token applied while it waits is used (S-2.25).
    pub(crate) token: crate::hf::OwnToken,
    /// The `[[local_model]]` entries.
    pub(crate) local_models: Vec<LocalModel>,
    /// The profile's `models`, in order.
    pub(crate) profile_models: Vec<String>,
    /// Starts the model servers, and holds the models' states and the
    /// progress summary.
    pub(crate) loader: Arc<Loader>,
    /// The loads, whose lock every load begins under (S-10.11, S-19.24).
    pub(crate) loads: Arc<Loads>,
}

/// What a load's download brings.
#[derive(Debug, Clone, Copy)]
pub(crate) enum What<'a> {
    /// A Hugging Face model's version, `org/repo:QUANT` (S-18.2).
    Hub(&'a str),
    /// The file of an `https` link with its pin (S-18.37).
    Link(self::link::Pinned<'a>),
}

impl What<'_> {
    /// The name the progress text gives the download of the model `name`
    /// (S-18.35).
    pub(crate) fn shown(&self, name: &str) -> String {
        match self {
            Self::Hub(_) => name.to_owned(),
            Self::Link(pinned) => self::link::file_name(pinned.link),
        }
    }
}

/// The progress text while `name` downloads: `done` of `total` bytes, the
/// total unknown while `None` (S-18.35).
pub(crate) fn progress_text(name: &str, done: u64, total: Option<u64>) -> String {
    match total {
        Some(total) if total > 0 && done < total => {
            format!("Downloading {name} {}%", percent(done, total))
        }
        _ => format!("Downloading {name}"),
    }
}

/// Whether `source` names a file on this computer or a link rather than a
/// Hugging Face model: a link, a location (S-9.8) or a `.gguf` file.
pub(crate) fn is_path_or_link(source: &str) -> bool {
    let bytes = source.as_bytes();
    self::link::is_link(source)
        || source.starts_with(['/', '\\'])
        || (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && matches!(bytes.get(2), Some(b'\\' | b'/')))
        || source.to_ascii_lowercase().ends_with(".gguf")
}

/// Start-up step 8 (S-1.1, S-1.2): loads each profile model, one at a time,
/// in order: a Hugging Face model's files are made sure of first, then its
/// model server is started. `program` is the model server program, or why
/// there is none.
pub(crate) fn start_up_models(start: &StartUp, program: &Result<PathBuf, String>) {
    let loader = &start.loader;
    let mut seen: Vec<&str> = Vec::new();
    for name in &start.profile_models {
        if loader.models.is_stopping() {
            return;
        }
        // A profile naming a model twice, or naming no [[local_model]] of
        // that name, is refused when the settings are read (S-2.4, S-2.5,
        // OVERNIGHT-DECISIONS.md 96), and its speech models are left out
        // of `profile_models` (S-23.3); these two checks stay as guards.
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
        // With what a load route call left behind meanwhile (S-10.6).
        let model = &loader.models.in_effect(name, model.clone());
        let program = match program {
            Ok(program) => program,
            Err(reason) => {
                loader.fail(name, &format!("model \"{name}\": {reason}"));
                continue;
            }
        };
        // A template that cannot be used refuses only this model's load,
        // its state unchanged (S-11.21).
        if let Err(refused) = crate::llama::template_check::before_load(model) {
            tracing::error!("{refused}");
            loader.models.not_waiting(name);
            continue;
        }
        let pinned = self::link::is_link(&model.source).then(|| self::link::Pinned {
            link: &model.source,
            pin: model.sha256.as_deref().unwrap_or_default(),
        });
        let on_disk = pinned.is_none() && is_path_or_link(&model.source);
        let first = if on_disk {
            State::Loading
        } else {
            State::Downloading
        };
        // Checked and begun at once, under the load routes' lock: a load
        // route may have loaded it, or begun loading it, before its turn
        // (S-10.4, S-10.5), and none begins while files are removed
        // (S-19.24).
        if !start.loads.begin_start_up(name, first) {
            continue;
        }
        // The token now: one an apply saved is used from this model on.
        let token = start.token.get();
        let place = Place {
            models_dir: &start.models_dir,
            hf_base_url: &start.hf_base_url,
            token: token.as_deref(),
            advice: self::list::Advice::Settings,
        };
        let (file, earlier) = if on_disk {
            let file = PathBuf::from(&model.source);
            // A file with a pin is checked before each load (S-18.37); an
            // unload stops the check (S-18.2).
            let stop = || loader.models.is_cancelled(name);
            match model
                .sha256
                .as_deref()
                .map(|pin| self::link::check_path(&file, &model.source, pin, &stop))
            {
                Some(Err(reason)) if reason == CANCELLED => {
                    loader.models.cancelled(name, false);
                    continue;
                }
                Some(Err(reason)) => {
                    loader.fail(name, &format!("model \"{name}\": {reason}"));
                    continue;
                }
                Some(Ok(())) | None => (file, None),
            }
        } else if let Some(pinned) = pinned {
            match for_load(&place, loader, name, What::Link(pinned)) {
                Ok((file, task)) => (file, Some(task)),
                Err(_) => continue,
            }
        } else if let Some(reason) = loader.jobs.refuses_load(&start.models_dir, &model.source) {
            // A version the download manager writes (S-18.21).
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

/// Where a load's files come from. Its `Debug` never shows the token
/// (S-3.15).
#[derive(Clone, Copy)]
pub(crate) struct Place<'a> {
    /// The models folder.
    pub(crate) models_dir: &'a Path,
    /// `[hf] base_url`.
    pub(crate) hf_base_url: &'a str,
    /// The Hugging Face token the download uses (S-18.13), if any.
    pub(crate) token: Option<&'a str>,
    /// The advice ending a refusal of access: the header's when the token
    /// is the caller's own (S-18.4).
    pub(crate) advice: self::list::Advice,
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

/// Makes sure of `what`'s files for the model `name`, `downloading`, on a
/// runtime of its own, with the progress text of S-18.35 (naming a pinned
/// link's file); the first model file. An unload cancels it (S-10.9): the
/// model is then `unloaded` and the partial file kept (S-18.4). A failure
/// leaves the model `failed` with the reason; either way the reason is
/// given back. With the file comes the download's progress entry, which
/// the load that follows drops once its own begins, so the summary is never
/// idle between them (S-10.23).
pub(crate) fn for_load(
    place: &Place<'_>,
    loader: &Loader,
    name: &str,
    what: What<'_>,
) -> Result<(PathBuf, Task), String> {
    // Its text ends with the download, however it ends (S-10.23).
    let task = loader
        .progress
        .begin(progress_text(&what.shown(name), 0, None));
    let (fetched, noted) = in_runtime(place, loader, &task, name, what);
    let fetched = match (fetched, noted, what) {
        (Err(reason), Noted::FailedToo, What::Hub(source)) if reason != CANCELLED => {
            // S-17.7: the load failed on Hugging Face's 401 after "failed
            // too"; nothing more was downloaded.
            tracing::warn!("Load of {source} failed: Hugging Face rejected the token");
            Err(TOKEN_REJECTED.to_owned())
        }
        (fetched, _, _) => fetched,
    };
    match &fetched {
        Ok(file) => {
            if noted == Noted::ReadWithout {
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

/// What [`in_runtime`] fetches, once read.
enum Fetching<'a> {
    /// A Hugging Face model's version.
    Hub(HfSource),
    /// A pinned link's file, and the address it is fetched from.
    Link(self::link::Pinned<'a>, self::link::Address),
}

/// [`for_load`]'s download, on a runtime of its own, unless an unload
/// cancels it first; with what the record of a refused token notes (a
/// Hugging Face model's reads only, S-17.6).
fn in_runtime(
    place: &Place<'_>,
    loader: &Loader,
    task: &Task,
    name: &str,
    what: What<'_>,
) -> (Result<PathBuf, String>, Noted) {
    let hub = match Hub::new(place.hf_base_url, place.token).map(|hub| hub.advising(place.advice)) {
        Ok(hub) if matches!(what, What::Hub(_)) => hub.retrying(Retry::Load),
        Ok(hub) => hub,
        Err(reason) => return (Err(reason), Noted::Nothing),
    };
    let fetched = fetch_in_runtime(&hub, (place, loader, task), name, what);
    (fetched, hub.noted())
}

/// [`in_runtime`]'s work through `hub`.
fn fetch_in_runtime(
    hub: &Hub,
    (place, loader, task): (&Place<'_>, &Loader, &Task),
    name: &str,
    what: What<'_>,
) -> Result<PathBuf, String> {
    let wanted = match what {
        What::Hub(source) => Fetching::Hub(self::pick::parse_source(source)?),
        What::Link(pinned) => Fetching::Link(pinned, self::link::fetch_address(pinned.link)?),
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
                    ensure_files(hub, place.models_dir, source, &mut on_progress).await
                }
                Fetching::Link(pinned, address) => {
                    let stop = || loader.models.is_cancelled(name);
                    self::link::ensure(
                        hub,
                        place.models_dir,
                        *pinned,
                        address,
                        &mut on_progress,
                        &stop,
                    )
                    .await
                }
            }
        };
        tokio::select! {
            fetched = fetched => fetched,
            () = cancelled => Err(CANCELLED.to_owned()),
        }
    })
}

/// Makes sure every file of `source`'s version is in `models_dir` (S-18.2
/// steps 1 to 3, then the record of step 4), telling `progress` the bytes
/// on the computer and the total. Returns the first model file.
pub(crate) async fn ensure_files(
    hub: &Hub,
    models_dir: &Path,
    source: &HfSource,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let repo = source.repo_name();
    let files = self::list::list(hub, &source.org, &source.repo)
        .await
        .map_err(|error| error.text(&repo, hub.advice()))?;
    let version = self::pick::version_files(&files, &source.quant)?;
    let repo_dir = models_dir.join(&source.org).join(&source.repo);
    let total: u64 = version.iter().map(|file| file.size).sum();
    let mut done = 0;
    progress(done, total);
    for file in &version {
        let target = self::record::inside(&repo_dir, &file.path);
        if !self::record::has_counted_copy(&repo_dir, file) {
            if let Some(folder) = target.parent() {
                fs::create_dir_all(folder)
                    .map_err(|error| format!("saving {}: {error}", folder.display()))?;
            }
            let wanted = self::fetch::Wanted {
                repo: &repo,
                file,
                target: &target,
            };
            self::fetch::fetch(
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
    self::record::write(&repo_dir, &source.quant, &version, None);
    // Every file of the version is present (S-18.29).
    self::record::remove(&repo_dir, &source.quant);
    version
        .first()
        .map(|file| self::record::inside(&repo_dir, &file.path))
        .ok_or_else(|| format!("{repo} has no file for quant \"{}\"", source.quant))
}

#[cfg(test)]
#[path = "download-tests.rs"]
mod tests;
