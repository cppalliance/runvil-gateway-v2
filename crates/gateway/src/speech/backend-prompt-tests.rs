//! The vocabulary and text-so-far prompt (S-23.2). Counting whisper's own
//! tokens needs a real model, so these count one token per word; the real
//! check (milestone 20.13) covers whisper's counts.

use super::*;
use crate::speech::whisper::logged;
fn one_token_per_word(text: &str) -> usize {
    text.split_whitespace().count()
}

#[test]
fn s23_2_a_prompt_loses_null_bytes_and_keeps_its_last_800_characters() {
    assert_eq!(sanitize_prompt("hello"), "hello");
    assert_eq!(sanitize_prompt("a\0b"), "ab");
    assert_eq!(
        sanitize_prompt(&"x".repeat(MAX_PROMPT_CHARS + 100)).len(),
        MAX_PROMPT_CHARS
    );
    let multibyte = sanitize_prompt(&"é".repeat(MAX_PROMPT_CHARS + 10));
    assert!(multibyte.len() <= MAX_PROMPT_CHARS);
    assert!(multibyte.chars().all(|character| character == 'é'));
}

#[test]
fn s23_2_the_vocabulary_becomes_a_glossary_of_its_cleaned_terms() {
    assert_eq!(glossary_prompt(&[]), None);
    assert_eq!(glossary_prompt(&[String::new()]), None);
    assert_eq!(glossary_prompt(&[" \0 ".to_owned()]), None);
    let vocabulary: Vec<String> = [" tokio ", "ax\0um", ""].map(str::to_owned).into();
    assert_eq!(
        glossary_prompt(&vocabulary),
        Some("Glossary: tokio, axum.".to_owned())
    );
}

#[test]
fn s23_2_a_too_long_vocabulary_is_cut_to_fit_with_a_warning() {
    let terms: Vec<String> = (0..GLOSSARY_TOKEN_BUDGET * 2)
        .map(|index| format!("t{index}"))
        .collect();
    let kept = GLOSSARY_TOKEN_BUDGET - one_token_per_word("Glossary:");
    let mut fitted = None;
    let log = logged(|| {
        fitted = fit_glossary_counted(
            &terms,
            GLOSSARY_TOKEN_BUDGET,
            one_token_per_word,
            &mut false,
        );
    });
    assert_eq!(fitted, glossary_prompt(&terms[..kept]), "the leading terms");
    let fitted = fitted.unwrap();
    assert!(fitted.starts_with("Glossary: t0, t1, "));
    assert!(fitted.ends_with(&format!("t{}.", kept - 1)), "{fitted}");
    assert!(log.contains("WARN"), "{log}");
    assert!(
        log.contains("vocabulary cut to fit the speech model's prompt room"),
        "{log}"
    );
    assert!(log.contains(&format!("kept={kept}")), "{log}");
    assert!(
        log.contains(&format!("dropped={}", terms.len() - kept)),
        "{log}"
    );
}

#[test]
fn s23_2_a_vocabulary_that_fits_is_kept_whole_without_a_warning() {
    let terms: Vec<String> = ["MCP", "GGUF", "Lua"].map(str::to_owned).into();
    let mut fitted = None;
    let log = logged(|| {
        fitted = fit_glossary_counted(
            &terms,
            GLOSSARY_TOKEN_BUDGET,
            one_token_per_word,
            &mut false,
        );
    });
    assert_eq!(fitted.as_deref(), Some("Glossary: MCP, GGUF, Lua."));
    assert!(log.is_empty(), "{log}");
}

#[test]
fn s23_2_a_vocabulary_with_no_term_that_fits_is_left_out_with_a_warning() {
    let terms = vec!["a".repeat(MAX_PROMPT_CHARS)];
    let mut fitted = Some(String::new());
    let log = logged(|| {
        fitted = fit_glossary_counted(
            &terms,
            GLOSSARY_TOKEN_BUDGET,
            one_token_per_word,
            &mut false,
        );
    });
    assert_eq!(fitted, None);
    assert!(log.contains("no vocabulary term fits"), "{log}");
}

#[test]
fn s23_2_the_interim_prompt_is_the_glossary_alone_within_the_whole_budget() {
    let vocabulary = vec!["a".to_owned(); MAX_PROMPT_TOKENS * 2];
    let kept = MAX_PROMPT_TOKENS - one_token_per_word("Glossary:");
    let mut prompt = None;
    logged(|| prompt = interim_prompt_counted(&vocabulary, one_token_per_word, &mut false));
    assert_eq!(prompt, glossary_prompt(&vocabulary[..kept]));
    assert_eq!(
        interim_prompt_counted(&[], one_token_per_word, &mut false),
        None
    );
}

#[test]
fn s23_2_the_final_prompt_keeps_the_glossary_and_the_text_so_fars_end() {
    let glossary = "Glossary: MCP, GGUF, Lua.";
    assert_eq!(
        final_prompt_counted(None, "a\0b", one_token_per_word),
        "ab",
        "without a glossary, the text so far alone"
    );
    let long = final_prompt_counted(
        Some(glossary),
        &"a".repeat(MAX_PROMPT_CHARS * 2),
        one_token_per_word,
    );
    assert_eq!(long.len(), MAX_PROMPT_CHARS, "the character room");
    assert!(long.starts_with(glossary));
    let words = "x q z v j ".repeat(200);
    let cut = final_prompt_counted(Some(glossary), &words, one_token_per_word);
    assert!(cut.starts_with(glossary));
    assert!(
        one_token_per_word(&cut) <= MAX_PROMPT_TOKENS,
        "the token room"
    );
    assert!(
        cut.trim_end().ends_with("x q z v j"),
        "the text's end stays"
    );
    assert_eq!(
        final_prompt_counted(Some(glossary), "", one_token_per_word),
        glossary
    );
}

#[test]
fn s23_2_the_cut_is_warned_once_per_role_not_on_every_pass() {
    let terms: Vec<String> = (0..GLOSSARY_TOKEN_BUDGET * 2)
        .map(|index| format!("t{index}"))
        .collect();
    let mut interim_warned = false;
    let mut final_warned = false;
    let log = logged(|| {
        for _pass in 0..2 {
            interim_prompt_counted(&terms, one_token_per_word, &mut interim_warned);
        }
        for _pass in 0..2 {
            fit_glossary_counted(
                &terms,
                GLOSSARY_TOKEN_BUDGET,
                one_token_per_word,
                &mut final_warned,
            );
        }
    });
    let warnings = log.matches("vocabulary cut to fit").count();
    assert_eq!(warnings, 2, "one per role over two passes each: {log}");
    assert!(interim_warned && final_warned);
}
