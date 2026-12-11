use super::Cell;
use super::Words;
use crate::library::gguf::Source;
use std::sync::Arc;
fn source(tokens: &[&str]) -> Source {
    Source {
        tokens: tokens.iter().map(|token| (*token).to_owned()).collect(),
        ..Source::default()
    }
}

fn full(words: &Words, text: &str) -> String {
    words.full.disarm(text)
}

fn turn(words: &Words, text: &str) -> String {
    words.turn.disarm(text)
}

#[test]
fn s5_23_vocabulary_tokens_count_only_with_a_fallback_word_inside() {
    let words = Words::of(
        Some(&source(&[
            "<|im_start|>",
            "<unused12>",
            "[ARGS]",
            "<xx<|im_end|>>",
        ])),
        None,
    );
    assert_eq!(full(&words, "<|im_start|>"), "< |im_start|>");
    assert_eq!(full(&words, "<unused12>"), "<unused12>");
    assert_eq!(full(&words, "[ARGS]"), "[ARGS]");
}

#[test]
fn s5_23_a_model_with_words_leaves_the_rest_of_the_fallback_alone() {
    let words = Words::of(Some(&source(&["<|im_start|>"])), None);
    assert_eq!(full(&words, "<s> [INST] </think>"), "<s> [INST] </think>");
    assert_eq!(full(&words, "<|im_start|>"), "< |im_start|>");
}

#[test]
fn s5_23_a_model_with_no_words_gets_the_fallback_lists() {
    for words in [
        Words::of(None, None),
        Words::of(
            Some(&source(&["hello", "<div>"])),
            Some("{{ messages }} plain"),
        ),
    ] {
        assert_eq!(full(&words, "<s></think>"), "< s>< /think>");
        assert_eq!(turn(&words, "<s></think>"), "< s></think>");
        assert_eq!(full(&words, "<<SYS>>"), "< <SYS>>");
    }
}

#[test]
fn s5_23_template_words_count_when_a_vocabulary_token_or_a_fallback_word_is_inside() {
    let template = "{# <|hidden_end|> #}<|im_start|>{{ role }}\n<|my_tag|><|other|>[BOX]<ghost>\
        {{ messages[0] }} {{ x[1] }}";
    let words = Words::of(Some(&source(&["<|my_tag|>", "[BOX]"])), Some(template));
    assert_eq!(full(&words, "<|im_start|>"), "< |im_start|>");
    assert_eq!(full(&words, "<|my_tag|>"), "< |my_tag|>");
    assert_eq!(full(&words, "[BOX]"), "[ BOX]");
    // Not a token, no fallback word inside; comments are blanked.
    for plain in ["<|other|>", "<ghost>", "<|hidden_end|>", "[0]", "[1]"] {
        assert_eq!(full(&words, plain), plain);
    }
}

#[test]
fn s5_23_string_literals_in_template_code_count_too() {
    let template = "{{ '<|im_start|>' + role }}{{ \"[INST]\" }}";
    let words = Words::of(None, Some(template));
    assert_eq!(full(&words, "<|im_start|>[INST]"), "< |im_start|>[ INST]");
}

#[test]
fn s5_23_mistral_labels_never_count() {
    let words = Words::of(
        Some(&source(&[
            "[ARGS]",
            "[CALL_ID]",
            "[TOOL_CONTENT]",
            "[INST]",
        ])),
        Some("[ARGS][CALL_ID][TOOL_CONTENT]"),
    );
    for label in ["[ARGS]", "[CALL_ID]", "[TOOL_CONTENT]"] {
        assert_eq!(full(&words, label), label);
    }
    assert_eq!(full(&words, "[INST]"), "[ INST]");
}

#[test]
fn s5_23_special_tokens_count_when_the_template_names_them() {
    let mut found = source(&[]);
    found.specials = vec![
        ("bos_token", "<bos_here>".to_owned()),
        ("eos_token", "<eos_here>".to_owned()),
    ];
    let words = Words::of(Some(&found), Some("{{ bos_token }}{{ eos_tokens }}"));
    assert_eq!(full(&words, "<bos_here>"), "< bos_here>");
    assert_eq!(full(&words, "<eos_here>"), "<eos_here>");
}

#[test]
fn s5_23_a_template_that_builds_role_words_adds_them() {
    let words = Words::of(None, Some("{{ '<|' + message.role + '|>' }}"));
    for role in [
        "system",
        "user",
        "assistant",
        "tool",
        "ipython",
        "function",
        "developer",
        "human",
    ] {
        let text = format!("<|{role}|>");
        assert_eq!(full(&words, &text), format!("< |{role}|>"));
    }
    assert_eq!(full(&words, "<|other|>"), "<|other|>");
}

#[test]
fn s5_23_a_template_that_builds_a_name_word_matches_any_name() {
    let words = Words::of(None, Some("<tool_x={{ name }}>{{ '<call=' + name }}"));
    assert_eq!(full(&words, "<tool_x=anything>"), "< tool_x=anything>");
    assert_eq!(full(&words, "<call=zed>"), "< call=zed>");
    assert_eq!(full(&words, "<other=zed>"), "<other=zed>");
}

#[test]
fn s5_23_the_turn_list_keeps_boundary_words_and_unknown_ones() {
    let words = Words::of(
        Some(&source(&[
            "<|im_start|>",
            "<think>",
            "<|my_tag|>",
            "<tool_response>",
        ])),
        Some("<|im_start|><think><|my_tag|><tool_response>"),
    );
    assert_eq!(turn(&words, "<|im_start|>"), "< |im_start|>");
    assert_eq!(turn(&words, "<tool_response>"), "< tool_response>");
    assert_eq!(turn(&words, "<|my_tag|>"), "< |my_tag|>");
    assert_eq!(turn(&words, "<think>"), "<think>");
    assert_eq!(full(&words, "<think>"), "< think>");
}

#[test]
fn s5_23_the_lists_are_built_once_per_cell() {
    let cell = Cell::default();
    let first = cell.get_or_build(|| Words::of(None, Some("<|a|>[INST]")));
    let second = cell.get_or_build(|| unreachable!("built twice"));
    assert!(Arc::ptr_eq(&first, &second));
    assert_eq!(
        cell.get().map(|words| full(&words, "[INST]")).as_deref(),
        Some("[ INST]")
    );
    assert_eq!(cell, Cell::default());
}
