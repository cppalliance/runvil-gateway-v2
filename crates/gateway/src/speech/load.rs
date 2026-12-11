//! The speech load (S-23.5, C-2.3, S-1.2): once the Gateway is answering,
//! when the profile chosen at start names speech models, a job of its own
//! gets the speech files ([`super::files`], S-23.4) and starts the speech
//! engine, beside the start-up local models. It runs once per start and is
//! never retried: a failure is logged at error level naming its step, and
//! speech stays unavailable until the next start. While it runs, the
//! progress summary is busy with it (C-7.4).
//!
//! The job runs on a thread of its own, its downloads on a runtime of that
//! thread (as a load's downloads do), so the Gateway's one runtime thread
//! never waits for a file's check or the engine's start; a thread rather
//! than `spawn_blocking`, so a speech engine that never finishes starting
//! can never hold up the exit. The stop ([`Speech::stop`], S-1.24) cancels
//! the downloads at their next chunk (their `.part` files stay, so the next
//! start resumes them) and ends the engine within its limit.
//!
//! In a test build started with the stand-in switch
//! ([`super::stand_in`]), the stand-in pins are checked and the stand-in
//! engine runs instead of the downloaded library.

use crate::download::hub::Hub;
use crate::download::progress_text;
use crate::hf::OwnToken;
use crate::progress::Kind;
use crate::progress::Progress;
use crate::progress::Task;
use crate::settings::Backend;
use crate::settings::Role;
use crate::settings::SpeechModel;
use crate::settings::Stt;
use crate::speech::Speech;
use crate::speech::backend::WhisperConfig;
use crate::speech::backend::WhisperModelFactory;
use crate::speech::engine::EnginePolicy;
use crate::speech::files;
use crate::speech::files as choice;
use crate::speech::files::Build;
use crate::speech::files::VOICE_ACTIVITY_SHA256;
use crate::speech::runtime::Silero;
use crate::speech::runtime::SpeechRuntime;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;
/// What the speech load needs, from the settings read at start.
#[derive(Debug, Clone)]
pub(crate) struct Setup {
    /// The speech models the profile chosen at start names.
    pub(crate) models: Vec<SpeechModel>,
    /// `[stt]`.
    pub(crate) stt: Stt,
    /// `<cache_dir>/whisper.cpp`.
    pub(crate) whisper_dir: PathBuf,
    /// The models folder.
    pub(crate) models_dir: PathBuf,
    /// `[hf] base_url`.
    pub(crate) hf_base_url: String,
    /// The Gateway's own Hugging Face token, sent only to Hugging Face.
    pub(crate) token: OwnToken,
}

/// A step of the speech load, as its failure names it (S-23.5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// Making the speech folder and the download's means.
    Opening,
    /// The runtime build, its zip and the voice-activity model.
    Runtime,
    /// One speech model's file.
    Model(String),
    /// Starting the speech engine.
    Engine,
}

impl fmt::Display for Step {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Opening => f.write_str("opening the program's files"),
            Self::Runtime => f.write_str("getting the speech runtime"),
            Self::Model(name) => write!(f, "getting the speech model \"{name}\""),
            Self::Engine => f.write_str("loading the speech engine"),
        }
    }
}

/// A failed step and its reason.
type Failure = (Step, String);

/// The log line of a failed step (S-23.5).
fn failure_line(step: &Step, reason: &str) -> String {
    format!("speech failed to load while {step}: {reason}")
}

/// An engine failure's reason; for an explicit `cuda`, D-121's message.
fn cuda_message(backend: Backend, reason: String) -> String {
    if backend == Backend::Cuda {
        format!(
            "The CUDA build of the speech runtime could not start on this computer ({reason}). Set [stt] whisper_backend to \"auto\" or \"cpu\"."
        )
    } else {
        reason
    }
}

/// What the speech load gets, as its progress texts name it; the models
/// by the Profiles sketch's words for their roles.
const RUNTIME: &str = "the speech runtime";
const VOICE_ACTIVITY: &str = "the voice-activity model";
const FAST: &str = "the fast speech model";
const ACCURATE: &str = "the accurate speech model";

/// The progress text while the speech engine starts.
const STARTING: &str = "Starting the speech engine";

/// A speech model, as the progress text names it for its role.
fn model_shown(role: Role) -> &'static str {
    match role {
        Role::Interim => FAST,
        Role::Final => ACCURATE,
    }
}

/// The checked files the engine starts from.
#[derive(Debug)]
struct Files {
    /// The unpacked runtime's library.
    library: PathBuf,
    /// The voice-activity model.
    voice_activity: PathBuf,
    /// The interim model.
    interim: PathBuf,
    /// The final model, when the profile names one.
    final_model: Option<PathBuf>,
}

