//! What the session tests share: PCM16 audio as base64, a `session.update`,
//! and sessions on a published runtime of 20.4's scripted decoders.

use super::Session;
use crate::speech::engine::DetectorError;
use crate::speech::engine::EnergyDetector;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ScriptedDecoder;
use crate::speech::engine::ScriptedDetector;
use crate::speech::engine::ScriptedModelFactory;
use crate::speech::engine::SpeechDetector;
use crate::speech::realtime::Registry;
use crate::speech::runtime::Runtime;
use crate::speech::runtime::Silero;
use crate::speech::runtime::SileroSource;
use crate::speech::runtime::SpeechRuntime;
use base64::Engine as _;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
pub(crate) const HYPOTHESIS: &str = "item.input_audio_transcription.hypothesis";

/// `samples` as base64 PCM16.
pub(crate) fn encoded(samples: &[i16]) -> String {
    let bytes = samples
        .iter()
        .flat_map(|sample| sample.to_le_bytes())
        .collect::<Vec<_>>();
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

/// A `session.update` with `prompt`, asking for the hypothesis event when
/// `include`.
pub(crate) fn update(prompt: &str, include: bool) -> String {
    let include = if include {
        vec![HYPOTHESIS]
    } else {
        Vec::new()
    };
    serde_json::json!({
        "type": "session.update",
        "session": {
            "type": "transcription",
            "audio": {"input": {"transcription": {"prompt": prompt}}},
            "include": include
        }
    })
    .to_string()
}

/// A session on its own runtime of decoders that give no text, hearing
/// speech by loudness; the runtime goes with the session. Call it inside
/// the Tokio runtime (a take starts a task).
pub(crate) fn session() -> Session {
    let none = ScriptedDecoder::default();
    on(&runtime(&none, &none))
}

/// The voice-activity source of a scripted runtime: `detector`'s script,
/// or loudness without one, failing from the load numbered `fail_from`
/// (the runtime's own check is load 0).
#[derive(Debug, Default)]
pub(crate) struct Source {
    detector: Option<ScriptedDetector>,
    fail_from: Option<usize>,
    loads: AtomicUsize,
    failure: Mutex<String>,
}

impl Source {
    pub(crate) fn scripted(detector: ScriptedDetector) -> Arc<Self> {
        Arc::new(Self {
            detector: Some(detector),
            ..Self::default()
        })
    }

    pub(crate) fn failing_from(load: usize, message: &str) -> Arc<Self> {
        Arc::new(Self {
            fail_from: Some(load),
            failure: Mutex::new(message.to_owned()),
            ..Self::default()
        })
    }
}

impl SileroSource for Source {
    fn load(&self, _model: &Path) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        let load = self.loads.fetch_add(1, Ordering::SeqCst);
        if self.fail_from.is_some_and(|from| load >= from) {
            let message = self.failure.lock().expect("the message").clone();
            return Err(DetectorError::load(message));
        }
        Ok(match &self.detector {
            Some(detector) => Box::new(detector.clone()),
            None => Box::new(EnergyDetector),
        })
    }
}

/// A published runtime of `factory`'s decoders: a 15-second window every
/// 500 ms, speech heard by `source`, `vocabulary` as `[stt] vocabulary`.
pub(crate) fn runtime_with(
    factory: ScriptedModelFactory,
    source: Arc<Source>,
    vocabulary: Vec<String>,
    window_seconds: u64,
) -> Runtime {
    let policy = EnginePolicy::new(window_seconds, 500, false).expect("the policy holds");
    let silero = Silero::new(PathBuf::from("silero.bin"), source);
    let built = SpeechRuntime::build(factory, policy, vocabulary, silero).expect("it starts");
    let runtime = Runtime::default();
    assert!(runtime.publish(built));
    runtime
}

/// A published runtime of `interim` and `accurate`, hearing speech by
/// loudness.
pub(crate) fn runtime(interim: &ScriptedDecoder, accurate: &ScriptedDecoder) -> Runtime {
    let factory = ScriptedModelFactory::new(interim.clone()).with_final(accurate.clone());
    runtime_with(factory, Arc::new(Source::default()), Vec::new(), 15)
}

/// A session on `runtime`.
pub(crate) fn on(runtime: &Runtime) -> Session {
    let place = Registry::default().register().expect("a place is free");
    Session::new(place, runtime.active().expect("the runtime lends"))
}

/// Ends `session`, then the runtime's workers.
pub(crate) async fn finish(runtime: Runtime, session: Session) {
    drop(session);
    tokio::task::spawn_blocking(move || runtime.shutdown())
        .await
        .expect("the runtime stops");
}
