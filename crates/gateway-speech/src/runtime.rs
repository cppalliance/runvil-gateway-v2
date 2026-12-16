//! The one speech runtime a start publishes: the speech workers,
//! the `[stt] vocabulary`, the voice-activity model, and admission. A
//! session borrows it through a [`Lease`]; the stop ends the sessions, waits
//! for them and their passes, then retires the workers. Ported,
//! trimmed, from Vinnie's `stt/api/src/generation*.rs` (spec R-95): the
//! speech load builds and publishes it once; the model
//! names and status stay with [`crate::Speech`].

use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;

use crate::admission::AdmissionGate;
use crate::backend::{WhisperConfig, WhisperModelFactory};
use crate::engine::EnginePolicy;
use crate::engine::ModelFactory;
use crate::engine::SpeechDetector;
use crate::engine::SttEngine;
use crate::error::SpeechError;
use gateway_platform::Voice;
/// Opens the voice-activity detector each take judges speech with: the
/// whisper library (`speech::backend::silero`) or the stand-in's loudness.
pub(crate) trait SileroSource: fmt::Debug + Send + Sync {
    /// A detector from the checked model at `model`.
    ///
    /// # Errors
    /// [`SpeechError::DetectorLoad`] when the model does not load.
    fn load(&self, model: &Path) -> Result<Box<dyn SpeechDetector>, SpeechError>;
}

/// The checked voice-activity model and what opens it.
#[derive(Debug, Clone)]
pub(crate) struct Silero {
    model: PathBuf,
    source: Arc<dyn SileroSource>,
}

impl Silero {
    /// The model at `model`, opened through `source`.
    pub(crate) fn new(model: PathBuf, source: Arc<dyn SileroSource>) -> Self {
        Self { model, source }
    }

    fn open(&self) -> Result<Box<dyn SpeechDetector>, SpeechError> {
        self.source.load(&self.model)
    }
}

/// Validated configuration for starting the `whisper.cpp` + Silero speech
/// runtime; all fields are private.
#[derive(Debug)]
pub struct RuntimeConfig {
    library: PathBuf,
    voice_activity: PathBuf,
    interim_model: PathBuf,
    final_model: Option<PathBuf>,
    window_seconds: u64,
    interval_ms: u64,
    vocabulary: Vec<String>,
    progress_voice: Option<Voice>,
}

impl RuntimeConfig {
    /// Validates `[stt]` window/interval bounds and constructs a
    /// [`RuntimeConfig`].
    ///
    /// # Errors
    /// Returns [`SpeechError::InvalidConfig`] if `window_seconds` or
    /// `interval_ms` is out of range.
    pub fn new(
        library: PathBuf,
        voice_activity: PathBuf,
        interim_model: PathBuf,
        final_model: Option<PathBuf>,
        window_seconds: u64,
        interval_ms: u64,
        vocabulary: Vec<String>,
    ) -> Result<Self, SpeechError> {
        let _ = EnginePolicy::new(window_seconds, interval_ms, false)?;
        Ok(Self {
            library,
            voice_activity,
            interim_model,
            final_model,
            window_seconds,
            interval_ms,
            vocabulary,
            progress_voice: None,
        })
    }

    /// Attaches a [`Voice`] for model-loading progress updates during startup.
    #[must_use]
    pub fn with_progress_voice(mut self, voice: Voice) -> Self {
        self.progress_voice = Some(voice);
        self
    }
}

/// The speech workers and everything a session needs from the start; all fields
/// are private.
#[derive(Debug)]
pub struct SpeechRuntime {
    engine: SttEngine,
    guidance: Arc<[String]>,
    silero: Silero,
    admission: Arc<AdmissionGate>,
}

