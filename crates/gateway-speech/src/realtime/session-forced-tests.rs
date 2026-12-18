//! Continuous speech in one item (S-23.7): an accurate boundary every 10
//! seconds, each next pass repeating the 8 seconds before it, lined up
//! into one text at commit. Ported from Vinnie's
//! `tests/it/realtime_forced_windows.rs`.

use super::Session;
use super::SessionError;
use super::fixture::encoded;
use super::fixture::finish;
use super::fixture::on;
use super::fixture::runtime;
use crate::engine::ScriptedDecoder;
use crate::realtime::ItemResult;
use crate::runtime::Runtime;
use std::time::Duration;
use std::time::Instant;
const WAIT: Duration = Duration::from_secs(5);
/// The 24 kHz input that becomes one forced stride, 313 frames of 512.
const INPUT_SAMPLES_PER_STRIDE: usize = 240_384;
const FIRST_FORCED_SAMPLES: usize = 160_256;
const LATER_FORCED_SAMPLES: usize = FIRST_FORCED_SAMPLES + 16_000 * 8;

fn speech_samples(samples: usize) -> String {
    encoded(&vec![8_192; samples])
}

fn stride() -> String {
    speech_samples(INPUT_SAMPLES_PER_STRIDE)
}

fn scripted(accurate: &ScriptedDecoder) -> (Runtime, Session) {
    let runtime = runtime(&ScriptedDecoder::default(), accurate);
    let session = on(&runtime);
    (runtime, session)
}

