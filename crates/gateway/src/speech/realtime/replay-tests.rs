//! Vinnie's scripted takes replayed through a whole session, each matching
//! its saved results unchanged (S-23.7, C-9.3), and the replay refusing a
//! script the take does not follow. Ported from Vinnie's
//! `tests/it/replay.rs`, without the metrics, baseline and recorded-speech
//! parts (left out with `metrics.json`, `baseline.json` and the
//! `jfk-native*` captures in 20.8).

use super::ReplayError;
use super::ReplayOutcome;
use super::ReplayScript;
use super::ReplayTick;
use super::run;
use serde::de::DeserializeOwned;
use serde_json::Value;
use serde_json::json;
use std::path::Path;
use std::path::PathBuf;
#[path = "replay/repeats-tests.rs"]
mod repeats;

fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src/speech/realtime/replay/fixtures")
}

fn read_json<T: DeserializeOwned>(path: &Path) -> T {
    let text = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} reads: {error}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("{} parses: {error}", path.display()))
}

fn fixture(name: &str) -> ReplayScript {
    read_json(&fixture_dir().join(format!("{name}.json")))
}

fn script(value: Value) -> ReplayScript {
    serde_json::from_value(value).expect("the inline script parses")
}

#[tokio::test]
async fn s23_7_every_scripted_take_matches_its_saved_results() {
    let mut names = std::fs::read_dir(fixture_dir())
        .unwrap()
        .filter_map(|entry| {
            let name = entry.unwrap().file_name().into_string().ok()?;
            let name = name.strip_suffix(".json")?;
            (!name.ends_with(".snapshots")).then(|| name.to_owned())
        })
        .collect::<Vec<_>>();
    names.sort();
    assert_eq!(names.len(), 9, "every scripted take: {names:?}");
    for name in &names {
        let outcome = run(&fixture(name))
            .await
            .unwrap_or_else(|error| panic!("{name} replays: {error}"));
        let saved: ReplayOutcome = read_json(&fixture_dir().join(format!("{name}.snapshots.json")));
        assert_eq!(outcome, saved, "{name} differs from its saved results");
    }
}

#[tokio::test]
async fn s23_7_a_script_not_ending_with_its_commit_final_is_refused() {
    let error = run(&script(json!({
        "speech_samples": [[0, 48_000]],
        "ticks": [{"at_ms": 4_000, "audio_start_ms": 0, "audio_end_ms": 3_000, "transcript": "late"}],
        "finals": [{"at_ms": 3_500, "sample_start": 0, "sample_end": 52_800, "text": "early"}]
    })))
    .await
    .unwrap_err();
    assert!(matches!(error, ReplayError::InvalidScript(_)), "{error}");
}

