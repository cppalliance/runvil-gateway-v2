//! The one speech runtime a start publishes (S-23.5): the speech workers,
//! the `[stt] vocabulary`, the voice-activity model, and admission. A
//! session borrows it through a [`Lease`]; the stop ends the sessions, waits
//! for them and their passes, then retires the workers (S-1.24). Ported,
//! trimmed, from Vinnie's `stt/api/src/generation*.rs` (spec R-95): the
//! speech load (milestone 20.6) builds and publishes it once; the model
//! names and status stay with [`crate::speech::Speech`].

use std::fmt;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::PoisonError;
use std::sync::RwLock;

use crate::speech::admission::AdmissionGate;
use crate::speech::engine::DetectorError;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ModelFactory;
use crate::speech::engine::SpeechDetector;
use crate::speech::engine::SttEngine;
use crate::speech::engine::TranscribeError;
/// Opens the voice-activity detector each take judges speech with: the
/// whisper library (`speech::backend::silero`) or the stand-in's loudness.
pub(crate) trait SileroSource: fmt::Debug + Send + Sync {
    /// A detector from the checked model at `model`.
    ///
    /// # Errors
    /// [`DetectorError::Load`] when the model does not load.
    fn load(&self, model: &Path) -> Result<Box<dyn SpeechDetector>, DetectorError>;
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

    fn open(&self) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        self.source.load(&self.model)
    }
}

/// Why a runtime could not be built (S-23.5's step "loading the speech
/// engine").
#[derive(Debug, thiserror::Error)]
pub(crate) enum RuntimeError {
    /// The voice-activity model did not load.
    #[error(transparent)]
    Detector(DetectorError),
    /// A speech model or worker did not start.
    #[error(transparent)]
    Engine(TranscribeError),
}

/// The speech workers and everything a session needs from the start.
#[derive(Debug)]
pub(crate) struct SpeechRuntime {
    engine: SttEngine,
    guidance: Arc<[String]>,
    silero: Silero,
    admission: Arc<AdmissionGate>,
}

impl SpeechRuntime {
    /// Checks the voice-activity model loads, then starts the workers.
    /// Blocks its thread (the engine's start): call it in `spawn_blocking`.
    ///
    /// # Errors
    /// [`RuntimeError::Detector`], or [`RuntimeError::Engine`] with the
    /// engine's failure.
    pub(crate) fn build(
        factory: impl ModelFactory,
        policy: EnginePolicy,
        guidance: Vec<String>,
        silero: Silero,
    ) -> Result<Self, RuntimeError> {
        // Each take opens its own detector; this one only proves it opens.
        drop(silero.open().map_err(RuntimeError::Detector)?);
        let engine = SttEngine::new(factory, policy).map_err(RuntimeError::Engine)?;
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
    pub(crate) fn gpu(&self) -> bool {
        self.engine.gpu_transcription_available()
    }
}

/// The published runtime, once the speech load has built it.
#[derive(Debug, Default)]
pub(crate) struct Runtime {
    active: RwLock<Option<Arc<SpeechRuntime>>>,
}

impl Runtime {
    /// Publishes `runtime` for sessions to borrow, and says so. While one is
    /// published, a second is refused and its workers stopped (this then
    /// blocks its thread, as [`Self::shutdown`] does).
    pub(crate) fn publish(&self, runtime: SpeechRuntime) -> bool {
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
    pub(crate) fn active(&self) -> Option<Lease> {
        let active = self.active.read().unwrap_or_else(PoisonError::into_inner);
        let runtime = active.as_ref()?;
        let admission = runtime.admission.admit()?;
        Some(Lease::new(Arc::clone(runtime), admission))
    }

    /// Stops admitting and cancels the open sessions, without waiting.
    pub(crate) fn end_sessions(&self) {
        let active = self.active.read().unwrap_or_else(PoisonError::into_inner);
        if let Some(runtime) = active.as_ref() {
            runtime.admission.shutdown();
        }
    }

    /// Stops admitting, ends the open sessions, waits for them and their
    /// passes, then joins the workers. Blocks its thread: call it in
    /// `spawn_blocking`.
    pub(crate) fn shutdown(&self) {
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

use std::time::Duration;

use crate::speech::admission::AdmissionLease;
use crate::speech::admission::JobLease;
use crate::speech::admission::SessionEpoch;
use crate::speech::engine::DecodeOutput;
use crate::speech::engine::DecodeRequest;

/// One admitted session's borrow of the runtime; copies share its count.
#[derive(Debug, Clone)]
pub(crate) struct Lease {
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
    /// Blocks its thread (whisper reads the model file): call it in
    /// `spawn_blocking` (milestones 20.6 and 20.10).
    ///
    /// # Errors
    /// [`DetectorError::Load`] when it does not open.
    pub(crate) fn speech_detector(&self) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        self.runtime.silero.open()
    }

    /// The samples in an interim pass (`[stt] window_seconds`).
    pub(crate) fn window_samples(&self) -> usize {
        self.runtime.engine.window_samples()
    }

    /// The time between interim passes (`[stt] interval_ms`).
    pub(crate) fn interval(&self) -> Duration {
        self.runtime.engine.interval()
    }

    /// The session's cancellation.
    pub(crate) fn epoch(&self) -> &SessionEpoch {
        self.admission.epoch()
    }

    /// Waits until the stop ends the session.
    pub(crate) async fn cancelled(&self) {
        self.epoch().cancelled().await;
    }

    /// Runs `request` on its worker, counted until the worker is done even
    /// when the session stops waiting; the stop makes it fail at once.
    ///
    /// # Errors
    /// The engine's failure, or [`TranscribeError::Inference`] once
    /// stopping.
    pub(crate) async fn decode(
        &self,
        request: DecodeRequest,
    ) -> Result<DecodeOutput, TranscribeError> {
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

fn unavailable() -> TranscribeError {
    TranscribeError::inference(std::io::Error::other("the speech runtime is stopping"))
}

#[cfg(test)]
#[path = "runtime-tests.rs"]
mod tests;
