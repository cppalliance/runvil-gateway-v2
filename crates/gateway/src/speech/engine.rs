//! The two speech workers (S-23.5, S-23.7): one thread for the quick
//! interim passes and one for the accurate final passes, each owning its
//! decoder and a queue of up to 8 waiting passes. [`SttEngine`] holds
//! them; the back end supplies the decoders through a [`ModelFactory`],
//! and a [`SpeechDetector`] judges speech chunk by chunk. Ported from
//! Vinnie's `stt/engine` (spec R-95).
//!
//! Its rules:
//! - A pass carries everything it needs ([`DecodeRequest`]): a worker
//!   keeps no vocabulary, history, text or session between passes.
//! - Decoders stay on the threads that made them. Callers hand over owned
//!   audio and await the answer without blocking the runtime.
//! - The Gateway runs on one runtime thread, so the two blocking calls,
//!   [`SttEngine::new`] (it waits up to the start-up limit for both models
//!   to load) and [`SttEngine::shutdown`] (it waits for a running pass),
//!   run in `spawn_blocking`, never on the runtime thread itself.
//! - A model still loading cannot be interrupted: at the start-up limit its
//!   worker is let go to finish on its own, and the failure says which
//!   model was late. A normal shutdown joins every worker and reports a
//!   panic.

use std::sync::Arc;
use std::time::Instant;

/// The speech workers: the interim one and the final one (an interim-only
/// profile gives the final worker its own copy of the interim model,
/// S-23.3).
#[derive(Debug)]
pub(crate) struct SttEngine {
    interim: Transcriber,
    final_pass: Transcriber,
    policy: EnginePolicy,
}

impl SttEngine {
    /// Starts both workers, each loading its decoder on its own thread, and
    /// waits for both within the start-up limit. Blocks its thread: call it
    /// in `spawn_blocking`.
    ///
    /// # Errors
    /// The back end's failure to load, a panic while loading
    /// ([`TranscribeError::WorkerPanicked`]), a model late for the limit
    /// ([`TranscribeError::InterimStartupTimedOut`],
    /// [`TranscribeError::FinalStartupTimedOut`]), both workers failing
    /// ([`TranscribeError::StartupFailures`]), or a thread that could not
    /// start.
    pub(crate) fn new(
        factory: impl ModelFactory,
        policy: EnginePolicy,
    ) -> Result<Self, TranscribeError> {
        let deadline = Instant::now()
            .checked_add(policy.startup_timeout())
            .ok_or_else(|| {
                TranscribeError::InvalidConfig("stt.startup_timeout is too large".to_owned())
            })?;
        let factory: Arc<dyn ModelFactory> = Arc::new(factory);
        let (interim, interim_started) =
            Transcriber::spawn("stt-interim", Arc::clone(&factory), DecodeMode::Interim)?;
        // Should this fail, dropping `interim` lets its worker go.
        let (accurate, final_started) =
            Transcriber::spawn("stt-final", factory, DecodeMode::Final)?;
        let interim_outcome = outcome(&interim_started, DecodeMode::Interim, deadline);
        let final_outcome = outcome(&final_started, DecodeMode::Final, deadline);
        let interim_late = timed_out(&interim_outcome);
        let final_late = timed_out(&final_outcome);
        match pair(interim_outcome, final_outcome) {
            Ok(()) => Ok(Self {
                interim,
                final_pass: accurate,
                policy,
            }),
            Err(error) => {
                // A worker that started is joined, so its decoder is gone
                // before this returns; a late one is let go. A panic seen
                // while joining adds nothing to the start-up failure.
                for (worker, late) in [(interim, interim_late), (accurate, final_late)] {
                    if !late {
                        drop(worker.shutdown());
                    }
                }
                Err(error)
            }
        }
    }

    /// Whether the runtime runs on a graphics card.
    pub(crate) fn gpu_transcription_available(&self) -> bool {
        self.policy.gpu_available()
    }

    /// The samples in the sliding interim window.
    pub(crate) fn window_samples(&self) -> usize {
        self.policy.window_samples()
    }

    /// How often interim passes run.
    pub(crate) fn interval(&self) -> std::time::Duration {
        self.policy.interval()
    }

