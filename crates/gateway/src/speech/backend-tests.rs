//! The whisper back end's parts that need no runtime: which model each
//! role loads (S-23.3), missing model files (S-23.5), the load's progress
//! (C-7.4), the guard's role (S-23.7) and the warm-up. Decoding with a real
//! model waits for the real check (milestone 20.13).

use super::warm_up_samples;
use super::*;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use gateway_platform::Summary;
use std::cell::Cell;
use std::path::Path;
use std::path::PathBuf;
const WINDOW_SECONDS: u64 = 15;
const SPOKEN: &str = "ask not what your country can do for you";
const VETOING: TokenStats = TokenStats {
    no_speech: Some(0.9),
    mean_log_probability: Some(-2.0),
};

fn config(interim: PathBuf, final_model: Option<PathBuf>) -> WhisperConfig {
    WhisperConfig::new(
        "unused-library".into(),
        interim,
        final_model,
        WINDOW_SECONDS,
        None,
    )
}

#[test]
fn s23_3_an_interim_only_profile_loads_the_interim_file_again_for_the_final_pass() {
    let only = config("interim.bin".into(), None);
    assert_eq!(only.model(DecodeMode::Interim), Path::new("interim.bin"));
    assert_eq!(only.model(DecodeMode::Final), Path::new("interim.bin"));
    let both = config("interim.bin".into(), Some("final.bin".into()));
    assert_eq!(both.model(DecodeMode::Interim), Path::new("interim.bin"));
    assert_eq!(both.model(DecodeMode::Final), Path::new("final.bin"));
}

#[test]
fn s23_5_a_missing_interim_model_fails_before_the_library_opens() {
    let error = WhisperModelFactory::new(config("missing-interim.bin".into(), None)).unwrap_err();
    assert!(
        matches!(error, TranscribeError::LoadModel { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("missing-interim.bin"), "{error}");
}

#[test]
fn s23_5_a_missing_final_model_fails_before_the_library_opens() {
    let scratch = Scratch::new("s23_5_a_missing_final_model_fails_before_the_library_opens");
    let interim = scratch.join("interim.bin");
    std::fs::write(&interim, b"model").unwrap();
    let error =
        WhisperModelFactory::new(config(interim, Some("missing-final.bin".into()))).unwrap_err();
    assert!(
        matches!(error, TranscribeError::LoadModel { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("missing-final.bin"), "{error}");
}

#[test]
fn s23_5_reading_a_model_shows_its_percent_in_the_progress_summary() {
    let scratch = Scratch::new("s23_5_reading_a_model_shows_its_percent_in_the_progress_summary");
    let path = scratch.join("model.bin");
    std::fs::write(&path, vec![0u8; 1024]).unwrap();
    let progress = Progress::new();
    let task = progress.begin("Starting");
    prewarm(&path, DecodeMode::Interim, Some(&task.voice())).unwrap();
    assert_eq!(
        progress.snapshot(),
        Summary {
            busy: true,
            text: "Reading the fast speech model (100%)".to_owned(),
        }
    );
}

#[test]
fn s23_5_a_model_read_after_the_load_ended_shows_nothing() {
    let progress = Progress::new();
    let task = progress.begin("Starting");
    let live = WhisperConfig::new(
        "unused-library".into(),
        "unused.bin".into(),
        None,
        WINDOW_SECONDS,
        Some(task.voice()),
    );
    // The load ends while a decoder is still reading: the entry ends with
    // the load, and the late reading says nothing.
    drop(task);
    assert_eq!(progress.snapshot(), Summary::default());
    let dir = Scratch::new("s23_5_a_model_read_after_the_load_ended");
    let path = dir.join("model.bin");
    std::fs::write(&path, vec![0u8; 1024]).unwrap();
    prewarm(&path, DecodeMode::Interim, live.voice()).unwrap();
    assert_eq!(progress.snapshot(), Summary::default());
    assert!(config("unused.bin".into(), None).voice().is_none());
}

#[test]
fn s23_5_a_missing_model_read_fails_naming_its_path() {
    let error = prewarm(
        Path::new("missing-prewarm-model.bin"),
        DecodeMode::Final,
        None,
    )
    .unwrap_err();
    assert!(matches!(error, TranscribeError::LoadModel { .. }));
    assert!(error.to_string().contains("missing-prewarm-model.bin"));
}

#[test]
fn s23_7_a_final_pass_keeps_its_text_without_reading_token_stats() {
    let read = Cell::new(false);
    let text = guard_role(DecodeMode::Final, SPOKEN.to_owned(), || {
        read.set(true);
        Ok(VETOING)
    })
    .unwrap();
    assert_eq!(text, SPOKEN);
    assert!(!read.get(), "a final pass never reads token stats");
}

#[test]
fn s23_7_an_interim_pass_runs_the_guard_on_its_token_stats() {
    let text = guard_role(DecodeMode::Interim, SPOKEN.to_owned(), || Ok(VETOING)).unwrap();
    assert_eq!(text, "");
}

#[test]
fn s23_5_the_warm_up_is_one_second_of_low_noise_loud_enough_to_decode() {
    let samples = warm_up_samples();
    assert_eq!(samples.len(), EnginePolicy::SAMPLE_RATE);
    assert!(!EnginePolicy::is_silence(&samples));
    assert!(samples.iter().all(|sample| sample.abs() <= 0.01));
}
