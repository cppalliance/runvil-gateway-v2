//! A take opens its own Silero detector from its runtime, and fails when
//! its detector does. (That a runtime whose detector does not open is
//! refused is 20.5's `s23_5_a_runtime_whose_detector_does_not_load_is_refused`.)

use super::Take;
use super::TakeFailure;
use super::TakeState;
use crate::speech::engine::DetectorError;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ScriptedDecoder;
use crate::speech::engine::ScriptedDetector;
use crate::speech::engine::ScriptedModelFactory;
use crate::speech::engine::SpeechDetector;
use crate::speech::runtime::Lease;
use crate::speech::runtime::Runtime;
use crate::speech::runtime::Silero;
use crate::speech::runtime::SileroSource;
use crate::speech::runtime::SpeechRuntime;
use crate::speech::segment::FRAME_SAMPLES;
use crate::speech::whisper::logged;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
const FRAME: usize = FRAME_SAMPLES;
const LOUD: f32 = 0.05;

/// A Silero source handing out `detector`, which fails to open from the
/// zero-based load `failing_from` on, recording every model it opens.
#[derive(Debug)]
struct ScriptedSilero {
    detector: ScriptedDetector,
    failing_from: Option<usize>,
    loaded: Mutex<Vec<PathBuf>>,
}

impl ScriptedSilero {
    fn new(detector: ScriptedDetector) -> Arc<Self> {
        Arc::new(Self {
            detector,
            failing_from: None,
            loaded: Mutex::default(),
        })
    }

    fn failing_from(load: usize) -> Arc<Self> {
        Arc::new(Self {
            detector: ScriptedDetector::default(),
            failing_from: Some(load),
            loaded: Mutex::default(),
        })
    }

    fn loads(&self) -> usize {
        self.loaded.lock().unwrap().len()
    }
}

impl SileroSource for ScriptedSilero {
    fn load(&self, model: &Path) -> Result<Box<dyn SpeechDetector>, DetectorError> {
        let mut loaded = self.loaded.lock().unwrap();
        loaded.push(model.to_owned());
        if self.failing_from.is_some_and(|from| loaded.len() > from) {
            return Err(DetectorError::load("scripted load failure"));
        }
        Ok(Box::new(self.detector.clone()))
    }
}

/// A published runtime whose takes open their detector through `source`,
/// and one session's borrow of it.
fn lease(source: Arc<ScriptedSilero>) -> (Runtime, Lease) {
    // The scripted source opens no file.
    let model = PathBuf::from("silero.bin");
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default())
        .with_final(ScriptedDecoder::default());
    let built = SpeechRuntime::build(
        factory,
        EnginePolicy::new(15, 500, false).unwrap(),
        Vec::new(),
        Silero::new(model, source),
    )
    .unwrap();
    let runtime = Runtime::default();
    assert!(runtime.publish(built));
    let lease = runtime.active().unwrap();
    (runtime, lease)
}

fn speech_end(take: &Take) -> Option<u64> {
    TakeState::lock(&take.state.segmenter).speech_end()
}

fn warnings(log: &str) -> Vec<&str> {
    log.lines().filter(|line| line.contains("WARN")).collect()
}

#[tokio::test]
async fn s23_7_a_take_classifies_with_the_silero_detector_its_runtime_loads() {
    let detector = ScriptedDetector::new([(0, 2 * FRAME)]);
    let source = ScriptedSilero::new(detector.clone());
    let (_runtime, lease) = lease(Arc::clone(&source));
    let take = Take::new(Vec::new(), lease).expect("the take's detector opens");

    take.append(vec![LOUD; 4 * FRAME]).expect("audio appends");

    assert_eq!(
        source.loads(),
        2,
        "the runtime's load proves the model, then the take opens its own"
    );
    assert_eq!(
        speech_end(&take),
        Some(2 * FRAME as u64),
        "Silero hears speech only where its script says, however loud the audio"
    );
    assert_eq!(detector.chunk_starts(), [0, FRAME, 2 * FRAME, 3 * FRAME]);
    assert!(take.pending_failure().is_none(), "nothing failed");
}

#[tokio::test]
async fn s23_7_a_take_whose_detector_does_not_open_does_not_start() {
    let source = ScriptedSilero::failing_from(1);
    let (_runtime, lease) = lease(Arc::clone(&source));
    let mut result = None;

    let log = logged(|| result = Some(Take::new(Vec::new(), lease)));

    let error = result.unwrap().expect_err("the take does not start");
    assert!(
        error.to_string().contains("scripted load failure"),
        "the error names the cause: {error}"
    );
    let warnings = warnings(&log);
    assert_eq!(warnings.len(), 1, "one warning: {log}");
    assert!(warnings[0].contains("scripted load failure"), "{log}");
    assert_eq!(
        source.loads(),
        2,
        "the runtime's load proved the model, then the take tried its own"
    );
}

#[tokio::test]
async fn s23_7_a_mid_take_detector_error_fails_the_take_keeps_finalized_text_and_classifies_nothing_after()
 {
    let detector = ScriptedDetector::new([(0, 2 * FRAME)]).with_failure_at(2);
    let (_runtime, lease) = lease(ScriptedSilero::new(detector.clone()));
    let take = Take::new(Vec::new(), lease).expect("the take's detector opens");
    let log = logged(|| take.append(vec![LOUD; 2 * FRAME]).expect("audio appends"));
    take.record_finalized_through("Ask not.", Some(2 * FRAME as u64));
    assert!(take.pending_failure().is_none(), "nothing has failed yet");
    assert!(warnings(&log).is_empty(), "nothing is logged yet: {log}");

    let log = logged(|| {
        take.append(vec![LOUD; 4 * FRAME])
            .expect("the append the detector fails on still appends");
        take.append(vec![LOUD; 2 * FRAME])
            .expect("later audio appends");
    });

    let warnings = warnings(&log);
    assert_eq!(warnings.len(), 1, "one warning: {log}");
    assert!(
        warnings[0].contains("scripted detector failure at chunk 2"),
        "{log}"
    );
    let failure = take
        .pending_failure()
        .expect("the detector error fails the take");
    assert!(
        matches!(failure.as_ref(), TakeFailure::Detector(_)),
        "{failure:?}"
    );
    assert!(
        failure
            .to_string()
            .contains("scripted detector failure at chunk 2"),
        "the failure names the cause: {failure}"
    );
    assert_eq!(
        take.finalized(),
        "Ask not.",
        "text finalized before the error stays"
    );
    assert_eq!(
        detector.chunk_starts(),
        [0, FRAME, 2 * FRAME],
        "the detector is never asked again once it fails"
    );
    assert_eq!(
        speech_end(&take),
        Some(2 * FRAME as u64),
        "no chunk after the error is classified by loudness, however loud"
    );
}
