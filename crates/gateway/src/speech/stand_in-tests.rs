//! The test-only stand-in (PLAN-32.md question 9): its switch, which a
//! release build ignores, its scripted decoder and its loudness detector.

use super::*;
use crate::llama::scratch::Scratch;
use crate::speech::engine::DecodeMode;
use crate::speech::engine::DecodeRequest;
use crate::speech::engine::Decoder;
use crate::speech::engine::EnginePolicy;
use crate::speech::engine::ModelFactory;
use crate::speech::engine::TranscribeError;
use crate::speech::runtime::SileroSource;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use std::time::Instant;
const RUNTIME_PIN: &str = "2aa269b785eeb53a82983a20501ddf7c1d9c48e33ab63a41391ac6c9f7fb6987";
const VOICE_PIN: &str = "59DFB9A4ACB36FE2A2AFFC14BACBEE2920FF435CB13CC314A08C13F66BA7860E";

fn script(scratch: &Scratch, name: &str, json: &str) -> PathBuf {
    let path = scratch.join(name);
    std::fs::write(&path, json).unwrap();
    path
}

fn decoder(factory: &StandInFactory, mode: DecodeMode) -> Box<dyn Decoder> {
    factory.create(mode).unwrap()
}

fn seconds(mode: DecodeMode, seconds: f32) -> DecodeRequest {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a few seconds of audio"
    )]
    let samples = (seconds * 16_000.0) as usize;
    DecodeRequest::new(mode, vec![0.25; samples], Vec::new(), String::new())
}

#[test]
fn s23_5_a_test_build_reads_the_two_stand_in_pins() {
    let value = format!("{RUNTIME_PIN}, {VOICE_PIN} ");
    assert_eq!(
        pins_of(Some(&value), true),
        Some(Pins {
            runtime: RUNTIME_PIN.to_owned(),
            voice_activity: VOICE_PIN.to_ascii_lowercase(),
        })
    );
}

#[test]
fn s23_5_a_release_build_ignores_the_stand_in_switch() {
    let value = format!("{RUNTIME_PIN},{VOICE_PIN}");
    assert_eq!(pins_of(Some(&value), false), None);
    assert_eq!(pins_of(None, true), None, "without the switch");
}

#[test]
fn s23_5_a_stand_in_switch_without_two_pins_is_ignored() {
    for value in [
        "",
        RUNTIME_PIN,
        &format!("{RUNTIME_PIN},"),
        &format!("{RUNTIME_PIN},{VOICE_PIN},{VOICE_PIN}"),
        &format!("{RUNTIME_PIN},not-a-pin"),
        &format!("{RUNTIME_PIN},{}", &VOICE_PIN[1..]),
    ] {
        assert_eq!(pins_of(Some(value), true), None, "{value:?}");
    }
}

#[test]
fn s23_5_the_stand_in_gives_one_more_word_per_second_heard() {
    let scratch = Scratch::new("s23_5_the_stand_in_gives_one_more_word_per_second_heard");
    let interim = script(
        &scratch,
        "interim.json",
        r#"{"words": ["ask", "not", "what"]}"#,
    );
    let factory = StandInFactory::new(interim, None);
    let mut decoder = decoder(&factory, DecodeMode::Interim);
    let text = |decoder: &mut Box<dyn Decoder>, heard: f32| {
        decoder
            .decode(seconds(DecodeMode::Interim, heard))
            .unwrap()
            .into_text()
    };
    assert_eq!(text(&mut decoder, 0.5), "");
    assert_eq!(text(&mut decoder, 1.0), "ask");
    assert_eq!(text(&mut decoder, 2.5), "ask not");
    assert_eq!(
        text(&mut decoder, 9.0),
        "ask not what",
        "no more than the script"
    );
}