impl SpeechRuntime {
    /// Checks the voice-activity model loads, then starts the workers.
    /// Blocks its thread (the engine's start): call it in `spawn_blocking`.
    pub(crate) fn build(
        factory: impl ModelFactory,
        policy: EnginePolicy,
        guidance: Vec<String>,
        silero: Silero,
    ) -> Result<Self, SpeechError> {
        // Each take opens its own detector; this one only proves it opens.
        drop(silero.open()?);
        let engine = SttEngine::new(factory, policy)?;
        Ok(Self {
            engine,
            guidance: guidance.into(),
            silero,
            admission: Arc::new(AdmissionGate::default()),
        })
    }

    /// Joins the workers, waiting for a running pass.
    fn retire(&self) {
        if let Err(error) = self.engine.shutdown() {
            tracing::error!(%error, "the speech workers did not stop cleanly");
        }
    }

    /// Whether the runtime runs on a graphics card (S-23.6's `gpu`).
    #[must_use]
    pub fn gpu(&self) -> bool {
        self.engine.gpu_transcription_available()
    }
}

/// The published runtime, once the speech load has built it; all fields are
/// private.
#[derive(Debug, Default)]
pub struct Runtime {
    active: RwLock<Option<Arc<SpeechRuntime>>>,
}

impl Runtime {
    /// Creates an empty, unpublished [`Runtime`] slot.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Opens the `whisper.cpp` shared library and Silero VAD model described by
    /// `config` and starts both worker threads. Blocks its thread up to the
    /// startup timeout.
    ///
    /// # Errors
    /// Returns [`SpeechError`] if the library, VAD model, or speech models fail
    /// to load within the startup deadline.
    pub fn start(config: RuntimeConfig) -> Result<SpeechRuntime, SpeechError> {
        let whisper_cfg = WhisperConfig::new(
            config.library,
            config.interim_model,
            config.final_model,
            config.window_seconds,
            config.progress_voice,
        );
        let factory = WhisperModelFactory::new(whisper_cfg)?;
        let gpu = factory.library().gpu_available().unwrap_or(false);
        let detector = Silero::new(config.voice_activity, Arc::new(factory.library().clone()));
        let policy = EnginePolicy::new(config.window_seconds, config.interval_ms, gpu)?;
        SpeechRuntime::build(factory, policy, config.vocabulary, detector)
    }

    /// Publishes `runtime` for sessions to borrow, and says so. While one is
    /// published, a second is refused and its workers stopped (this then
    /// blocks its thread, as [`Self::shutdown`] does).
    pub fn publish(&self, runtime: SpeechRuntime) -> bool {
        let mut active = self.active.write().unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            drop(active);
            tracing::debug!("a second speech runtime was refused; one is already published");
            runtime.retire();
            return false;
        }
        *active = Some(Arc::new(runtime));
        true
    }

    /// Admits one session; `None` before publishing or once stopping.
    #[must_use]
    pub fn active(&self) -> Option<Lease> {
        let active = self.active.read().unwrap_or_else(PoisonError::into_inner);
        let runtime = active.as_ref()?;
        let admission = runtime.admission.admit()?;
        Some(Lease::new(Arc::clone(runtime), admission))
    }

    /// Stops admitting and cancels the open sessions, without waiting.
    pub fn end_sessions(&self) {
        let active = self.active.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(runtime) = active.as_ref() {
            runtime.admission.shutdown();
        }
    }

    /// Stops admitting, ends the open sessions, waits for them and their
    /// passes, then joins the workers. Blocks its thread: call it in
    /// `spawn_blocking`.
    pub fn shutdown(&self) {
        let Some(runtime) = self
            .active
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
        else {
            return;
        };
        runtime.admission.shutdown();
        runtime.admission.wait_until_idle();
        self.active
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .take_if(|active| Arc::ptr_eq(active, &runtime));
        runtime.retire();
    }
}

