//! The speech workers from outside: starting, loading failures and the
//! start-up limit (S-23.5), passes and their answers (S-23.7).

use super::ScriptedDecoder;
use super::ScriptedDetector;
use super::ScriptedModelFactory;
use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::thread::ThreadId;
use std::time::Duration;
fn policy() -> EnginePolicy {
    EnginePolicy::new(15, 500, false).unwrap()
}

fn request(mode: DecodeMode) -> DecodeRequest {
    DecodeRequest::new(
        mode,
        vec![0.25; EnginePolicy::SAMPLE_RATE],
        Vec::new(),
        String::new(),
    )
}

#[test]
fn s23_7_a_zero_window_or_interval_is_refused_before_any_model_loads() {
    let error = EnginePolicy::new(0, 500, false).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid STT configuration: stt.window_seconds must be at least 1"
    );
    let error = EnginePolicy::new(15, 0, false).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid STT configuration: stt.interval_ms must be at least 1"
    );
    let policy = policy();
    assert_eq!(policy.window_samples(), 15 * 16_000);
    assert_eq!(policy.interval(), Duration::from_millis(500));
}

#[test]
fn s23_7_quiet_audio_counts_as_silence() {
    assert!(EnginePolicy::is_silence(&[]));
    assert!(EnginePolicy::is_silence(&[0.0; 1600]));
    assert!(EnginePolicy::is_silence(&[0.0005; 1600]));
    assert!(!EnginePolicy::is_silence(&[0.05; 1600]));
    // -60 dBFS is an RMS of 0.001: just under it is silence, just over it
    // is not.
    assert!(EnginePolicy::is_silence(&[0.000_99; 1600]));
    assert!(!EnginePolicy::is_silence(&[0.001_01; 1600]));
    let mut detector = EnergyDetector;
    assert!(!detector.classify(&[0.0005; 512]).unwrap());
    assert!(detector.classify(&[0.05; 512]).unwrap());
}

#[test]
fn s23_7_the_scripted_detector_reads_speech_where_a_chunk_meets_a_run() {
    const CHUNK: usize = EnginePolicy::DETECTOR_CHUNK_SAMPLES;
    let observer = ScriptedDetector::new([(CHUNK - 1, CHUNK)]).with_failure_at(2);
    let mut detector: Box<dyn SpeechDetector> = Box::new(observer.clone());
    let chunk = [0.0; CHUNK];
    assert!(detector.classify(&chunk).unwrap());
    assert!(!detector.classify(&chunk).unwrap());
    let error = detector.classify(&chunk).unwrap_err();
    assert_eq!(
        error.to_string(),
        "classify speech chunk: scripted detector failure at chunk 2"
    );
    assert_eq!(observer.chunk_starts(), [0, CHUNK, 2 * CHUNK]);
}

#[test]
fn s23_5_an_unrepresentable_start_up_limit_is_refused() {
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default());
    let error = SttEngine::new(factory, policy().with_startup_timeout(Duration::MAX)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid STT configuration: stt.startup_timeout is too large"
    );
}

#[derive(Debug)]
struct FailingModel(mpsc::Sender<ThreadId>);

impl ModelFactory for FailingModel {
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        if mode == DecodeMode::Final {
            return ScriptedModelFactory::default().create(mode);
        }
        self.0.send(std::thread::current().id()).unwrap();
        Err(TranscribeError::load_model(
            PathBuf::from("ggml-base.en-q8_0.bin"),
            std::io::Error::other("not a model"),
        ))
    }
}

#[test]
fn s23_5_a_model_that_fails_to_load_is_reported_from_its_own_worker() {
    let (created, created_rx) = mpsc::channel();
    let error = SttEngine::new(FailingModel(created), policy()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "load transcription model ggml-base.en-q8_0.bin"
    );
    let loaded_on = created_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert_ne!(loaded_on, std::thread::current().id(), "loads on a worker");
}