impl Speech {
    /// Starts the speech load once serving (S-23.5), when the profile
    /// chosen at start names speech models; `progress` is the summary it
    /// is busy in. Called once per start.
    pub(crate) fn start(self: &Arc<Self>, progress: &Progress) {
        let Some(setup) = self.setup.clone() else {
            return;
        };
        self.loading.store(true, Ordering::Release);
        let (speech, progress) = (Arc::clone(self), progress.clone());
        let spawned = std::thread::Builder::new()
            .name("speech-load".to_owned())
            .spawn(move || speech.load(&setup, &progress));
        if let Err(error) = spawned {
            let reason = format!("cannot start its thread ({error})");
            tracing::error!("{}", failure_line(&Step::Opening, &reason));
            self.loading.store(false, Ordering::Release);
        }
    }

    /// The stop's part for speech (S-1.24): the load's downloads are
    /// cancelled, then the published runtime ends its sessions and workers,
    /// waited for up to `limit`.
    pub(crate) async fn stop(self: &Arc<Self>, limit: Duration) {
        self.stopping.request();
        let speech = Arc::clone(self);
        let (done, ended) = tokio::sync::oneshot::channel();
        let spawned = std::thread::Builder::new()
            .name("speech-stop".to_owned())
            .spawn(move || {
                speech.runtime.shutdown();
                let _ = done.send(());
            });
        match spawned {
            Ok(_) if tokio::time::timeout(limit, ended).await.is_err() => tracing::warn!(
                "speech did not stop within {} seconds; it is left behind",
                limit.as_secs()
            ),
            Ok(_) => {}
            Err(error) => tracing::warn!("cannot stop speech ({error})"),
        }
    }

    /// Whether the stop has been asked for.
    fn stopping(&self) -> bool {
        *self.stopping.watch().borrow()
    }

    /// The job: the files, the engine, publication; its end logged.
    fn load(&self, setup: &Setup, progress: &Progress) {
        // The load's text, ended with it (S-10.23); the first step's text
        // is its first.
        let task = progress.begin(format!("Getting {RUNTIME}"));
        // In the command queue too, though it cannot be cancelled there
        // (S-18.36).
        let queued = progress
            .queue()
            .add(format!("Getting {RUNTIME}"), Kind::SpeechLoad, true);
        let outcome = self.steps(setup, &task);
        drop((task, queued));
        match outcome {
            Ok(Some(runtime)) => self.publish(runtime),
            Ok(None) => tracing::info!("the speech load was cancelled by the stop"),
            Err((step, reason)) => tracing::error!("{}", failure_line(&step, &reason)),
        }
        self.loading.store(false, Ordering::Release);
    }

    /// Publishes the started `runtime` and makes speech ready, unless a
    /// stop has come: then, or when the stop came meanwhile and found
    /// nothing to end, the runtime is ended here (S-1.24).
    fn publish(&self, runtime: SpeechRuntime) {
        let gpu = runtime.gpu();
        if self.runtime.publish(runtime) && !self.stopping() {
            self.finished(gpu);
            tracing::info!("speech is ready");
        }
        if self.stopping() {
            self.runtime.shutdown();
        }
    }

