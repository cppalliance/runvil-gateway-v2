//! The test-only stand-in for the speech runtime (PLAN-32.md question 9,
//! R-49). A test build started with
//! `RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN=<runtime zip's sha256>,<voice-activity file's sha256>`
//! checks those two files against these pins instead of the fixed ones,
//! and runs a scripted decoder and a loudness detector instead of opening
//! the runtime (the speech load, [`super::load`]). A release build never reads the
//! switch, and the scripted parts are not in it.

/// The test-only switch (R-49).
#[cfg(debug_assertions)]
const VARIABLE: &str = "RUNVIL_GATEWAY_TEST_SPEECH_STAND_IN";

/// The stand-in's pins, lowercase.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pins {
    /// The stand-in runtime zip's SHA-256.
    pub(crate) runtime: String,
    /// The stand-in voice-activity file's SHA-256.
    pub(crate) voice_activity: String,
}

/// The stand-in's pins when this is a test build started with the switch;
/// `None` otherwise, and always in a release build.
pub(crate) fn pins() -> Option<Pins> {
    #[cfg(debug_assertions)]
    let value = std::env::var(VARIABLE).ok();
    #[cfg(not(debug_assertions))]
    let value: Option<String> = None;
    pins_of(value.as_deref(), cfg!(debug_assertions))
}

/// The pins `value` names (two SHA-256s, a comma between): only in a test
/// build (`test_build`), and only when both are 64 hexadecimal digits.
fn pins_of(value: Option<&str>, test_build: bool) -> Option<Pins> {
    if !test_build {
        return None;
    }
    let (runtime, voice_activity) = value?.split_once(',')?;
    let pin = |text: &str| {
        let text = text.trim();
        (text.len() == 64 && text.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then(|| text.to_ascii_lowercase())
    };
    Some(Pins {
        runtime: pin(runtime)?,
        voice_activity: pin(voice_activity)?,
    })
}

#[cfg(debug_assertions)]
use crate::speech::engine::{
    DecodeMode, DecodeOutput, DecodeRequest, Decoder, DetectorError, EnergyDetector, EnginePolicy,
    ModelFactory, SpeechDetector, TranscribeError,
};
#[cfg(debug_assertions)]
use crate::speech::runtime::SileroSource;
#[cfg(debug_assertions)]
use serde::Deserialize;
#[cfg(debug_assertions)]
use std::path::{Path, PathBuf};
#[cfg(debug_assertions)]
use std::sync::atomic::Ordering;
#[cfg(debug_assertions)]
use std::time::{Duration, Instant};

/// How often a delayed pass checks whether it was cancelled.
#[cfg(debug_assertions)]
const DELAY_STEP: Duration = Duration::from_millis(10);

/// One speech model's script.
#[cfg(debug_assertions)]
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Script {
    words: Vec<String>,
    #[serde(default)]
    delay_ms: u64,
    #[serde(default)]
    fail: Option<String>,
}

/// Makes the stand-in decoders from the speech models' scripts.
#[cfg(debug_assertions)]
#[derive(Debug)]
pub(crate) struct StandInFactory {
    interim: PathBuf,
    final_model: Option<PathBuf>,
}

#[cfg(debug_assertions)]
impl StandInFactory {
    /// The interim model's script and the final one's (none: the interim
    /// script again, as S-23.3's interim-only profile).
    pub(crate) fn new(interim: PathBuf, final_model: Option<PathBuf>) -> Self {
        Self {
            interim,
            final_model,
        }
    }
}

#[cfg(debug_assertions)]
impl ModelFactory for StandInFactory {
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        let path = match (mode, &self.final_model) {
            (DecodeMode::Final, Some(path)) => path,
            _ => &self.interim,
        };
        let script =
            read(path).map_err(|source| TranscribeError::load_model(path.clone(), source))?;
        Ok(Box::new(StandInDecoder(script)))
    }
}

#[cfg(debug_assertions)]
fn read(path: &Path) -> Result<Script, std::io::Error> {
    let text = std::fs::read_to_string(path)?;
    serde_json::from_str(&text).map_err(std::io::Error::other)
}

/// One stand-in decoder.
#[cfg(debug_assertions)]
#[derive(Debug)]
struct StandInDecoder(Script);

#[cfg(debug_assertions)]
impl Decoder for StandInDecoder {
    fn decode(&mut self, request: DecodeRequest) -> Result<DecodeOutput, TranscribeError> {
        let cancelled = || {
            request
                .cancellation()
                .is_some_and(|flag| flag.load(Ordering::Acquire))
        };
        if cancelled() {
            return Err(failure("decode cancelled before the stand-in started"));
        }
        let (started, delay) = (Instant::now(), Duration::from_millis(self.0.delay_ms));
        while started.elapsed() < delay {
            // Short steps, so a stop ends the wait as whisper's abort does.
            if cancelled() {
                return Err(failure("decode cancelled during the stand-in's delay"));
            }
            std::thread::sleep(DELAY_STEP.min(delay.saturating_sub(started.elapsed())));
        }
        if let Some(message) = &self.0.fail {
            return Err(failure(message));
        }
        let heard = request.samples().len() / EnginePolicy::SAMPLE_RATE;
        let words = self.0.words.iter().take(heard);
        Ok(DecodeOutput::new(
            words.map(String::as_str).collect::<Vec<_>>().join(" "),
        ))
    }
}

#[cfg(debug_assertions)]
fn failure(message: &str) -> TranscribeError {
    TranscribeError::inference(std::io::Error::other(message.to_owned()))
}

/// The stand-in's voice-activity "model": any file there; speech is heard
/// by loudness.
#[cfg(debug_assertions)]
#[derive(Debug, Clone, Copy)]
pub(crate) struct Loudness;

#[cfg(debug_assertions)]
impl SileroSource for Loudness {
    fn load(&self, model: &Path) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        if !model.is_file() {
            return Err(DetectorError::load(format!(
                "no stand-in voice-activity file at {}",
                model.display()
            )));
        }
        Ok(Box::new(EnergyDetector))
    }
}

#[cfg(test)]
#[path = "stand_in-tests.rs"]
mod tests;