#[test]
fn s23_5_a_failed_final_model_ends_the_interim_worker_too() {
    let interim = ScriptedDecoder::default();
    let factory = ScriptedModelFactory::new(interim.clone())
        .with_final(ScriptedDecoder::default())
        .with_final_failure("no final model");
    let error = SttEngine::new(factory, policy()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "invalid STT configuration: no final model"
    );
    assert!(interim.worker_dropped(), "the interim decoder is dropped");
}

#[test]
fn s23_5_both_models_failing_report_both() {
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default())
        .with_interim_failure("no interim model")
        .with_final_failure("no final model");
    let error = SttEngine::new(factory, policy()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "multiple transcription workers failed during startup"
    );
    let TranscribeError::StartupFailures { failures } = error else {
        panic!("both failures are kept");
    };
    let texts = failures.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert_eq!(
        texts,
        [
            "invalid STT configuration: no interim model",
            "invalid STT configuration: no final model"
        ]
    );
}

#[test]
fn s23_5_a_panic_while_loading_is_reported() {
    let factory = ScriptedModelFactory::new(ScriptedDecoder::default()).with_interim_panic();
    let error = SttEngine::new(factory, policy()).unwrap_err();
    assert!(
        matches!(error, TranscribeError::WorkerPanicked),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "transcription worker panicked");
}

/// Loads its interim model only once the test lets it.
#[derive(Debug)]
struct SlowModel(Arc<std::sync::Mutex<mpsc::Receiver<()>>>);

impl ModelFactory for SlowModel {
    fn create(&self, mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        if mode == DecodeMode::Interim {
            let _released = self.0.lock().unwrap().recv();
        }
        ScriptedModelFactory::default().create(mode)
    }
}

#[test]
fn s23_5_a_model_that_does_not_load_in_time_is_reported() {
    let (release, released) = mpsc::channel();
    let factory = SlowModel(Arc::new(std::sync::Mutex::new(released)));
    let started = std::time::Instant::now();
    let error = SttEngine::new(
        factory,
        policy().with_startup_timeout(Duration::from_millis(100)),
    )
    .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(
        matches!(error, TranscribeError::InterimStartupTimedOut),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "interim transcription worker startup timed out"
    );
    // The abandoned worker finishes loading on its own and ends.
    let _sent = release.send(());
}

#[test]
fn s23_5_the_start_up_limit_is_two_minutes() {
    assert_eq!(policy().startup_timeout(), Duration::from_secs(120));
}

#[tokio::test]
async fn s23_7_each_pass_runs_on_its_own_worker_and_answers_its_text() {
    let interim = ScriptedDecoder::default();
    let accurate = ScriptedDecoder::default();
    interim.push_text("ask not");
    accurate.push_text("Ask not what");
    let factory = ScriptedModelFactory::new(interim.clone()).with_final(accurate.clone());
    let engine = SttEngine::new(factory, policy()).unwrap();
    assert!(!engine.gpu_transcription_available());
    let fast = engine.decode(request(DecodeMode::Interim)).await.unwrap();
    let slow = engine.decode(request(DecodeMode::Final)).await.unwrap();
    assert_eq!((fast.text(), slow.text()), ("ask not", "Ask not what"));
    assert_eq!(interim.requests()[0].mode(), DecodeMode::Interim);
    assert_eq!(accurate.requests()[0].mode(), DecodeMode::Final);
    let caller = std::thread::current().id();
    assert_ne!(interim.decode_threads()[0], caller);
    assert_ne!(interim.decode_threads()[0], accurate.decode_threads()[0]);
    engine.shutdown().unwrap();
    assert!(interim.worker_dropped() && accurate.worker_dropped());
}

#[tokio::test]
async fn s23_3_without_a_final_decoder_the_interim_one_also_does_final_passes() {
    let interim = ScriptedDecoder::default();
    interim.push_text("fast");
    interim.push_text("again");
    let engine = SttEngine::new(ScriptedModelFactory::new(interim.clone()), policy()).unwrap();
    let text = engine.decode(request(DecodeMode::Final)).await.unwrap();
    assert_eq!(text.text(), "fast");
    assert_eq!(interim.requests()[0].mode(), DecodeMode::Final);
    engine.shutdown().unwrap();
}

