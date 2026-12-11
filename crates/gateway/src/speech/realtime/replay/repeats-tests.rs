//! Repeats the fast pass makes up from trailing silence, which no
//! hypothesis shows, and repeats the speaker says, which stay shown
//! (S-23.7). Ported from Vinnie's `tests/it/replay/repeats.rs`.

use super::ReplayOutcome;
use super::fixture;
use super::run;
use super::script;
use crate::speech::segment::HANGOVER_SAMPLES;
use crate::speech::take::SPEECH_TAIL_SAMPLES;
use serde_json::json;
fn shown(outcome: &ReplayOutcome, text: &str) -> bool {
    outcome
        .snapshots
        .iter()
        .any(|snapshot| snapshot.transcript.contains(text))
}

fn shown_at(outcome: &ReplayOutcome, at_ms: u64) -> &str {
    outcome
        .snapshots
        .iter()
        .find(|snapshot| snapshot.at_ms == at_ms)
        .map_or("", |snapshot| snapshot.transcript.as_str())
}

#[tokio::test]
async fn s23_7_no_hypothesis_shows_a_repeat_made_up_from_trailing_silence() {
    for name in ["scripted-trailing-echo", "scripted-trailing-echo-same-pass"] {
        let outcome = run(&fixture(name)).await.unwrap();
        assert!(
            !shown(&outcome, "plan. I want"),
            "{name}: {:#?}",
            outcome.snapshots
        );
        assert!(shown(&outcome, "create a plan."), "{name}");
    }
}

#[tokio::test]
async fn s23_7_a_phrase_the_speaker_repeats_stays_shown() {
    let outcome = run(&script(json!({
        "speech_samples": [[0, 64_320]],
        "ticks": [
            {"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "I want you to"},
            {"at_ms": 1_650, "audio_start_ms": 0, "audio_end_ms": 1_500, "transcript": "I want you to create"},
            {"at_ms": 2_150, "audio_start_ms": 0, "audio_end_ms": 2_000, "transcript": "I want you to create a plan."},
            {"at_ms": 2_650, "audio_start_ms": 0, "audio_end_ms": 2_500, "transcript": "I want you to create a plan. I want"},
            {"at_ms": 3_150, "audio_start_ms": 0, "audio_end_ms": 3_000, "transcript": "I want you to create a plan. I want you to"},
            {"at_ms": 3_650, "audio_start_ms": 0, "audio_end_ms": 3_500, "transcript": "I want you to create a plan. I want you to create"}
        ],
        "finals": [
            {"at_ms": 6_200, "sample_start": 0, "sample_end": 66_112, "text": "I want you to create a plan. I want you to create."},
            {"at_ms": 7_000, "sample_start": 66_112, "sample_end": 112_000, "text": ""}
        ]
    })))
    .await
    .unwrap();
    assert!(shown_at(&outcome, 2_650).ends_with("plan. I want"));
    assert!(shown_at(&outcome, 3_650).ends_with("plan. I want you to create"));
}

#[tokio::test]
async fn s23_7_a_short_phrase_after_a_sentence_is_never_cut_as_its_echo() {
    let outcome = run(&script(json!({
        "speech_samples": [[0, 40_320], [56_160, 65_280]],
        "ticks": [
            {"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "Can you check"},
            {"at_ms": 2_150, "audio_start_ms": 0, "audio_end_ms": 2_000, "transcript": "Can you check whether the gateway is running?"},
            {"at_ms": 2_650, "audio_start_ms": 0, "audio_end_ms": 2_500, "transcript": "Can you check whether the gateway is running?"},
            {"at_ms": 4_150, "audio_start_ms": 2_628, "audio_end_ms": 4_000, "transcript": "Thank you."},
            {"at_ms": 4_650, "audio_start_ms": 2_628, "audio_end_ms": 4_196, "transcript": "Thank you."}
        ],
        "finals": [
            {"at_ms": 3_300, "sample_start": 0, "sample_end": 42_048, "text": "Can you check whether the gateway is running?"},
            {"at_ms": 5_300, "sample_start": 47_808, "sample_end": 67_136, "text": "Thank you."},
            {"at_ms": 7_000, "sample_start": 67_136, "sample_end": 112_000, "text": ""}
        ]
    })))
    .await
    .unwrap();
    assert!(
        shown_at(&outcome, 4_650).ends_with("Thank you."),
        "{:#?}",
        outcome.snapshots
    );
}

async fn repeated_word(speech_end: u64, final_text: &str) -> ReplayOutcome {
    let final_end = speech_end.next_multiple_of(512) + HANGOVER_SAMPLES;
    let speech_tail_ms = (speech_end.next_multiple_of(512) + SPEECH_TAIL_SAMPLES) / 16;
    run(&script(json!({
        "speech_samples": [[0, speech_end]],
        "ticks": [
            {"at_ms": 1_150, "audio_start_ms": 0, "audio_end_ms": 1_000, "transcript": "create a"},
            {"at_ms": 1_650, "audio_start_ms": 0, "audio_end_ms": 1_500, "transcript": "create a plan."},
            {"at_ms": 2_050, "audio_start_ms": 0, "audio_end_ms": speech_tail_ms.min(2_000), "transcript": "create a plan. Plan."}
        ],
        "finals": [
            {"at_ms": 3_200, "sample_start": 0, "sample_end": final_end, "text": final_text},
            {"at_ms": 4_000, "sample_start": final_end, "sample_end": 64_000, "text": ""}
        ]
    })))
    .await
    .unwrap()
}

#[tokio::test]
async fn s23_7_a_repeated_word_is_trimmed_after_silence_and_kept_when_spoken() {
    let silent = repeated_word(24_000, "Create a plan.").await;
    assert!(!shown(&silent, "plan. Plan"), "{:#?}", silent.snapshots);
    let spoken = repeated_word(32_160, "Create a plan. Plan.").await;
    assert!(shown_at(&spoken, 2_050).ends_with("plan. Plan."));
}
