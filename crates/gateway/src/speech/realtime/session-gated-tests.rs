//! Interim passes that follow the detector's speech (S-23.7): each window
//! ends at the speech tail, a window holding no new speech is skipped, an
//! empty interim text changes nothing, and a plain session gets agreed
//! deltas before its commit. Ported from Vinnie's
//! `session/route-tests-interim.rs` and
//! `tests/it/realtime_session/interim.rs`.

use crate::speech::engine::ScriptedDecoder;
use crate::speech::engine::ScriptedDetector;
use crate::speech::engine::ScriptedModelFactory;
use crate::speech::realtime::session::Session;
use crate::speech::realtime::session::fixture::HYPOTHESIS;
use crate::speech::realtime::session::fixture::encoded;
use crate::speech::realtime::session::fixture::finish;
use crate::speech::realtime::session::fixture::on;
use crate::speech::realtime::session::fixture::runtime;
use crate::speech::realtime::session::fixture::runtime_with;
use crate::speech::realtime::session::sample_millis;
use crate::speech::runtime::Runtime;
use crate::speech::segment::FRAME_SAMPLES;
use crate::speech::take::SPEECH_TAIL_SAMPLES;
use base64::Engine as _;
use serde_json::Value;
use std::ops::Range;
const fn at(frames: usize) -> u64 {
    (frames * FRAME_SAMPLES) as u64
}

/// A hypothesis session on a scripted runtime whose take hears speech
/// only where its detector's script says.
struct Gated {
    runtime: Runtime,
    session: Session,
    interim: ScriptedDecoder,
    detector: ScriptedDetector,
    appended: u64,
}

impl Gated {
    /// `transcripts` are the interim passes' texts, in order.
    fn new(speech: &[Range<u64>], transcripts: &[&str]) -> Self {
        let interim = ScriptedDecoder::default();
        for transcript in transcripts {
            interim.push_text(*transcript);
        }
        let factory =
            ScriptedModelFactory::new(interim.clone()).with_final(ScriptedDecoder::default());
        let runtime = runtime_with(factory, std::sync::Arc::default(), Vec::new(), 15);
        let mut session = on(&runtime);
        let update = serde_json::json!({
            "type": "session.update",
            "session": {"type": "transcription", "include": [HYPOTHESIS]}
        });
        session.update_text(&update.to_string()).unwrap();
        let runs = speech.iter().map(|run| {
            let [start, end] = [run.start, run.end].map(|sample| usize::try_from(sample).unwrap());
            (start, end)
        });
        Self {
            runtime,
            session,
            interim,
            detector: ScriptedDetector::new(runs),
            appended: 0,
        }
    }

    /// Appends silent audio until the take holds `through` samples, so only
    /// the detector decides speech (three 24 kHz samples become two).
    fn append_through(&mut self, through: u64) {
        let input = usize::try_from((through - self.appended) / 2 * 3).unwrap();
        let payload = base64::engine::general_purpose::STANDARD.encode(vec![0_u8; input * 2]);
        self.session
            .append_detecting(&payload, Box::new(self.detector.clone()))
            .unwrap();
        self.appended = through;
    }

    /// Appends through `through`, runs one interim tick and reaps its pass.
    /// The window's span in milliseconds, or `None` when nothing was decoded.
    async fn tick(&mut self, through: u64) -> Option<(u64, u64)> {
        self.append_through(through);
        let decodes = self.interim.requests().len();
        self.session.schedule_interim().unwrap();
        let event = self.session.finish_interim().await.unwrap();
        self.session.catch_up_interim().unwrap();
        let event = event.map(|event| serde_json::to_value(event).unwrap());
        let requests = self.interim.requests();
        let [request] = requests.get(decodes..).unwrap_or_default() else {
            assert!(event.is_none(), "an event without a pass: {event:?}");
            return None;
        };
        let (start, end) = span(event.as_ref()).expect("every scripted text is shown");
        assert_eq!(
            sample_millis(request.samples().len() as u64),
            end - start,
            "the hypothesis spans the decoded window"
        );
        Some((start, end))
    }
}

fn window_to(end: u64) -> (u64, u64) {
    (0, sample_millis(end))
}

fn span(event: Option<&Value>) -> Option<(u64, u64)> {
    let event = event?;
    let field = |name: &str| event[name].as_u64().unwrap();
    Some((field("audio_start_ms"), field("audio_end_ms")))
}

#[tokio::test]
async fn s23_7_interim_passes_follow_speech_through_its_tail_and_stop_in_silence() {
    let mut gated = Gated::new(
        &[0..at(40), at(100)..at(130)],
        &[
            "alpha",
            "alpha beta",
            "alpha beta",
            "alpha beta",
            "alpha beta gamma",
        ],
    );
    assert_eq!(gated.tick(at(30)).await, Some(window_to(at(30))));
    assert_eq!(gated.tick(at(40)).await, Some(window_to(at(40))));
    let half_tail = at(40) + SPEECH_TAIL_SAMPLES / 2;
    assert_eq!(
        gated.tick(half_tail).await,
        Some(window_to(half_tail)),
        "a window ends at the buffer's end while the speech tail arrives"
    );
    assert_eq!(
        gated.tick(at(60)).await,
        Some(window_to(at(40) + SPEECH_TAIL_SAMPLES)),
        "the whole tail is decoded once more"
    );
    assert_eq!(gated.tick(at(70)).await, None, "silence decodes nothing");
    assert_eq!(gated.tick(at(95)).await, None, "silence decodes nothing");
    assert_eq!(
        gated.tick(at(110)).await,
        Some(window_to(at(110))),
        "new speech resumes"
    );
    finish(gated.runtime, gated.session).await;
}