#[tokio::test]
async fn s23_7_a_failed_or_panicking_decode_reaches_the_caller() {
    let interim = ScriptedDecoder::default();
    interim.push_error("window rejected");
    interim.panic_next();
    let engine = SttEngine::new(ScriptedModelFactory::new(interim), policy()).unwrap();
    let error = engine
        .decode(request(DecodeMode::Interim))
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "transcribe audio window");
    let error = engine
        .decode(request(DecodeMode::Interim))
        .await
        .unwrap_err();
    assert!(
        matches!(error, TranscribeError::WorkerPanicked),
        "{error:?}"
    );
    // A panicked worker ends; the next pass finds it gone.
    let error = engine
        .decode(request(DecodeMode::Interim))
        .await
        .unwrap_err();
    assert_eq!(error.to_string(), "transcription worker exited");
}

#[derive(Debug)]
struct Timed;

impl ModelFactory for Timed {
    fn create(&self, _mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        Ok(Box::new(Timed))
    }
}

impl Decoder for Timed {
    fn decode(&mut self, _request: DecodeRequest) -> Result<DecodeOutput, TranscribeError> {
        Ok(DecodeOutput::with_word_ends(
            "ask not, what",
            vec![4_000, 9_600, 16_000],
        ))
    }
}

#[tokio::test]
async fn s23_7_word_ends_reach_the_caller_with_their_text() {
    let engine = SttEngine::new(Timed, policy()).unwrap();
    let output = engine.decode(request(DecodeMode::Interim)).await.unwrap();
    assert_eq!(output.text(), "ask not, what");
    assert_eq!(output.word_ends(), [4_000, 9_600, 16_000]);
    engine.shutdown().unwrap();
}

#[test]
fn s23_7_word_ends_are_kept_only_as_one_per_word() {
    let timed = DecodeOutput::with_word_ends(" ask  not, ", vec![4_000, 9_600]);
    assert_eq!(timed.word_ends(), [4_000, 9_600]);
    assert_eq!(timed.into_text(), " ask  not, ");
    assert!(DecodeOutput::new("ask not").word_ends().is_empty());
    assert!(
        DecodeOutput::with_word_ends("ask not", vec![4_000])
            .word_ends()
            .is_empty()
    );
    assert!(
        DecodeOutput::with_word_ends("ask", vec![1, 2])
            .word_ends()
            .is_empty()
    );
    assert!(
        DecodeOutput::with_word_ends("", vec![1])
            .word_ends()
            .is_empty()
    );
}

#[test]
fn s23_7_a_requests_cancellation_flag_reaches_every_copy() {
    let flag = Arc::new(AtomicBool::new(false));
    let original = request(DecodeMode::Final).with_cancellation(Arc::clone(&flag));
    let copy = original.clone();
    original
        .cancellation()
        .unwrap()
        .store(true, Ordering::Release);
    assert!(copy.cancellation().unwrap().load(Ordering::Acquire));
    assert!(request(DecodeMode::Final).cancellation().is_none());
}

#[test]
fn s23_7_a_requests_samples_come_back_once_when_it_ends() {
    let (returned, returned_rx) = mpsc::sync_channel(1);
    let original = DecodeRequest::new(DecodeMode::Final, vec![1.0, 2.0], Vec::new(), String::new())
        .with_sample_retirement(move |samples| returned.send(samples).unwrap());
    drop(original.clone());
    assert!(returned_rx.try_recv().is_err(), "a copy returns nothing");
    drop(original);
    assert_eq!(returned_rx.recv().unwrap(), [1.0, 2.0]);
}

#[tokio::test]
async fn s23_7_a_requests_guard_lives_until_its_pass_ends() {
    let guard = Arc::new(());
    let engine = SttEngine::new(Timed, policy()).unwrap();
    let held = request(DecodeMode::Interim).with_lifetime_guard(Arc::clone(&guard));
    engine.decode(held).await.unwrap();
    engine.shutdown().unwrap();
    assert_eq!(Arc::strong_count(&guard), 1, "the worker let it go");
}
