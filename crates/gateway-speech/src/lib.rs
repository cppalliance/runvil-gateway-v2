//! Layer 1 speech-to-text engine (`whisper.cpp` dynamic FFI, Silero VAD
//! segmentation, rolling interim/final take transcription, and transport-agnostic
//! OpenAI Realtime session state machine) for `runvil-gateway`.
//!
//! Depends only on `gateway-platform` in the workspace and exposes a single
//! flat facade over private internal modules.

mod admission;
mod audio;
mod backend;
mod engine;
mod error;
mod prompt;
mod realtime;
mod realtime_registry;
mod runtime;
mod segment;
#[cfg(any(test, feature = "test-support", debug_assertions))]
mod stand_in;
mod take;
mod whisper;

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

pub use self::error::SpeechError;
pub use self::realtime::{
    CloseReason, RealtimeSession, accepted as realtime_query_accepted,
    wire::OutgoingEvent as ServerEvent,
};
pub use self::realtime_registry::{
    Registration as SessionRegistration, Registry as SessionRegistry,
};
pub use self::runtime::{Lease, Runtime, RuntimeConfig, SpeechRuntime as StartedRuntime};

#[cfg(any(test, feature = "test-support", debug_assertions))]
#[doc(hidden)]
pub mod test_support {
    pub use crate::realtime::test_session_internal_close;
    pub use crate::runtime::start_stand_in;
    pub use crate::stand_in::{Pins as StandInPins, pins as stand_in_pins};
}