#[cfg(any(test, feature = "test-support", debug_assertions))]
#[doc(hidden)]
pub fn start_stand_in(
    voice_activity: PathBuf,
    interim_model: PathBuf,
    final_model: Option<PathBuf>,
    window_seconds: u64,
    interval_ms: u64,
    gpu: bool,
    vocabulary: Vec<String>,
) -> Result<SpeechRuntime, SpeechError> {
    use crate::stand_in::{Loudness, StandInFactory};
    let policy = EnginePolicy::new(window_seconds, interval_ms, gpu)?;
    let factory = StandInFactory::new(interim_model, final_model);
    let silero = Silero::new(voice_activity, Arc::new(Loudness));
    SpeechRuntime::build(factory, policy, vocabulary, silero)
}

use std::time::Duration;

use crate::admission::AdmissionLease;
use crate::admission::JobLease;
use crate::admission::SessionEpoch;
use crate::engine::DecodeOutput;
use crate::engine::DecodeRequest;

/// One admitted session's borrow of the runtime; copies share its count and
/// all fields are private.
#[derive(Debug, Clone)]
pub struct Lease {
    // Fields drop in order: the runtime before the count, so a stop that
    // sees no count left holds the runtime's last reference.
    runtime: Arc<SpeechRuntime>,
    admission: AdmissionLease,
}

impl Lease {
    pub(crate) fn new(runtime: Arc<SpeechRuntime>, admission: AdmissionLease) -> Self {
        Self { runtime, admission }
    }

    /// The `[stt] vocabulary`.
    pub(crate) fn guidance(&self) -> &[String] {
        &self.runtime.guidance
    }

    /// Opens a detector of the runtime's voice-activity model for one take.
    pub(crate) fn speech_detector(&self) -> Result<Box<dyn SpeechDetector>, SpeechError> {
        self.runtime.silero.open()
    }

    /// The samples in an interim pass (`[stt] window_seconds`).
    pub(crate) fn window_samples(&self) -> usize {
        self.runtime.engine.window_samples()
    }

    /// The time between interim passes (`[stt] interval_ms`).
    #[must_use]
    pub fn interval(&self) -> Duration {
        self.runtime.engine.interval()
    }

    /// The session's cancellation.
    pub(crate) fn epoch(&self) -> &SessionEpoch {
        self.admission.epoch()
    }

    /// Whether the runtime has already requested this session to cancel.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.epoch().is_cancelled()
    }

    /// Waits until the stop ends the session.
    pub async fn cancelled(&self) {
        self.epoch().cancelled().await;
    }

    /// Runs `request` on its worker, counted until the worker is done even
    /// when the session stops waiting; the stop makes it fail at once.
    ///
    /// # Errors
    /// The engine's failure, or [`SpeechError::Inference`] once
    /// stopping.
    pub(crate) async fn decode(&self, request: DecodeRequest) -> Result<DecodeOutput, SpeechError> {
        let job = self.own_job().ok_or_else(unavailable)?;
        let epoch = self.epoch().clone();
        let request = request.with_cancellation(epoch.cancellation_flag());
        let (reply, result) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            if reply.is_closed() {
                return;
            }
            let result = job.runtime.engine.decode(request).await;
            drop(job);
            drop(reply.send(result));
        });
        tokio::select! {
            biased;
            () = epoch.cancelled() => Err(unavailable()),
            result = result => result.unwrap_or_else(|_| Err(unavailable())),
        }
    }

    fn own_job(&self) -> Option<Job> {
        Some(Job {
            runtime: Arc::clone(&self.runtime),
            _count: self.admission.own_job()?,
        })
    }
}

/// One pass's hold on the runtime, counted until it drops.
#[derive(Debug)]
struct Job {
    // The runtime drops before the count, as in [`Lease`].
    runtime: Arc<SpeechRuntime>,
    _count: JobLease,
}

fn unavailable() -> SpeechError {
    SpeechError::inference(std::io::Error::other("the speech runtime is stopping"))
}

#[cfg(test)]
#[path = "runtime-tests.rs"]
mod tests;