#[tokio::test]
async fn s23_7_a_take_that_has_heard_no_speech_decodes_nothing() {
    let mut gated = Gated::new(&[], &["you"]);
    assert_eq!(gated.tick(at(60)).await, None);
    assert_eq!(gated.tick(at(120)).await, None);
    finish(gated.runtime, gated.session).await;
}

const SNAPSHOT_FIELDS: [&str; 7] = [
    "revision",
    "transcript",
    "finalized",
    "agreed",
    "tentative",
    "audio_start_ms",
    "audio_end_ms",
];

fn hypothesis_session(interim: &ScriptedDecoder) -> (Runtime, Session) {
    let runtime = runtime(interim, &ScriptedDecoder::default());
    let mut session = on(&runtime);
    let update = crate::speech::realtime::session::fixture::update("", true);
    session.update_text(&update).unwrap();
    (runtime, session)
}

/// Appends `seconds` of loud 24 kHz audio, runs one interim pass and
/// gives its hypothesis's fields.
async fn speak_then_decode(session: &mut Session, seconds: usize) -> Option<Value> {
    let second = encoded(&vec![16_384; 24_000]);
    for _ in 0..seconds {
        session.append_base64(&second).unwrap();
    }
    session.schedule_interim().unwrap();
    let event = serde_json::to_value(session.finish_interim().await.unwrap()?).unwrap();
    Some(
        SNAPSHOT_FIELDS
            .iter()
            .map(|field| ((*field).to_owned(), event[*field].clone()))
            .collect(),
    )
}

#[tokio::test]
async fn s23_7_an_empty_interim_text_leaves_the_hypothesis_and_agreement_unchanged() {
    let interim = ScriptedDecoder::default();
    for text in ["alpha beta", "", "alpha beta"] {
        interim.push_text(text);
    }
    let (runtime, mut session) = hypothesis_session(&interim);
    let first = speak_then_decode(&mut session, 1).await.unwrap();
    assert_eq!(speak_then_decode(&mut session, 1).await, None);
    assert_eq!(interim.requests().len(), 2, "the empty pass was decoded");
    let after = speak_then_decode(&mut session, 1).await.unwrap();
    finish(runtime, session).await;

    let control_interim = ScriptedDecoder::default();
    for text in ["alpha beta", "alpha beta"] {
        control_interim.push_text(text);
    }
    let (runtime, mut control) = hypothesis_session(&control_interim);
    assert_eq!(speak_then_decode(&mut control, 1).await, Some(first));
    let expected = speak_then_decode(&mut control, 2).await.unwrap();
    assert_eq!(after, expected, "as if the empty pass never came");
    assert_eq!(after["agreed"], "alpha beta");
    finish(runtime, control).await;
}

#[tokio::test]
async fn s23_1_a_plain_session_gets_agreed_deltas_before_commit() {
    let interim = ScriptedDecoder::default();
    for text in ["alpha beta gamma", "alpha beta gamma"] {
        interim.push_text(text);
    }
    let runtime = runtime(&interim, &ScriptedDecoder::default());
    let mut session = on(&runtime);
    let second = encoded(&vec![16_384; 24_000]);
    session.append_base64(&second).unwrap();
    session.schedule_interim().unwrap();
    assert!(
        session.finish_interim().await.unwrap().is_none(),
        "tentative text sends nothing"
    );
    session.append_base64(&second).unwrap();
    session.schedule_interim().unwrap();
    let delta = session.finish_interim().await.unwrap().unwrap();
    let delta = serde_json::to_value(delta).unwrap();
    let input = session.input().unwrap();
    assert!(!input.snapshot().include_hypothesis());
    assert_eq!(
        delta["type"],
        "conversation.item.input_audio_transcription.delta"
    );
    assert_eq!(delta["item_id"], input.item_id());
    assert_eq!(delta["delta"], "alpha", "the last two agreed words wait");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_1_the_hypothesis_event_comes_only_when_the_session_asks_for_it() {
    for include in [false, true] {
        let interim = ScriptedDecoder::default();
        interim.push_text("alpha beta");
        let runtime = runtime(&interim, &ScriptedDecoder::default());
        let mut session = on(&runtime);
        let update = crate::speech::realtime::session::fixture::update("", include);
        session.update_text(&update).unwrap();
        session
            .append_base64(&encoded(&vec![16_384; 24_000]))
            .unwrap();
        session.schedule_interim().unwrap();
        let event = session.finish_interim().await.unwrap();
        let kind = event.map(|event| serde_json::to_value(event).unwrap()["type"].clone());
        let expected =
            include.then(|| Value::from("conversation.item.input_audio_transcription.hypothesis"));
        assert_eq!(kind, expected, "include: {include}");
        finish(runtime, session).await;
    }
}
