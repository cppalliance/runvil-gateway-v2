//! The guard against text whisper invents over silence and noise (S-23.7).

use super::*;
const LIKELY_SILENT: f32 = 0.9;
const LOW_CONFIDENCE: f32 = -2.0;
const SPOKEN: &str = "ask not what your country can do for you";

fn stats(no_speech: Option<f32>, mean_log_probability: f32) -> TokenStats {
    TokenStats {
        no_speech,
        mean_log_probability: Some(mean_log_probability),
    }
}

fn confident() -> TokenStats {
    stats(Some(0.01), -0.1)
}

#[test]
fn s23_7_likely_silence_with_low_confidence_empties_the_interim_text() {
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(LIKELY_SILENT), LOW_CONFIDENCE)),
        ""
    );
}

#[test]
fn s23_7_a_no_speech_probability_at_the_threshold_keeps_the_text() {
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(0.6), LOW_CONFIDENCE)),
        SPOKEN
    );
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(0.6_f32.next_up()), LOW_CONFIDENCE)),
        "",
        "the next probability above 0.6 empties it"
    );
}

#[test]
fn s23_7_a_mean_log_probability_at_the_threshold_keeps_the_text() {
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(LIKELY_SILENT), -1.0)),
        SPOKEN
    );
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(LIKELY_SILENT), (-1.0_f32).next_down())),
        "",
        "the next mean below -1.0 empties it"
    );
}

#[test]
fn s23_7_confident_speech_keeps_its_text_even_when_whisper_suspects_silence() {
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(LIKELY_SILENT), -0.2)),
        SPOKEN
    );
    assert_eq!(
        guard_interim(SPOKEN, stats(Some(0.1), LOW_CONFIDENCE)),
        SPOKEN
    );
}

#[test]
fn s23_7_without_a_no_speech_probability_low_confidence_alone_empties_it() {
    assert_eq!(guard_interim(SPOKEN, stats(None, -1.0)), SPOKEN);
    assert_eq!(
        guard_interim(SPOKEN, stats(None, (-1.0_f32).next_down())),
        ""
    );
}

#[test]
fn s23_7_a_pass_without_tokens_is_never_emptied_for_confidence() {
    let no_tokens = TokenStats {
        no_speech: Some(LIKELY_SILENT),
        mean_log_probability: None,
    };
    assert_eq!(guard_interim(SPOKEN, no_tokens), SPOKEN);
}

#[test]
fn s23_7_the_mean_log_probability_averages_natural_logs() {
    assert_eq!(mean_log_probability([]), None);
    assert_eq!(mean_log_probability([1.0, 1.0]), Some(0.0));
    let mean = mean_log_probability([1.0, (-2.0_f32).exp()]).unwrap();
    assert!(
        (mean + 1.0).abs() < 1e-6,
        "mean of ln 1 and -2 is -1: {mean}"
    );
}

#[test]
fn s23_7_token_stats_take_the_highest_no_speech_probability_of_any_segment() {
    let stats = TokenStats::from_segments([(0.2, [0.5]), (0.7, [0.5]), (0.4, [0.5])]);
    assert_eq!(stats.no_speech, Some(0.7));
}

#[test]
fn s23_7_token_stats_average_every_token_of_every_segment_together() {
    let unlikely = (-3.0_f32).exp();
    let stats = TokenStats::from_segments([
        (0.1, vec![1.0]),
        (0.1, vec![]),
        (0.1, vec![unlikely, unlikely]),
    ]);
    let mean = stats.mean_log_probability.unwrap();
    assert!(
        (mean + 2.0).abs() < 1e-6,
        "mean of ln 1, -3 and -3 is -2, not a mean of means: {mean}"
    );
}

#[test]
fn s23_7_token_stats_of_a_pass_without_segments_are_empty() {
    let stats = TokenStats::from_segments(Vec::<(f32, Vec<f32>)>::new());
    assert_eq!(
        stats,
        TokenStats {
            no_speech: None,
            mean_log_probability: None,
        }
    );
}

#[test]
fn s23_7_clean_text_is_returned_exactly() {
    let text = "We choose  to go, to the moon.";
    assert_eq!(guard_interim(text, confident()), text);
}

#[test]
fn s23_7_a_word_repeated_four_times_collapses_to_one() {
    assert_eq!(
        guard_interim("the the the the cat sat", confident()),
        "the cat sat"
    );
}

#[test]
fn s23_7_a_phrase_loop_collapses_to_one_copy_ending_with_the_last_copy() {
    assert_eq!(
        guard_interim("And I said, I said, I said, I said. Hello", confident()),
        "And I said. Hello"
    );
    assert_eq!(
        guard_interim(
            "Then we go there, We go there, we go there, we go THERE. Done",
            confident()
        ),
        "Then we go THERE. Done",
        "case is ignored and the kept copy takes the run's last word"
    );
}

#[test]
fn s23_7_two_or_three_copies_are_emphasis_not_a_loop() {
    for text in [
        "it was very very good, good",
        "No no no, stop",
        "And I said, I said, I said. Hello",
        "Thank you. Thank you.",
        "you",
    ] {
        assert_eq!(guard_interim(text, confident()), text, "{text} stays");
    }
}
