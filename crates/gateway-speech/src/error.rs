//! Cohesive error types for `gateway-speech`: public [`SpeechError`] for engine,
//! model, and detector lifecycles, and crate-internal [`SessionError`] unifying
//! Realtime audio validation and session state errors.

use crate::take::TakeFailure;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;

type BoxedError = Box<dyn std::error::Error + Send + Sync>;

/// Errors returned when validating speech configuration, opening `whisper.cpp`
/// or Silero VAD models, or starting and running the speech workers.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum SpeechError {
    /// `[stt]` window or interval configuration failed validation.
    #[error("invalid STT configuration: {reason}")]
    InvalidConfig {
        /// Plain-language validation failure.
        reason: String,
    },
    /// Opening or initializing the Silero voice-activity detector failed.
    #[error("load speech detector: {reason}")]
    DetectorLoad {
        /// Detector failure reason.
        reason: String,
    },
    /// Classifying an audio chunk with the voice-activity detector failed.
    #[error("classify speech chunk: {reason}")]
    DetectorClassify {
        /// Classification failure reason.
        reason: String,
    },
    /// Initializing the transcription backend (such as opening the dynamic
    /// `whisper.cpp` library) failed.
    #[error("initialize transcription backend")]
    BackendInit(#[source] BoxedError),
    /// Loading a transcription model failed.
    #[error("load transcription model {}", path.display())]
    ModelLoad {
        /// Model file path.
        path: PathBuf,
        /// Underlying loader error.
        #[source]
        source: BoxedError,
    },
    /// Spawning an OS worker thread for speech transcription failed.
    #[error("spawn transcription worker")]
    SpawnWorker(#[source] io::Error),
    /// Decoding an audio window failed on the worker.
    #[error("transcribe audio window")]
    Inference(#[source] BoxedError),
    /// Speech worker exited unexpectedly.
    #[error("transcription worker exited")]
    WorkerGone,
    /// Speech worker queue is at capacity.
    #[error("transcription worker queue is full")]
    Overloaded,
    /// Speech worker panicked during model loading or decoding.
    #[error("transcription worker panicked")]
    WorkerPanicked,
    /// Speech worker exceeded the startup timeout while loading its model.
    #[error("{worker} transcription worker startup timed out")]
    StartupTimedOut {
        /// `"interim"` or `"final"`.
        worker: &'static str,
    },
    /// Both interim and final speech workers failed during startup.
    #[error("multiple transcription workers failed during startup")]
    StartupBothFailed {
        /// Individual worker startup errors.
        failures: Vec<SpeechError>,
    },
    /// A speech worker had panicked when joined during shutdown.
    #[error("transcription worker panicked during shutdown")]
    ShutdownPanicked,
}

impl SpeechError {
    pub(crate) fn invalid_config(reason: impl Into<String>) -> Self {
        Self::InvalidConfig {
            reason: reason.into(),
        }
    }

    pub(crate) fn detector_load(reason: impl Into<String>) -> Self {
        Self::DetectorLoad {
            reason: reason.into(),
        }
    }

    pub(crate) fn detector_classify(reason: impl Into<String>) -> Self {
        Self::DetectorClassify {
            reason: reason.into(),
        }
    }

    pub(crate) fn backend_init(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::BackendInit(Box::new(source))
    }

    pub(crate) fn model_load(
        path: PathBuf,
        source: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::ModelLoad {
            path,
            source: Box::new(source),
        }
    }

    pub(crate) fn inference(source: impl std::error::Error + Send + Sync + 'static) -> Self {
        Self::Inference(Box::new(source))
    }
}

/// Realtime audio validation and session state errors mapped into OpenAI
/// Realtime `error` events or fatal close frames.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SessionError {
    #[error("audio must be canonical padded Base64")]
    InvalidBase64(#[source] base64::DecodeError),
    #[error("decoded audio exceeds the {max_bytes} byte append limit")]
    AppendTooLarge { max_bytes: usize },
    #[error("audio ended with an incomplete PCM16 sample")]
    IncompletePcm16Sample,
    #[error(
        "audio buffer exceeds {maximum_seconds} seconds: {retained_ms} ms retained, {requested_ms} ms requested"
    )]
    BufferTooLong {
        maximum_seconds: usize,
        retained_ms: usize,
        requested_ms: usize,
    },
    #[error("committed audio must be at least {minimum_ms} milliseconds")]
    CommitTooShort { minimum_ms: usize },
    #[error("the canceled interim task join capacity is reached")]
    CancelJoinAtCapacity,
    #[error("a canceled interim task failed while joining")]
    CanceledTaskFailed,
    #[error("an append's task failed")]
    AppendTaskFailed,
    #[error("there is no uncommitted input")]
    NoInput,
    #[error("the committed realtime item limit is reached")]
    CommittedItemsAtCapacity,
    #[error("transcription failed")]
    Inference(#[source] SpeechError),
    #[error("{0}")]
    PendingPrecommitFailure(Arc<TakeFailure>),
    #[error("the committed item has no active finalization")]
    ItemNotFinalizing,
    #[error("committed item finalization task failed")]
    ItemFinalizationTask(#[source] tokio::task::JoinError),
    #[error("the committed item already reached a terminal outcome")]
    MailboxTerminalAlreadySet,
    #[error("the committed item is not active")]
    MailboxUnknownItem,
}

#[cfg(test)]
impl PartialEq for SessionError {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::InvalidBase64(a), Self::InvalidBase64(b)) => a == b,
            (Self::AppendTooLarge { max_bytes: a }, Self::AppendTooLarge { max_bytes: b })
            | (Self::CommitTooShort { minimum_ms: a }, Self::CommitTooShort { minimum_ms: b }) => {
                a == b
            }
            (Self::IncompletePcm16Sample, Self::IncompletePcm16Sample)
            | (Self::CancelJoinAtCapacity, Self::CancelJoinAtCapacity)
            | (Self::CanceledTaskFailed, Self::CanceledTaskFailed)
            | (Self::AppendTaskFailed, Self::AppendTaskFailed)
            | (Self::NoInput, Self::NoInput)
            | (Self::CommittedItemsAtCapacity, Self::CommittedItemsAtCapacity)
            | (Self::ItemNotFinalizing, Self::ItemNotFinalizing)
            | (Self::MailboxTerminalAlreadySet, Self::MailboxTerminalAlreadySet)
            | (Self::MailboxUnknownItem, Self::MailboxUnknownItem) => true,
            (
                Self::BufferTooLong {
                    maximum_seconds: left_max,
                    retained_ms: left_retained,
                    requested_ms: left_requested,
                },
                Self::BufferTooLong {
                    maximum_seconds: right_max,
                    retained_ms: right_retained,
                    requested_ms: right_requested,
                },
            ) => {
                left_max == right_max
                    && left_retained == right_retained
                    && left_requested == right_requested
            }
            _ => false,
        }
    }
}
