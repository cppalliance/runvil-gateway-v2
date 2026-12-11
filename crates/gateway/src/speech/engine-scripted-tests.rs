//! Test-only scripted decoders and speech detectors for `speech::engine`.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::ThreadId;

use super::{
    DecodeMode, DecodeOutput, DecodeRequest, Decoder, DetectorError, ModelFactory, SpeechDetector,
    TranscribeError,
};

#[derive(Debug)]
enum Outcome {
    Text(String),
    Error(String),
    Panic,
}

#[derive(Debug, Default)]
struct DecoderState {
    outcomes: VecDeque<Outcome>,
    requests: Vec<DecodeRequest>,
    decode_threads: Vec<ThreadId>,
    worker_dropped: bool,
}

/// A cloneable controller for one scripted decoder: each decode takes the
/// next scripted outcome, or an empty transcript when none is left.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptedDecoder {
    shared: Arc<Mutex<DecoderState>>,
}

impl ScriptedDecoder {
    /// Adds one transcript.
    pub(crate) fn push_text(&self, text: impl Into<String>) {
        self.state().outcomes.push_back(Outcome::Text(text.into()));
    }

    /// Adds one decode failure.
    pub(crate) fn push_error(&self, message: impl Into<String>) {
        self.state()
            .outcomes
            .push_back(Outcome::Error(message.into()));
    }

    /// Makes the next decode panic on its worker.
    pub(crate) fn panic_next(&self) {
        self.state().outcomes.push_back(Outcome::Panic);
    }

    /// Every request that reached the decoder.
    pub(crate) fn requests(&self) -> Vec<DecodeRequest> {
        self.state().requests.clone()
    }

    /// The thread each decode ran on.
    pub(crate) fn decode_threads(&self) -> Vec<ThreadId> {
        self.state().decode_threads.clone()
    }

    /// Whether the worker has dropped its decoder.
    pub(crate) fn worker_dropped(&self) -> bool {
        self.state().worker_dropped
    }

    fn state(&self) -> MutexGuard<'_, DecoderState> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

struct WorkerDecoder(ScriptedDecoder);

impl Decoder for WorkerDecoder {
    fn decode(&mut self, request: DecodeRequest) -> Result<DecodeOutput, TranscribeError> {
        let mut state = self.0.state();
        // A copy: the request itself drops when the pass ends, which hands
        // its audio back to the take (a forced window waits for that).
        state.requests.push(request.clone());
        state.decode_threads.push(std::thread::current().id());
        let outcome = state.outcomes.pop_front();
        drop(state);
        drop(request);
        match outcome {
            Some(Outcome::Text(text)) => Ok(DecodeOutput::new(text)),
            Some(Outcome::Error(message)) => {
                Err(TranscribeError::inference(std::io::Error::other(message)))
            }
            Some(Outcome::Panic) => panic!("scripted decoder panic"),
            None => Ok(DecodeOutput::default()),
        }
    }
}

impl Drop for WorkerDecoder {
    fn drop(&mut self) {
        self.0.state().worker_dropped = true;
    }
}

/// A [`ModelFactory`] giving each role its scripted decoder, or a scripted
/// failure or panic instead.
#[derive(Debug, Default)]
pub(crate) struct ScriptedModelFactory {
    interim: ScriptedDecoder,
    final_decoder: Option<ScriptedDecoder>,
    interim_failure: Option<String>,
    final_failure: Option<String>,
    interim_panic: bool,
}

impl ScriptedModelFactory {
    /// A factory with an interim decoder only, which then does the final
    /// passes too (S-23.3).
    pub(crate) fn new(interim: ScriptedDecoder) -> Self {
        Self {
            interim,
            ..Self::default()
        }
    }

    /// Adds the final decoder.
    pub(crate) fn with_final(mut self, decoder: ScriptedDecoder) -> Self {
        self.final_decoder = Some(decoder);
        self
    }

    /// Makes loading the interim decoder fail with `message`.
    pub(crate) fn with_interim_failure(mut self, message: impl Into<String>) -> Self {
        self.interim_failure = Some(message.into());
        self
    }

    /// Makes loading the final decoder fail with `message`.
    pub(crate) fn with_final_failure(mut self, message: impl Into<String>) -> Self {
        self.final_failure = Some(message.into());
        self
    }

    /// Makes loading the interim decoder panic.
    pub(crate) fn with_interim_panic(mut self) -> Self {
        self.interim_panic = true;
        self
    }
}

impl ModelFactory for ScriptedModelFactory {
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        let (decoder, failure) = match mode {
            DecodeMode::Interim => {
                assert!(!self.interim_panic, "scripted factory panic");
                (&self.interim, &self.interim_failure)
            }
            DecodeMode::Final => (
                self.final_decoder.as_ref().unwrap_or(&self.interim),
                &self.final_failure,
            ),
        };
        if let Some(message) = failure {
            return Err(TranscribeError::InvalidConfig(message.clone()));
        }
        Ok(Box::new(WorkerDecoder(decoder.clone())))
    }
}

#[derive(Debug, Default)]
struct DetectorState {
    runs: Vec<(usize, usize)>,
    failure_chunk: Option<usize>,
    chunk_starts: Vec<usize>,
    next_start: usize,
}

/// A cloneable [`SpeechDetector`] reading speech from sample runs: chunks
/// are counted from sample 0, each starting where the last ended, and a
/// chunk is speech when it overlaps a half-open `(start, end)` run.
#[derive(Clone, Debug, Default)]
pub(crate) struct ScriptedDetector {
    shared: Arc<Mutex<DetectorState>>,
}

impl ScriptedDetector {
    /// A detector whose speech is `runs`.
    pub(crate) fn new(runs: impl IntoIterator<Item = (usize, usize)>) -> Self {
        let state = DetectorState {
            runs: runs.into_iter().collect(),
            ..DetectorState::default()
        };
        Self {
            shared: Arc::new(Mutex::new(state)),
        }
    }

    /// Makes the zero-based chunk `chunk` fail.
    pub(crate) fn with_failure_at(self, chunk: usize) -> Self {
        self.state().failure_chunk = Some(chunk);
        self
    }

    /// The first sample of every chunk seen, a failed one too.
    pub(crate) fn chunk_starts(&self) -> Vec<usize> {
        self.state().chunk_starts.clone()
    }

    fn state(&self) -> MutexGuard<'_, DetectorState> {
        self.shared.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl SpeechDetector for ScriptedDetector {
    fn classify(&mut self, chunk: &[f32]) -> Result<bool, DetectorError> {
        let mut state = self.state();
        let start = state.next_start;
        let end = start + chunk.len();
        let index = state.chunk_starts.len();
        state.chunk_starts.push(start);
        state.next_start = end;
        if state.failure_chunk == Some(index) {
            return Err(DetectorError::inference(format!(
                "scripted detector failure at chunk {index}"
            )));
        }
        Ok(state
            .runs
            .iter()
            .any(|&(run_start, run_end)| run_start.max(start) < run_end.min(end)))
    }
}
