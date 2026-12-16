//! The one published speech runtime (S-23.5) and the stop that waits for
//! its sessions (S-1.24), with 20.4's scripted decoders and the stand-in's
//! loudness detector.

use super::*;
use crate::engine::DecodeMode;
use crate::engine::DecodeRequest;
use crate::engine::EnginePolicy;
use crate::engine::ScriptedDecoder;
use crate::engine::ScriptedModelFactory;
use crate::scratch::Scratch;
use crate::stand_in::Loudness;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
fn policy() -> EnginePolicy {
    EnginePolicy::new(15, 500, false).unwrap()
}

fn silero(scratch: &Scratch) -> Silero {
    let model = scratch.join("silero.bin");
    std::fs::write(&model, b"stand-in").unwrap();
    Silero::new(model, Arc::new(Loudness))
}

fn request(mode: DecodeMode) -> DecodeRequest {
    DecodeRequest::new(
        mode,
        vec![0.25; EnginePolicy::SAMPLE_RATE],
        Vec::new(),
        String::new(),
    )
}

/// A published runtime whose decoders say what `interim` and `accurate`
/// are told to.
fn published(scratch: &Scratch, interim: &ScriptedDecoder, accurate: &ScriptedDecoder) -> Runtime {
    let factory = ScriptedModelFactory::new(interim.clone()).with_final(accurate.clone());
    let built = SpeechRuntime::build(
        factory,
        policy(),
        vec!["Runvil".to_owned()],
        silero(scratch),
    )
    .unwrap();
    let runtime = Runtime::default();
    assert!(runtime.publish(built));
    runtime
}

#[test]
fn s23_5_nothing_is_lent_before_a_runtime_is_published() {
    let runtime = Runtime::default();
    assert!(runtime.active().is_none());
    runtime.shutdown();
}

#[tokio::test]
async fn s23_5_a_published_runtime_lends_its_workers_and_settings_to_a_session() {
    let scratch =
        Scratch::new("s23_5_a_published_runtime_lends_its_workers_and_settings_to_a_session");
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    interim.push_text("ask not");
    accurate.push_text("Ask not.");
    let runtime = published(&scratch, &interim, &accurate);
    let lease = runtime.active().unwrap();
    assert_eq!(lease.guidance(), ["Runvil".to_owned()]);
    assert_eq!(lease.window_samples(), 15 * 16_000);
    assert_eq!(lease.interval(), Duration::from_millis(500));
    let mut detector = lease.speech_detector().unwrap();
    assert!(detector.classify(&[0.25; 512]).unwrap());
    let text = lease.decode(request(DecodeMode::Interim)).await.unwrap();
    assert_eq!(text.text(), "ask not");
    let text = lease.decode(request(DecodeMode::Final)).await.unwrap();
    assert_eq!(text.text(), "Ask not.");
    assert!(
        interim.requests()[0].cancellation().is_some(),
        "each pass carries the stop's flag"
    );
    drop(lease);
    tokio::task::spawn_blocking(move || runtime.shutdown())
        .await
        .unwrap();
}

#[test]
fn s23_5_a_runtime_whose_detector_does_not_load_is_refused() {
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default());
    let silero = Silero::new(PathBuf::from("missing-silero.bin"), Arc::new(Loudness));
    let error = SpeechRuntime::build(factory, policy(), Vec::new(), silero).unwrap_err();
    assert!(
        matches!(error, SpeechError::DetectorLoad { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("missing-silero.bin"), "{error}");
}

#[test]
fn s23_5_a_runtime_whose_model_does_not_load_is_refused() {
    let scratch = Scratch::new("s23_5_a_runtime_whose_model_does_not_load_is_refused");
    let factory =
        ScriptedModelFactory::new(ScriptedDecoder::default()).with_interim_failure("no model");
    let error = SpeechRuntime::build(factory, policy(), Vec::new(), silero(&scratch)).unwrap_err();
    assert!(
        matches!(error, SpeechError::InvalidConfig { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("no model"), "{error}");
}

#[tokio::test]
async fn s1_24_the_stop_ends_sessions_waits_for_them_and_retires_the_workers() {
    let scratch =
        Scratch::new("s1_24_the_stop_ends_sessions_waits_for_them_and_retires_the_workers");
    let (interim, accurate) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    let runtime = Arc::new(published(&scratch, &interim, &accurate));
    let lease = runtime.active().unwrap();
    let (done_tx, done) = mpsc::channel();
    let stopping = Arc::clone(&runtime);
    let stop = tokio::task::spawn_blocking(move || {
        stopping.shutdown();
        done_tx.send(()).unwrap();
    });
    tokio::time::timeout(Duration::from_secs(10), lease.cancelled())
        .await
        .unwrap();
    assert!(runtime.active().is_none(), "no new session once stopping");
    assert!(lease.decode(request(DecodeMode::Interim)).await.is_err());
    assert!(
        done.recv_timeout(Duration::from_millis(100)).is_err(),
        "the open session holds the stop"
    );
    assert!(!interim.worker_dropped());
    drop(lease);
    tokio::time::timeout(Duration::from_secs(10), stop)
        .await
        .unwrap()
        .unwrap();
    assert!(interim.worker_dropped() && accurate.worker_dropped());
}

#[tokio::test]
async fn s23_5_a_second_publication_is_refused_and_the_first_runtime_stays() {
    let scratch = Scratch::new("s23_5_a_second_publication_is_refused_and_the_first_runtime_stays");
    let (first, other) = (ScriptedDecoder::default(), ScriptedDecoder::default());
    first.push_text("first");
    other.push_text("second");
    let runtime = published(&scratch, &first, &ScriptedDecoder::default());
    let second = SpeechRuntime::build(
        ScriptedModelFactory::new(other.clone()),
        policy(),
        Vec::new(),
        silero(&scratch),
    )
    .unwrap();
    assert!(!runtime.publish(second));
    assert!(other.worker_dropped(), "the refused workers are stopped");
    let lease = runtime.active().unwrap();
    let text = lease.decode(request(DecodeMode::Interim)).await.unwrap();
    assert_eq!(text.text(), "first");
    assert!(other.requests().is_empty());
    drop(lease);
    tokio::task::spawn_blocking(move || runtime.shutdown())
        .await
        .unwrap();
}