    /// Every step; `None` when the stop cancelled them.
    fn steps(&self, setup: &Setup, progress: &Task) -> Result<Option<SpeechRuntime>, Failure> {
        let opening = |reason: String| (Step::Opening, reason);
        std::fs::create_dir_all(&setup.whisper_dir)
            .map_err(|error| opening(format!("saving {}: {error}", setup.whisper_dir.display())))?;
        let hub = Hub::new(&setup.hf_base_url, setup.token.get().as_deref()).map_err(opening)?;
        let downloads = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| opening(format!("cannot start the download's runtime ({error})")))?;
        let tools = crate::system::hardware::Tools::from_env(|name| std::env::var_os(name));
        let build = choice::chosen(setup.stt.backend, &tools.nvidia)
            .map_err(|reason| (Step::Runtime, reason))?;
        let stand_in = crate::speech::stand_in::pins();
        let pins = stand_in
            .as_ref()
            .map_or((build.sha256, VOICE_ACTIVITY_SHA256), |pins| {
                (pins.runtime.as_str(), pins.voice_activity.as_str())
            });
        let fetched = downloads.block_on(async {
            tokio::select! {
                got = self.files(&hub, setup, (build, pins), progress) => Some(got),
                () = self.stopping.requested() => None,
            }
        });
        let Some(files) = fetched.transpose()? else {
            return Ok(None);
        };
        if self.stopping() {
            return Ok(None);
        }
        progress.say(STARTING);
        let engine = engine(setup, build, &files, stand_in.is_some(), progress)
            .map_err(|reason| (Step::Engine, cuda_message(setup.stt.backend, reason)))?;
        Ok(Some(engine))
    }

    /// The runtime, the voice-activity model and each speech model in turn
    /// (S-23.4), with their pins `(runtime, voice_activity)`.
    async fn files(
        &self,
        hub: &Hub,
        setup: &Setup,
        (build, (runtime_pin, voice_pin)): (&Build, (&str, &str)),
        progress: &Task,
    ) -> Result<Files, Failure> {
        let cancelled = || self.stopping();
        let library = files::runtime(
            hub,
            &setup.whisper_dir,
            (build, runtime_pin),
            &mut showing(progress, RUNTIME),
            &cancelled,
        )
        .await
        .map_err(|reason| (Step::Runtime, reason))?;
        let voice_activity = files::voice_activity(
            hub,
            &setup.models_dir,
            voice_pin,
            &mut showing(progress, VOICE_ACTIVITY),
            &cancelled,
        )
        .await
        .map_err(|reason| (Step::Runtime, reason))?;
        let (mut interim, mut final_model) = (None, None);
        for model in &setup.models {
            let shown = model_shown(model.role);
            let file = files::model(
                hub,
                &setup.models_dir,
                model,
                &mut showing(progress, shown),
                &cancelled,
            )
            .await
            .map_err(|reason| (Step::Model(model.name.clone()), reason))?;
            match model.role {
                Role::Interim => interim = Some(file),
                Role::Final => final_model = Some(file),
            }
        }
        // The settings refuse a profile with a final model and no interim one.
        let interim = interim.ok_or_else(|| {
            (
                Step::Engine,
                "the profile names no interim speech model".to_owned(),
            )
        })?;
        Ok(Files {
            library,
            voice_activity,
            interim,
            final_model,
        })
    }
}

/// Shows `what` in `progress` now, and returns what tells it the bytes on
/// the computer as they arrive.
fn showing<'a>(progress: &'a Task, what: &'a str) -> impl FnMut(u64, u64) + 'a {
    progress.say(format!("Getting {what}"));
    move |done, total| progress.say(progress_text(what, done, Some(total)))
}

/// Starts the speech engine from `files`: the stand-in's in a test build
/// with the switch (`stand_in`), else the downloaded library's. Blocks its
/// thread up to the engine's start-up limit.
fn engine(
    setup: &Setup,
    build: &Build,
    files: &Files,
    stand_in: bool,
    progress: &Task,
) -> Result<SpeechRuntime, String> {
    if let Some(started) = stand_in_engine(setup, build, files, stand_in) {
        return started;
    }
    let (window, interval) = (setup.stt.window_seconds, setup.stt.interval_ms);
    // A voice, not the task: the load's end ends the entry even while a
    // decoder is still loading, which then says nothing.
    let shared = progress.voice();
    let config = WhisperConfig::new(
        files.library.clone(),
        files.interim.clone(),
        files.final_model.clone(),
        window,
        Some(shared),
    );
    let factory = WhisperModelFactory::new(config).map_err(|error| error.to_string())?;
    let gpu = factory.library().gpu_available().unwrap_or(false);
    let detector = Silero::new(
        files.voice_activity.clone(),
        Arc::new(factory.library().clone()),
    );
    let policy = EnginePolicy::new(window, interval, gpu).map_err(|error| error.to_string())?;
    let guidance = setup.stt.vocabulary.clone();
    SpeechRuntime::build(factory, policy, guidance, detector).map_err(|error| error.to_string())
}

/// The stand-in engine (debug builds only), when `stand_in`: its `gpu` is
/// true for a CUDA or Metal build.
#[cfg(debug_assertions)]
fn stand_in_engine(
    setup: &Setup,
    build: &Build,
    files: &Files,
    stand_in: bool,
) -> Option<Result<SpeechRuntime, String>> {
    use crate::speech::stand_in::{Loudness, StandInFactory};
    if !stand_in {
        return None;
    }
    let gpu = build.name.ends_with("-cuda") || build.name.ends_with("-metal");
    let started = EnginePolicy::new(setup.stt.window_seconds, setup.stt.interval_ms, gpu)
        .map_err(|error| error.to_string())
        .and_then(|policy| {
            let factory = StandInFactory::new(files.interim.clone(), files.final_model.clone());
            let silero = Silero::new(files.voice_activity.clone(), Arc::new(Loudness));
            SpeechRuntime::build(factory, policy, setup.stt.vocabulary.clone(), silero)
                .map_err(|error| error.to_string())
        });
    Some(started)
}

/// Release builds have no stand-in.
#[cfg(not(debug_assertions))]
fn stand_in_engine(
    _: &Setup,
    _: &Build,
    _: &Files,
    _: bool,
) -> Option<Result<SpeechRuntime, String>> {
    None
}

#[cfg(test)]
#[path = "load-tests.rs"]
mod tests;