#[test]
fn s23_5_an_interim_only_stand_in_reads_the_interim_script_for_the_final_pass() {
    let scratch =
        Scratch::new("s23_5_an_interim_only_stand_in_reads_the_interim_script_for_the_final_pass");
    let interim = script(&scratch, "interim.json", r#"{"words": ["fast"]}"#);
    let accurate = script(&scratch, "final.json", r#"{"words": ["accurate"]}"#);
    let request = || seconds(DecodeMode::Final, 1.0);
    let only = StandInFactory::new(interim.clone(), None);
    let text = decoder(&only, DecodeMode::Final).decode(request()).unwrap();
    assert_eq!(text.text(), "fast");
    let both = StandInFactory::new(interim, Some(accurate));
    let text = decoder(&both, DecodeMode::Final).decode(request()).unwrap();
    assert_eq!(text.text(), "accurate");
}

#[test]
fn s23_5_a_stand_in_script_can_delay_or_fail_each_pass() {
    let scratch = Scratch::new("s23_5_a_stand_in_script_can_delay_or_fail_each_pass");
    let slow = script(
        &scratch,
        "slow.json",
        r#"{"words": ["a"], "delay_ms": 200}"#,
    );
    let started = Instant::now();
    let text = decoder(&StandInFactory::new(slow, None), DecodeMode::Interim)
        .decode(seconds(DecodeMode::Interim, 1.0))
        .unwrap();
    assert_eq!(text.text(), "a");
    assert!(started.elapsed() >= Duration::from_millis(200));

    let failing = script(
        &scratch,
        "failing.json",
        r#"{"words": [], "fail": "scripted failure"}"#,
    );
    let error = decoder(&StandInFactory::new(failing, None), DecodeMode::Interim)
        .decode(seconds(DecodeMode::Interim, 1.0))
        .unwrap_err();
    assert!(matches!(error, TranscribeError::Inference(_)), "{error:?}");
    assert_eq!(
        std::error::Error::source(&error).unwrap().to_string(),
        "scripted failure"
    );
}

#[test]
fn s23_5_a_cancelled_stand_in_pass_fails_as_whispers_does() {
    let scratch = Scratch::new("s23_5_a_cancelled_stand_in_pass_fails_as_whispers_does");
    let path = script(&scratch, "interim.json", r#"{"words": ["a"]}"#);
    let request =
        seconds(DecodeMode::Interim, 1.0).with_cancellation(Arc::new(AtomicBool::new(true)));
    let error = decoder(&StandInFactory::new(path, None), DecodeMode::Interim)
        .decode(request)
        .unwrap_err();
    assert!(matches!(error, TranscribeError::Inference(_)), "{error:?}");
}

#[test]
fn s23_5_a_missing_or_broken_stand_in_script_fails_the_load_naming_it() {
    let scratch =
        Scratch::new("s23_5_a_missing_or_broken_stand_in_script_fails_the_load_naming_it");
    let broken = script(&scratch, "broken.json", r#"{"words": "not a list"}"#);
    let unknown = script(&scratch, "unknown.json", r#"{"words": [], "extra": 1}"#);
    for path in [scratch.join("missing.json"), broken, unknown] {
        let error = StandInFactory::new(path.clone(), None)
            .create(DecodeMode::Interim)
            .err()
            .unwrap();
        assert!(
            matches!(error, TranscribeError::LoadModel { .. }),
            "{error:?}"
        );
        assert!(
            error.to_string().contains(&path.display().to_string()),
            "{error}"
        );
    }
}

#[test]
fn s23_5_the_stand_in_detector_hears_speech_by_loudness() {
    let scratch = Scratch::new("s23_5_the_stand_in_detector_hears_speech_by_loudness");
    let model = script(&scratch, "silero.bin", "stand-in");
    let mut detector = Loudness.load(&model).unwrap();
    let chunk = EnginePolicy::DETECTOR_CHUNK_SAMPLES;
    assert!(detector.classify(&vec![0.25; chunk]).unwrap());
    assert!(!detector.classify(&vec![0.0; chunk]).unwrap());
    let error = Loudness.load(Path::new("missing-silero.bin")).unwrap_err();
    assert!(error.to_string().contains("missing-silero.bin"), "{error}");
}

#[test]
fn s1_24_a_stand_in_delay_ends_early_when_the_pass_is_cancelled() {
    let scratch = Scratch::new("s1_24_a_stand_in_delay_ends_early_when_the_pass_is_cancelled");
    let path = script(
        &scratch,
        "slow.json",
        r#"{"words": ["a"], "delay_ms": 60000}"#,
    );
    let flag = Arc::new(AtomicBool::new(false));
    let request = seconds(DecodeMode::Interim, 1.0).with_cancellation(Arc::clone(&flag));
    let canceller = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        flag.store(true, std::sync::atomic::Ordering::Release);
    });
    let started = Instant::now();
    let error = decoder(&StandInFactory::new(path, None), DecodeMode::Interim)
        .decode(request)
        .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
    assert!(matches!(error, TranscribeError::Inference(_)), "{error:?}");
    canceller.join().unwrap();
}
