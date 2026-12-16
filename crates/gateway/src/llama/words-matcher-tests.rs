use super::Matcher;
fn fallback() -> Matcher {
    Matcher::of(&["<|im_end|>", "</think>", "[INST]", "<<SYS>>"], true)
}

#[test]
fn s5_24_a_space_goes_after_the_first_character_of_each_match() {
    let words = fallback();
    assert_eq!(words.disarm("a</think>b"), "a< /think>b");
    assert_eq!(
        words.disarm("<|im_end|><|im_end|>"),
        "< |im_end|>< |im_end|>"
    );
    assert_eq!(words.disarm("[INST] hi [INST]"), "[ INST] hi [ INST]");
    assert_eq!(words.disarm("<<SYS>>"), "< <SYS>>");
}

#[test]
fn s5_24_a_closing_bar_word_matches_with_either_closing() {
    let words = fallback();
    assert_eq!(words.disarm("<|im_end>"), "< |im_end>");
    // Only with the fallback list: a model's own word matches only itself.
    let own = Matcher::of(&["<|im_end|>"], false);
    assert_eq!(own.disarm("<|im_end>"), "<|im_end>");
}

#[test]
fn s5_24_plain_text_is_untouched() {
    let words = fallback();
    for text in [
        "<div>",
        "List<String>",
        "a[1]",
        "x < y",
        "<thinking>",
        "[ARGS]",
        "<param>",
        "<s>",
        "",
        "é<",
        "[",
        "<|im_en",
    ] {
        assert_eq!(words.disarm(text), text);
    }
}

#[test]
fn s5_23_a_name_word_matches_any_name() {
    let words = Matcher::of(&["<NAME=example>"], false);
    assert_eq!(words.disarm("<NAME=other>"), "< NAME=other>");
    assert_eq!(words.disarm("<NAME=a b>"), "<NAME=a b>");
    assert_eq!(words.disarm("<NAME=>"), "<NAME=>");
}

#[test]
fn s5_23_an_attribute_word_matches_any_value() {
    let words = Matcher::of(&[r#"<a b="x">"#], false);
    assert_eq!(
        words.disarm(r#"<a   b="other value">"#),
        r#"< a   b="other value">"#
    );
    assert_eq!(words.disarm(r#"<a b="x>">"#), r#"<a b="x>">"#);
    assert_eq!(words.disarm(r#"<a c="x">"#), r#"<a c="x">"#);
}

#[test]
fn s5_23_a_full_width_word_matches_with_any_separator() {
    let words = Matcher::of(&["<｜begin▁of▁sentence｜>"], false);
    for text in [
        "<｜begin▁of▁sentence｜>",
        "<｜begin_of_sentence｜>",
        r"<｜begin\_of\_sentence｜>",
        "<｜begin of sentence｜>",
        "<｜begin▁of_sentence｜>",
    ] {
        let expected = format!("< {}", &text[1..]);
        assert_eq!(words.disarm(text), expected);
    }
    assert_eq!(
        words.disarm("<｜beginofsentence｜>"),
        "<｜beginofsentence｜>"
    );
}

#[test]
fn s5_23_longer_words_are_tried_first() {
    let words = Matcher::of(&["<a", "<a>b>"], false);
    assert_eq!(words.disarm("<a>b>"), "< a>b>");
    assert_eq!(words.disarm("<a>"), "< a>");
    // Two words sharing a start: the longer match wins whatever the order.
    let words = Matcher::of(&["<a>b>", "<a>"], false);
    assert_eq!(words.disarm("<a>b>"), "< a>b>");
    assert_eq!(words.disarm("<a>c"), "< a>c");
}

#[test]
fn s5_24_finds_says_whether_a_word_is_inside() {
    let words = fallback();
    assert!(words.finds("xx<|im_end|>"));
    assert!(!words.finds("<div>"));
}

#[test]
fn s5_24_a_matcher_with_no_words_changes_nothing() {
    assert_eq!(Matcher::of(&[], false).disarm("</think>"), "</think>");
}