/// Waits until `count` accurate passes have run and the take has none
/// waiting.
async fn wait_for_decodes(session: &Session, accurate: &ScriptedDecoder, count: usize) {
    tokio::time::timeout(WAIT, async {
        while accurate.requests().len() < count
            || session.input().unwrap().take().pending_final_segments() > 0
        {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the accurate passes run");
}

/// Appends `payload` once the passes have released enough audio.
async fn append_after_release(session: &mut Session, payload: &str) {
    let deadline = Instant::now() + WAIT;
    loop {
        match session.append_base64(payload) {
            Ok(()) => return,
            Err(SessionError::BufferTooLong { .. }) if Instant::now() < deadline => {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
            Err(error) => panic!("the append goes once audio is released: {error}"),
        }
    }
}

async fn completed(session: &mut Session) -> (String, String, f64) {
    let item_id = session.commit().expect("the one input commits").item_id;
    session.finish_finalization(&item_id).await.unwrap();
    let results = session.drain_results();
    let [
        ItemResult::Completed {
            item_id,
            transcript,
            seconds,
        },
    ] = results.as_slice()
    else {
        panic!("one completed item: {results:?}");
    };
    (item_id.clone(), transcript.clone(), *seconds)
}

#[tokio::test]
async fn s23_7_one_item_lines_up_its_forced_windows() {
    let accurate = ScriptedDecoder::default();
    accurate.push_text("alpha beta ECHO, now");
    accurate.push_text("echo now revised ending");
    accurate.push_text("revised ending final words");
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&stride()).unwrap();
    let provisional = session.input().unwrap().item_id().to_owned();
    wait_for_decodes(&session, &accurate, 1).await;
    append_after_release(&mut session, &stride()).await;
    assert_eq!(session.input().unwrap().item_id(), provisional);
    wait_for_decodes(&session, &accurate, 2).await;
    append_after_release(&mut session, &stride()).await;
    wait_for_decodes(&session, &accurate, 3).await;

    let (item_id, transcript, seconds) = completed(&mut session).await;
    assert_eq!(item_id, provisional);
    assert_eq!(transcript, "alpha beta echo now revised ending final words");
    assert!((seconds - 30.048).abs() < 1e-9, "{seconds}");
    let requests = accurate.requests();
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].samples().len(), FIRST_FORCED_SAMPLES);
    assert_eq!(requests[1].samples().len(), LATER_FORCED_SAMPLES);
    assert_eq!(requests[2].samples().len(), LATER_FORCED_SAMPLES);
    assert!(
        requests
            .iter()
            .all(|request| request.finalized().is_empty())
    );
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_five_unaligned_forced_overlaps_stay_one_healthy_item() {
    let accurate = ScriptedDecoder::default();
    let windows = (0..6)
        .map(|window| {
            (0..if window == 0 { 10 } else { 18 })
                .map(|token| format!("w{window}t{token}"))
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect::<Vec<_>>();
    for window in &windows {
        accurate.push_text(window);
    }
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&stride()).unwrap();
    wait_for_decodes(&session, &accurate, 1).await;
    let provisional = session.input().unwrap().item_id().to_owned();
    for count in 2..=6 {
        append_after_release(&mut session, &stride()).await;
        wait_for_decodes(&session, &accurate, count).await;
        assert_eq!(session.input().unwrap().item_id(), provisional);
        assert!(session.input().unwrap().pending_failure().is_none());
    }

    let (item_id, transcript, _) = completed(&mut session).await;
    assert_eq!(item_id, provisional);
    let mut expected = windows[0]
        .split_whitespace()
        .take(2)
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for window in &windows[1..5] {
        expected.extend(window.split_whitespace().take(10).map(str::to_owned));
    }
    expected.extend(windows[5].split_whitespace().map(str::to_owned));
    assert_eq!(
        transcript,
        expected.join(" "),
        "estimated windows are in order, with no gap and no whole window twice"
    );
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_a_stop_before_the_first_boundary_decodes_only_the_rest() {
    let accurate = ScriptedDecoder::default();
    accurate.push_text("before cut");
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&speech_samples(24_000 * 9)).unwrap();
    let (_, transcript, _) = completed(&mut session).await;
    assert_eq!(accurate.requests().len(), 1);
    assert_eq!(accurate.requests()[0].samples().len(), 16_000 * 9);
    assert_eq!(transcript, "before cut");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_a_stop_exactly_on_the_boundary_does_not_decode_the_overlap_twice() {
    let accurate = ScriptedDecoder::default();
    accurate.push_text("exact cut");
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&stride()).unwrap();
    let (_, transcript, _) = completed(&mut session).await;
    assert_eq!(accurate.requests().len(), 1);
    assert_eq!(transcript, "exact cut");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_a_stop_after_the_boundary_lines_up_the_overlapping_rest() {
    let accurate = ScriptedDecoder::default();
    accurate.push_text("alpha trusted OVERLAP");
    accurate.push_text("trusted overlap terminal");
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&stride()).unwrap();
    session.append_base64(&speech_samples(24_000 * 2)).unwrap();
    let (_, transcript, _) = completed(&mut session).await;
    let requests = accurate.requests();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests[1].samples().len(), 16_000 * 10);
    assert_eq!(transcript, "alpha trusted overlap terminal");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_the_first_natural_boundary_after_a_forced_one_lines_it_up() {
    let accurate = ScriptedDecoder::default();
    accurate.push_text("alpha trusted OVERLAP");
    accurate.push_text("trusted overlap natural");
    let (runtime, mut session) = scripted(&accurate);
    session.append_base64(&stride()).unwrap();
    session.append_base64(&speech_samples(24_000)).unwrap();
    session
        .append_base64(&encoded(&vec![0; 24_000 * 3]))
        .unwrap();
    wait_for_decodes(&session, &accurate, 2).await;
    let (_, transcript, _) = completed(&mut session).await;
    let requests = accurate.requests();
    assert_eq!(requests.len(), 2);
    let natural = requests[1].samples().len();
    assert!(natural > 16_000 * 8 && natural < 16_000 * 10, "{natural}");
    assert_eq!(transcript, "alpha trusted overlap natural");
    finish(runtime, session).await;
}

#[tokio::test]
async fn s23_7_s23_10_a_single_thirty_second_speech_append_holds_the_cap_and_commits_cleanly() {
    use super::fixture::Source;
    use crate::engine::{
        DecodeMode, DecodeOutput, DecodeRequest, Decoder, ModelFactory, ScriptedModelFactory,
        SpeechError,
    };
    use std::sync::Arc;
    use std::sync::mpsc;

    #[derive(Debug)]
    struct HeldAccurate {
        arrived: mpsc::SyncSender<()>,
        release: Arc<std::sync::Mutex<mpsc::Receiver<()>>>,
        words: &'static [&'static str],
    }

    #[derive(Debug)]
    struct HeldDecoder {
        arrived: mpsc::SyncSender<()>,
        release: Arc<std::sync::Mutex<mpsc::Receiver<()>>>,
        words: &'static [&'static str],
        call: usize,
    }

    impl Decoder for HeldDecoder {
        fn decode(&mut self, _request: DecodeRequest) -> Result<DecodeOutput, SpeechError> {
            if self.call == 0 {
                let _ = self.arrived.send(());
                let _ = self.release.lock().expect("release lock").recv();
            }
            let text = self.words.get(self.call).copied().unwrap_or_default();
            self.call += 1;
            Ok(DecodeOutput::new(text))
        }
    }

    impl ModelFactory for HeldAccurate {
        fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, SpeechError> {
            match mode {
                DecodeMode::Interim => {
                    ScriptedModelFactory::new(ScriptedDecoder::default()).create(mode)
                }
                DecodeMode::Final => Ok(Box::new(HeldDecoder {
                    arrived: self.arrived.clone(),
                    release: Arc::clone(&self.release),
                    words: self.words,
                    call: 0,
                })),
            }
        }
    }

    let (arrived_tx, arrived_rx) = mpsc::sync_channel(1);
    let (release_tx, release_rx) = mpsc::sync_channel(1);
    let factory = HeldAccurate {
        arrived: arrived_tx,
        release: Arc::new(std::sync::Mutex::new(release_rx)),
        words: &[
            "alpha beta ECHO, now",
            "echo now revised ENDING",
            "revised ending final words",
        ],
    };
    let policy = crate::engine::EnginePolicy::new(15, 500, false).expect("policy");
    let silero = crate::runtime::Silero::new(
        std::path::PathBuf::from("silero.bin"),
        Arc::new(Source::default()),
    );
    let built =
        crate::runtime::SpeechRuntime::build(factory, policy, Vec::new(), silero).expect("starts");
    let runtime = Runtime::default();
    assert!(runtime.publish(built));
    let mut session = on(&runtime);

    // One 30-second append fills the retained PCM cap completely; wait until
    // the final pipeline has transferred the first forced stride into the
    // final worker (the race window where `remaining == 0`).
    session.append_base64(&speech_samples(24_000 * 30)).unwrap();
    tokio::task::spawn_blocking(move || arrived_rx.recv_timeout(WAIT))
        .await
        .expect("join")
        .expect("first forced stride reached the final worker");

    assert!(session.input().unwrap().pending_failure().is_none());
    assert_eq!(
        session.append_base64("AAA="),
        Err(SessionError::BufferTooLong {
            maximum_seconds: 30,
            retained_ms: 30_000,
            requested_ms: 1,
        })
    );

    release_tx.send(()).expect("unblock final worker");
    let (_, transcript, _) = completed(&mut session).await;
    assert_eq!(transcript, "alpha beta echo now revised ending final words");
    finish(runtime, session).await;
}