    /// Runs `request` on its worker.
    ///
    /// # Errors
    /// The decoder's failure, [`TranscribeError::Overloaded`] when 8 passes
    /// already wait, or [`TranscribeError::WorkerGone`].
    pub(crate) async fn decode(
        &self,
        request: DecodeRequest,
    ) -> Result<DecodeOutput, TranscribeError> {
        match request.mode() {
            DecodeMode::Interim => self.interim.transcribe(request).await,
            DecodeMode::Final => self.final_pass.transcribe(request).await,
        }
    }

    /// Closes both queues and joins both threads, waiting for a running
    /// pass. Blocks its thread: call it in `spawn_blocking`. Calling it
    /// again changes nothing; dropping the engine instead lets the workers
    /// go without waiting.
    ///
    /// # Errors
    /// [`TranscribeError::ShutdownPanicked`] when a worker had panicked;
    /// both are joined anyway.
    pub(crate) fn shutdown(&self) -> Result<(), TranscribeError> {
        let interim = self.interim.shutdown();
        interim.and(self.final_pass.shutdown())
    }
}

/// One worker's start-up outcome, waited for until `deadline`.
fn outcome(started: &Started, mode: DecodeMode, deadline: Instant) -> Result<(), TranscribeError> {
    match started.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
        Ok(result) => result,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => Err(TranscribeError::WorkerGone),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => Err(match mode {
            DecodeMode::Interim => TranscribeError::InterimStartupTimedOut,
            DecodeMode::Final => TranscribeError::FinalStartupTimedOut,
        }),
    }
}

fn timed_out(outcome: &Result<(), TranscribeError>) -> bool {
    matches!(
        outcome,
        Err(TranscribeError::InterimStartupTimedOut | TranscribeError::FinalStartupTimedOut)
    )
}

/// Both outcomes as one: the failure, both when both failed.
fn pair(
    interim: Result<(), TranscribeError>,
    final_outcome: Result<(), TranscribeError>,
) -> Result<(), TranscribeError> {
    match (interim, final_outcome) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(interim), Err(final_error)) => Err(TranscribeError::StartupFailures {
            failures: vec![interim, final_error],
        }),
        (Err(error), Ok(())) | (Ok(()), Err(error)) => Err(error),
    }
}

use std::fmt;

use std::sync::atomic::AtomicBool;

/// Which worker, and which decoding settings, a pass uses.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum DecodeMode {
    /// The quick interim pass.
    Interim,
    /// The accurate final pass.
    Final,
}

/// One whole pass, carrying everything it needs (workers keep nothing
/// between passes).
#[derive(Clone, Debug)]
pub(crate) struct DecodeRequest {
    mode: DecodeMode,
    samples: RequestSamples,
    guidance: Vec<String>,
    finalized: String,
    lifetime_guard: Option<RequestLifetime>,
    cancellation: Option<Arc<AtomicBool>>,
}

#[derive(Clone)]
struct RequestLifetime(Arc<dyn Send + Sync>);

impl fmt::Debug for RequestLifetime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RequestLifetime")
    }
}

/// The audio, handed back through `retirement` when the request ends.
struct RequestSamples {
    values: Vec<f32>,
    retirement: Option<Box<dyn FnOnce(Vec<f32>) + Send + 'static>>,
}

impl Clone for RequestSamples {
    /// A copy never hands the audio back.
    fn clone(&self) -> Self {
        Self {
            values: self.values.clone(),
            retirement: None,
        }
    }
}

impl fmt::Debug for RequestSamples {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RequestSamples")
            .field("values", &self.values.len())
            .field("retirement", &self.retirement.is_some())
            .finish()
    }
}

impl Drop for RequestSamples {
    fn drop(&mut self) {
        if let Some(retire) = self.retirement.take() {
            retire(std::mem::take(&mut self.values));
        }
    }
}

impl DecodeRequest {
    /// A pass over mono 16 kHz `samples`, guided by `guidance` (the
    /// vocabulary) and `finalized` (the text so far).
    pub(crate) fn new(
        mode: DecodeMode,
        samples: Vec<f32>,
        guidance: Vec<String>,
        finalized: String,
    ) -> Self {
        Self {
            mode,
            samples: RequestSamples {
                values: samples,
                retirement: None,
            },
            guidance,
            finalized,
            lifetime_guard: None,
            cancellation: None,
        }
    }

