//! Word end times from whisper's token times (S-23.7).

use super::*;
use std::time::Duration;
const WINDOW: u64 = 160_000;

fn ms(millis: u64) -> Duration {
    Duration::from_millis(millis)
}

#[test]
fn s23_7_a_token_opening_with_white_space_begins_a_word_and_any_other_extends_it() {
    let tokens = [
        (" And", ms(300)),
        (" so", ms(500)),
        (" Americ", ms(1_000)),
        ("ans", ms(1_250)),
    ];
    assert_eq!(word_ends(tokens, WINDOW), [4_800, 8_000, 20_000]);
}

#[test]
fn s23_7_punctuation_extends_the_word_it_follows() {
    let tokens = [(" you", ms(500)), (",", ms(600)), (" ask", ms(900))];
    assert_eq!(word_ends(tokens, WINDOW), [9_600, 14_400]);
}

#[test]
fn s23_7_a_first_token_without_white_space_begins_the_first_word() {
    let tokens = [("Ask", ms(400)), (" not", ms(700))];
    assert_eq!(word_ends(tokens, WINDOW), [6_400, 11_200]);
}

#[test]
fn s23_7_special_tokens_neither_begin_nor_extend_a_word() {
    let tokens = [
        ("[_BEG_]", ms(0)),
        (" ask", ms(400)),
        ("[_TT_35]", ms(700)),
        ("[_EOT_]", ms(900)),
    ];
    assert_eq!(word_ends(tokens, WINDOW), [6_400]);
}

#[test]
fn s23_7_a_white_space_token_ends_a_word_without_beginning_one() {
    let tokens = [(" ask", ms(400)), (" ", ms(500)), ("not", ms(700))];
    assert_eq!(word_ends(tokens, WINDOW), [6_400, 11_200]);
}

#[test]
fn s23_7_a_token_holding_several_words_ends_each_of_them() {
    let tokens = [(" ask not", ms(700)), (" what", ms(900))];
    assert_eq!(word_ends(tokens, WINDOW), [11_200, 11_200, 14_400]);
}

#[test]
fn s23_7_an_end_past_the_window_is_held_at_the_window_end() {
    let tokens = [(" ask", ms(400)), (" not", ms(1_200))];
    assert_eq!(word_ends(tokens, 16_000), [6_400, 16_000]);
}

#[test]
fn s23_7_there_is_one_end_per_word_of_the_spelled_text() {
    let tokens = [
        ("[_BEG_]", ms(0)),
        (" And", ms(300)),
        (" so", ms(500)),
        (" my", ms(700)),
        (" fellow", ms(900)),
        (" Americ", ms(1_100)),
        ("ans", ms(1_300)),
        (",", ms(1_350)),
        (" ask", ms(1_700)),
        (" not", ms(1_900)),
        (".", ms(2_000)),
        ("[_TT_100]", ms(2_000)),
    ];
    let spelled = tokens
        .iter()
        .map(|(text, _)| *text)
        .filter(|text| !text.starts_with("[_"))
        .collect::<String>();
    let ends = word_ends(tokens, WINDOW);
    assert_eq!(ends.len(), spelled.split_whitespace().count());
    assert_eq!(ends.len(), 7, "{spelled:?}");
    assert!(word_ends([], WINDOW).is_empty());
}