#[tokio::test]
async fn s23_7_finals_out_of_time_order_are_refused() {
    let error = run(&script(json!({
        "speech_samples": [[0, 38_400], [81_600, 120_000]],
        "ticks": [{"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "We choose"}],
        "finals": [
            {"at_ms": 8_200, "sample_start": 38_400, "sample_end": 124_800, "text": "and do"},
            {"at_ms": 4_800, "sample_start": 0, "sample_end": 38_400, "text": "We chose"}
        ]
    })))
    .await
    .unwrap_err();
    assert!(matches!(error, ReplayError::InvalidScript(_)), "{error}");
}

#[tokio::test]
async fn s23_7_a_forced_final_awaiting_the_next_one_is_lined_up_at_commit() {
    let outcome = run(&script(json!({
        "speech_samples": [[0, 176_000]],
        "ticks": [{"at_ms": 5_100, "audio_start_ms": 0, "audio_end_ms": 5_000, "transcript": "ask not"}],
        "finals": [
            {"at_ms": 10_200, "sample_start": 0, "sample_end": 160_256, "text": "ask not what your country"},
            {"at_ms": 11_200, "sample_start": 32_256, "sample_end": 176_000, "text": "what your country can do"}
        ]
    })))
    .await
    .expect("313 frames of speech force a final the commit lines up");
    assert!(
        outcome.completed.ends_with("can do"),
        "{}",
        outcome.completed
    );
}

fn sentence_then_silence(finals: &Value) -> ReplayScript {
    script(json!({
        "speech_samples": [[0, 48_000], [128_160, 135_360]],
        "ticks": [
            {"at_ms": 2_650, "audio_start_ms": 0, "audio_end_ms": 2_500, "transcript": "ask not"},
            {"at_ms": 3_150, "audio_start_ms": 0, "audio_end_ms": 3_000, "transcript": "ask not what you can do."},
            {"at_ms": 3_550, "audio_start_ms": 0, "audio_end_ms": 3_108, "transcript": "ask not what you can do."}
        ],
        "finals": finals
    }))
}

#[tokio::test]
async fn s23_7_a_sentence_completes_once_when_a_silent_commit_follows_its_final() {
    let mut script = sentence_then_silence(&json!([
        {"at_ms": 4_200, "sample_start": 0, "sample_end": 49_728, "text": "Ask not what you can do."},
        {"at_ms": 6_000, "sample_start": 49_728, "sample_end": 96_000, "text": ""}
    ]));
    script.speech_samples.truncate(1);
    let outcome = run(&script).await.unwrap();
    assert_eq!(outcome.completed, "Ask not what you can do.");
}

#[tokio::test]
async fn s23_7_a_short_word_completes_once_when_a_silent_commit_follows_its_final() {
    let mut script = sentence_then_silence(&json!([
        {"at_ms": 4_200, "sample_start": 0, "sample_end": 49_728, "text": "Ask not what you can do."},
        {"at_ms": 9_600, "sample_start": 120_000, "sample_end": 137_280, "text": "Hey."},
        {"at_ms": 10_500, "sample_start": 137_280, "sample_end": 168_000, "text": ""}
    ]));
    script.ticks.extend(
        [(8_350, 8_300), (8_850, 8_580)].map(|(at_ms, audio_end_ms)| ReplayTick {
            at_ms,
            audio_start_ms: 3_108,
            audio_end_ms,
            transcript: "Hey.".to_owned(),
        }),
    );
    let outcome = run(&script).await.unwrap();
    assert_eq!(outcome.completed, "Ask not what you can do. Hey.");
}

#[tokio::test]
async fn s23_7_a_short_word_is_finalized_with_the_accurate_passs_punctuation() {
    let outcome = run(&fixture("scripted-short-word-final")).await.unwrap();
    assert_eq!(
        outcome.completed,
        "Okay, listen up. Hey. The commit rule needs two passes."
    );
    let shown = &outcome.snapshots;
    assert!(
        shown
            .iter()
            .any(|snapshot| snapshot.finalized.ends_with("up. Hey.")),
        "{shown:#?}"
    );
    assert!(
        shown
            .iter()
            .all(|snapshot| snapshot.transcript.matches("Hey").count() <= 1),
        "the word never shows twice: {shown:#?}"
    );
}

#[tokio::test]
async fn s23_7_a_click_keeps_its_accepted_text_when_decoded_speech_follows() {
    let outcome = run(&fixture("scripted-skipped-word-then-speech"))
        .await
        .unwrap();
    assert_eq!(
        outcome.completed,
        "Okay, listen up. Hey. The commit rule needs two passes."
    );
    assert!(
        outcome
            .snapshots
            .iter()
            .skip_while(|snapshot| !snapshot.transcript.contains("Hey."))
            .all(|snapshot| snapshot.transcript.contains("Hey.")),
        "once shown, the word stays: {:#?}",
        outcome.snapshots
    );
}

#[tokio::test]
async fn s23_7_a_tick_window_the_take_does_not_choose_is_reported() {
    let error = run(&script(json!({
        "speech_samples": [[0, 48_000]],
        "ticks": [{"at_ms": 1_150, "audio_start_ms": 500, "audio_end_ms": 1_000, "transcript": "ask"}],
        "finals": [{"at_ms": 3_700, "sample_start": 0, "sample_end": 52_800, "text": "ask not"}]
    })))
    .await
    .unwrap_err();
    assert!(
        matches!(error, ReplayError::Diverged { at_ms: 1_150, .. }),
        "{error}"
    );
}

#[tokio::test]
async fn s23_7_a_final_range_the_take_does_not_finalize_is_reported() {
    let error = run(&script(json!({
        "speech_samples": [[0, 48_000]],
        "ticks": [{"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "ask"}],
        "finals": [{"at_ms": 3_700, "sample_start": 16_000, "sample_end": 52_800, "text": "ask not"}]
    })))
    .await
    .unwrap_err();
    assert!(
        matches!(error, ReplayError::Diverged { at_ms: 3_700, .. }),
        "{error}"
    );
}

#[tokio::test]
async fn s23_7_a_natural_final_ending_where_the_take_does_not_close_is_reported() {
    let error = run(&script(json!({
        "speech_samples": [[0, 38_400], [81_600, 120_000]],
        "ticks": [{"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "We choose"}],
        "finals": [
            {"at_ms": 4_800, "sample_start": 1_600, "sample_end": 41_600, "text": "We chose"},
            {"at_ms": 8_200, "sample_start": 40_000, "sample_end": 124_800, "text": "and do"}
        ]
    })))
    .await
    .unwrap_err();
    assert!(
        matches!(error, ReplayError::Diverged { at_ms: 4_800, .. }),
        "{error}"
    );
}