    /// Keeps `guard` alive until the worker is done with this request.
    pub(crate) fn with_lifetime_guard(mut self, guard: impl Send + Sync + 'static) -> Self {
        self.lifetime_guard = Some(RequestLifetime(Arc::new(guard)));
        self
    }

    /// The caller's cancel flag: it reads true once the caller no longer
    /// wants the pass, and the decoder may then stop early and fail. Copies
    /// share it.
    pub(crate) fn with_cancellation(mut self, flag: Arc<AtomicBool>) -> Self {
        self.cancellation = Some(flag);
        self
    }

    /// Hands the audio to `retire` when the request ends (copies never do).
    pub(crate) fn with_sample_retirement(
        mut self,
        retire: impl FnOnce(Vec<f32>) + Send + 'static,
    ) -> Self {
        self.samples.retirement = Some(Box::new(retire));
        self
    }

    /// Which pass this is.
    pub(crate) fn mode(&self) -> DecodeMode {
        self.mode
    }

    /// The mono 16 kHz audio.
    pub(crate) fn samples(&self) -> &[f32] {
        &self.samples.values
    }

    /// The vocabulary guiding the pass.
    pub(crate) fn guidance(&self) -> &[String] {
        &self.guidance
    }

    /// The text finalized so far.
    pub(crate) fn finalized(&self) -> &str {
        &self.finalized
    }

    /// The caller's cancel flag, if any.
    pub(crate) fn cancellation(&self) -> Option<&Arc<AtomicBool>> {
        self.cancellation.as_ref()
    }

    pub(crate) fn take_lifetime_guard(&mut self) -> Option<Arc<dyn Send + Sync>> {
        self.lifetime_guard.take().map(|guard| guard.0)
    }
}

/// A pass's text and, when its role asked, where each word ends.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct DecodeOutput {
    text: String,
    word_ends: Vec<u64>,
}

impl DecodeOutput {
    /// A text without word ends (the stand-in's and the tests').
    #[cfg(debug_assertions)]
    pub(crate) fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            word_ends: Vec::new(),
        }
    }

    /// `text` with `word_ends`, kept only when there is exactly one end per
    /// word (split at white space).
    pub(crate) fn with_word_ends(text: impl Into<String>, mut word_ends: Vec<u64>) -> Self {
        let text = text.into();
        if word_ends.len() != text.split_whitespace().count() {
            word_ends.clear();
        }
        Self { text, word_ends }
    }

    /// The text.
    pub(crate) fn text(&self) -> &str {
        &self.text
    }

    /// Where each word ends, in samples from the request's first; empty
    /// without word times.
    pub(crate) fn word_ends(&self) -> &[u64] {
        &self.word_ends
    }

    /// The text, without the word ends.
    pub(crate) fn into_text(self) -> String {
        self.text
    }
}

/// One decoder, kept on its worker's thread. It keeps nothing of a request
/// after answering it.
pub(crate) trait Decoder {
    /// Decodes one pass.
    ///
    /// # Errors
    /// The back end's failure, as a [`TranscribeError`].
    fn decode(&mut self, request: DecodeRequest) -> Result<DecodeOutput, TranscribeError>;
}

/// Makes each worker's decoder on that worker's own thread.
pub(crate) trait ModelFactory: fmt::Debug + Send + Sync + 'static {
    /// The decoder for `mode`.
    ///
    /// # Errors
    /// The back end's failure to load, as a [`TranscribeError`].
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError>;
}

/// Says whether each chunk of a stream holds speech. Chunks of
/// `EnginePolicy::DETECTOR_CHUNK_SAMPLES`(super::EnginePolicy::DETECTOR_CHUNK_SAMPLES)
/// come in order, so a detector may carry state from one to the next.
pub(crate) trait SpeechDetector: fmt::Debug + Send {
    /// Whether `chunk` holds speech.
    ///
    /// # Errors
    /// [`DetectorError::Inference`] when the chunk cannot be judged.
    fn classify(&mut self, chunk: &[f32]) -> Result<bool, DetectorError>;
}

/// A test detector (debug builds only; the stand-in uses it): speech
/// wherever `EnginePolicy::is_silence`(super::EnginePolicy::is_silence)
/// finds none.
#[cfg(debug_assertions)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct EnergyDetector;

#[cfg(debug_assertions)]
impl SpeechDetector for EnergyDetector {
    fn classify(&mut self, chunk: &[f32]) -> Result<bool, DetectorError> {
        Ok(!self::EnginePolicy::is_silence(chunk))
    }
}

use std::path::PathBuf;
/// Boxed back-end failure.
type Source = Box<dyn std::error::Error + Send + Sync>;

/// A failure to start the speech workers or to decode.
#[derive(Debug, thiserror::Error)]
pub(crate) enum TranscribeError {
    /// The back end could not start.
    #[error("initialize transcription backend")]
    InitializeBackend(#[source] Source),
    /// A speech model could not be loaded.
    #[error("load transcription model {}", path.display())]
    LoadModel {
        /// The model's path.
        path: PathBuf,
        /// The back end's failure.
        #[source]
        source: Source,
    },
    /// A worker thread could not be started.
    #[error("spawn transcription worker")]
    SpawnWorker(#[source] std::io::Error),
    /// The decoder failed on a stretch of audio.
    #[error("transcribe audio window")]
    Inference(#[source] Source),
    /// The worker has ended.
    #[error("transcription worker exited")]
    WorkerGone,
    /// The worker already holds 8 waiting passes.
    #[error("transcription worker queue is full")]
    Overloaded,
    /// Loading or decoding panicked on the worker.
    #[error("transcription worker panicked")]
    WorkerPanicked,
    /// The interim model did not load within the start-up limit.
    #[error("interim transcription worker startup timed out")]
    InterimStartupTimedOut,
    /// The final model did not load within the start-up limit.
    #[error("final transcription worker startup timed out")]
    FinalStartupTimedOut,
    /// Both workers failed to start.
    #[error("multiple transcription workers failed during startup")]
    StartupFailures {
        /// The interim worker's failure, then the final's.
        failures: Vec<TranscribeError>,
    },
    /// A worker had panicked when shutdown joined it.
    #[error("transcription worker panicked during shutdown")]
    ShutdownPanicked,
    /// The workers' settings are not usable.
    #[error("invalid STT configuration: {0}")]
    InvalidConfig(String),
}

impl TranscribeError {
    /// The back end's start-up failure.
    pub(crate) fn initialize_backend(
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::InitializeBackend(Box::new(source))
    }

    /// The back end's failure to load the model at `path`.
    pub(crate) fn load_model(
        path: PathBuf,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::LoadModel {
            path,
            source: Box::new(source),
        }
    }

    /// The back end's failure to decode.
    pub(crate) fn inference(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Inference(Box::new(source))
    }
}

/// A failure to load the voice-activity detector or to judge a chunk.
#[derive(Debug, thiserror::Error)]
pub(crate) enum DetectorError {
    /// The detector's model could not be loaded.
    #[error("load speech detector: {0}")]
    Load(String),
    /// A chunk could not be judged.
    #[error("classify speech chunk: {0}")]
    Inference(String),
}

impl DetectorError {
    /// The detector's failure to load.
    pub(crate) fn load(message: impl Into<String>) -> Self {
        Self::Load(message.into())
    }

    /// The detector's failure on a chunk.
    pub(crate) fn inference(message: impl Into<String>) -> Self {
        Self::Inference(message.into())
    }
}

use std::time::Duration;

/// Below this loudness a stretch counts as silence: a decoder would invent
/// words rather than transcribe it.
const SILENCE_RMS: f64 = 0.001;
/// How long both models get to load (the spec is silent; PLAN-32.md
/// section 5 keeps Vinnie's two minutes).
const STARTUP_TIMEOUT: Duration = Duration::from_secs(120);

/// The speech workers' settings, checked.
#[derive(Clone, Copy, Debug)]
pub(crate) struct EnginePolicy {
    window_samples: usize,
    interval: Duration,
    startup_timeout: Duration,
    gpu_available: bool,
}

impl EnginePolicy {
    /// The audio rate the decoders take.
    pub(crate) const SAMPLE_RATE: usize = 16_000;

    /// The least audio an interim pass is worth running on.
    pub(crate) const MIN_WINDOW_SAMPLES: usize = Self::SAMPLE_RATE / 2;

    /// The samples a detector judges at once: 32 ms.
    pub(crate) const DETECTOR_CHUNK_SAMPLES: usize = 512;

    /// `[stt]`'s `window_seconds` and `interval_ms` (S-23.2), and whether
    /// the runtime runs on a graphics card.
    ///
    /// # Errors
    /// [`TranscribeError::InvalidConfig`] for zero or too large a value.
    pub(crate) fn new(
        window_seconds: u64,
        interval_ms: u64,
        gpu_available: bool,
    ) -> Result<Self, TranscribeError> {
        let invalid = |why: &str| TranscribeError::InvalidConfig(why.to_owned());
        if window_seconds == 0 {
            return Err(invalid("stt.window_seconds must be at least 1"));
        }
        if interval_ms == 0 {
            return Err(invalid("stt.interval_ms must be at least 1"));
        }
        let window_samples = usize::try_from(window_seconds)
            .ok()
            .and_then(|seconds| seconds.checked_mul(Self::SAMPLE_RATE))
            .ok_or_else(|| invalid("stt.window_seconds is too large"))?;
        Ok(Self {
            window_samples,
            interval: Duration::from_millis(interval_ms),
            startup_timeout: STARTUP_TIMEOUT,
            gpu_available,
        })
    }

    /// A shorter (or impossible) start-up limit, for tests.
    #[cfg(test)]
    pub(crate) fn with_startup_timeout(mut self, timeout: Duration) -> Self {
        self.startup_timeout = timeout;
        self
    }

    /// The samples in the sliding interim window.
    pub(crate) fn window_samples(self) -> usize {
        self.window_samples
    }

    /// How often interim passes run.
    pub(crate) fn interval(self) -> Duration {
        self.interval
    }

    /// How long both models together get to load.
    pub(crate) fn startup_timeout(self) -> Duration {
        self.startup_timeout
    }

    /// Whether the runtime runs on a graphics card.
    pub(crate) fn gpu_available(self) -> bool {
        self.gpu_available
    }

    /// Whether `samples` are quiet enough to count as silence.
    pub(crate) fn is_silence(samples: &[f32]) -> bool {
        rms(samples) < SILENCE_RMS
    }
}

#[expect(
    clippy::cast_precision_loss,
    reason = "audio buffers are far below 2^53 samples"
)]
fn rms(samples: &[f32]) -> f64 {
    if samples.is_empty() {
        return 0.0;
    }
    let energy: f64 = samples.iter().map(|&s| f64::from(s) * f64::from(s)).sum();
    (energy / samples.len() as f64).sqrt()
}

#[cfg(test)]
#[path = "engine-scripted-tests.rs"]
pub(crate) mod scripted;
#[cfg(test)]
pub(crate) use self::scripted::{ScriptedDecoder, ScriptedDetector, ScriptedModelFactory};

use std::panic::AssertUnwindSafe;
use std::panic::catch_unwind;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
use std::sync::mpsc;

/// The passes that may wait for each worker (S-23.7's limits).
pub(crate) const JOB_CAPACITY: usize = 8;

type DecodeResult = Result<DecodeOutput, TranscribeError>;

/// What a worker reports once its decoder is made, or failed to be.
pub(crate) type Started = mpsc::Receiver<Result<(), TranscribeError>>;

struct Job {
    request: DecodeRequest,
    reply: tokio::sync::oneshot::Sender<DecodeResult>,
    lifetime_guard: Option<Arc<dyn Send + Sync>>,
}

/// The handle to one worker thread.
#[derive(Debug)]
pub(crate) struct Transcriber {
    state: Mutex<TranscriberState>,
    stopping: Arc<AtomicBool>,
}

#[derive(Debug)]
struct TranscriberState {
    job_tx: Option<mpsc::SyncSender<Job>>,
    worker: Option<std::thread::JoinHandle<()>>,
    join_panicked: bool,
}

impl Transcriber {
    /// Starts the worker `name`, which makes its decoder for `mode` and
    /// reports on the returned receiver.
    pub(crate) fn spawn(
        name: &'static str,
        factory: Arc<dyn ModelFactory>,
        mode: DecodeMode,
    ) -> Result<(Self, Started), TranscribeError> {
        let (job_tx, job_rx) = mpsc::sync_channel::<Job>(JOB_CAPACITY);
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let stopping = Arc::new(AtomicBool::new(false));
        let worker_stopping = Arc::clone(&stopping);
        let worker = std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                worker_loop(
                    factory.as_ref(),
                    mode,
                    &job_rx,
                    &started_tx,
                    &worker_stopping,
                );
            })
            .map_err(TranscribeError::SpawnWorker)?;
        let state = TranscriberState {
            job_tx: Some(job_tx),
            worker: Some(worker),
            join_panicked: false,
        };
        Ok((
            Self {
                state: Mutex::new(state),
                stopping,
            },
            started_rx,
        ))
    }

    /// Queues `request` without waiting; its answer comes on the receiver.
    fn submit(
        &self,
        mut request: DecodeRequest,
    ) -> Result<tokio::sync::oneshot::Receiver<DecodeResult>, TranscribeError> {
        let (reply, reply_rx) = tokio::sync::oneshot::channel();
        let lifetime_guard = request.take_lifetime_guard();
        let state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(job_tx) = &state.job_tx else {
            return Err(TranscribeError::WorkerGone);
        };
        let job = Job {
            request,
            reply,
            lifetime_guard,
        };
        job_tx.try_send(job).map_err(|error| match error {
            mpsc::TrySendError::Full(_) => TranscribeError::Overloaded,
            mpsc::TrySendError::Disconnected(_) => TranscribeError::WorkerGone,
        })?;
        Ok(reply_rx)
    }

    /// Runs one pass on this worker. Dropping the future gives up the
    /// answer; a waiting pass is then skipped, a running one finishes.
    pub(crate) async fn transcribe(&self, request: DecodeRequest) -> DecodeResult {
        let reply_rx = self.submit(request)?;
        reply_rx.await.map_err(|_| TranscribeError::WorkerGone)?
    }

    /// Closes the queue and joins the thread, waiting for a running pass
    /// (decoding cannot be interrupted). Blocks its thread; calling it again
    /// changes nothing.
    pub(crate) fn shutdown(&self) -> Result<(), TranscribeError> {
        self.stopping.store(true, Ordering::Release);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        drop(state.job_tx.take());
        if let Some(worker) = state.worker.take() {
            state.join_panicked = worker.join().is_err();
        }
        if state.join_panicked {
            Err(TranscribeError::ShutdownPanicked)
        } else {
            Ok(())
        }
    }

    /// Tells the worker to stop and lets its thread go without waiting: it
    /// holds only its own things, so it finishes a running pass (or a model
    /// still loading) on its own and ends.
    fn signal_and_detach(&self) {
        self.stopping.store(true, Ordering::Release);
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        drop(state.job_tx.take());
        drop(state.worker.take());
    }
}

impl Drop for Transcriber {
    fn drop(&mut self) {
        // Drop can neither wait nor report: `shutdown` is the joining path.
        self.signal_and_detach();
    }
}

fn worker_loop(
    factory: &dyn ModelFactory,
    mode: DecodeMode,
    job_rx: &mpsc::Receiver<Job>,
    started_tx: &mpsc::SyncSender<Result<(), TranscribeError>>,
    stopping: &AtomicBool,
) {
    let created = catch_unwind(AssertUnwindSafe(|| factory.create(mode)))
        .unwrap_or(Err(TranscribeError::WorkerPanicked));
    let mut decoder: Box<dyn Decoder> = match created {
        Ok(decoder) => {
            if started_tx.send(Ok(())).is_err() {
                return;
            }
            decoder
        }
        Err(error) => {
            // Nobody may be waiting any more (the start-up limit passed).
            drop(started_tx.send(Err(error)));
            return;
        }
    };
    while !stopping.load(Ordering::Acquire) {
        let Ok(job) = job_rx.recv() else {
            return;
        };
        if stopping.load(Ordering::Acquire) {
            return;
        }
        if job.reply.is_closed() {
            continue;
        }
        let result = catch_unwind(AssertUnwindSafe(|| decoder.decode(job.request)));
        drop(job.lifetime_guard);
        if let Ok(result) = result {
            if !stopping.load(Ordering::Acquire) {
                // A caller that left no longer needs the answer.
                drop(job.reply.send(result));
            }
        } else {
            // A panicked decoder is not used again: the worker ends.
            drop(job.reply.send(Err(TranscribeError::WorkerPanicked)));
            return;
        }
    }
}

#[cfg(test)]
#[path = "engine-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "engine-worker-tests.rs"]
mod worker_tests;
