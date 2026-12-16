use super::KEPT_LIMIT;
use super::delimiter_shaped;
use super::source;
use super::tests::Builder;
use std::time::Duration;
use std::time::Instant;
#[test]
fn s5_23_delimiter_shaped_tokens_are_whole_angle_or_square_words() {
    for yes in [
        "<s>",
        "<|im_start|>",
        "<think>",
        "[INST]",
        "<a=b>",
        "[/INST]",
    ] {
        assert!(delimiter_shaped(yes), "{yes}");
    }
    let long_angle = format!("<{}>", "x".repeat(61));
    let long_square = format!("[{}]", "x".repeat(41));
    for no in [
        "hello",
        "<>",
        "[]",
        "<a b>",
        "[a b]",
        "<a<b>",
        "[a[b]",
        "<a>>",
        "<a>b",
        "x<a>",
        "<",
        "[",
        &long_angle,
        &long_square,
    ] {
        assert!(!delimiter_shaped(no), "{no}");
    }
    assert!(delimiter_shaped(&format!("<{}>", "x".repeat(60))));
    assert!(delimiter_shaped(&format!("[{}]", "x".repeat(40))));
    // Lengths count characters, not bytes.
    assert!(delimiter_shaped(&format!("<{}>", "é".repeat(60))));
}

#[test]
fn s5_23_the_header_gives_the_delimiter_shaped_tokens_the_special_ones_and_the_template() {
    let bytes = Builder::new()
        .u32("tokenizer.ggml.eos_token_id", 2)
        .strings(
            "tokenizer.ggml.tokens",
            &["hello", "<s>", "</s>", "<|im_start|>", "plain text"],
        )
        .u32("tokenizer.ggml.bos_token_id", 1)
        .u32("tokenizer.ggml.padding_token_id", 4)
        .u32("tokenizer.ggml.unknown_token_id", 99)
        .string("tokenizer.chat_template", "{{ bos_token }}")
        .bytes();
    let found = source(&bytes[..]).unwrap();
    assert_eq!(found.tokens, ["<s>", "</s>", "<|im_start|>"]);
    assert_eq!(
        found.specials,
        [
            ("bos_token", "<s>".to_owned()),
            ("eos_token", "</s>".to_owned())
        ]
    );
    assert_eq!(found.template.as_deref(), Some("{{ bos_token }}"));
}

#[test]
fn s5_23_a_header_without_a_vocabulary_or_not_gguf() {
    let found = source(&Builder::new().string("general.name", "x").bytes()[..]).unwrap();
    assert!(found.tokens.is_empty() && found.specials.is_empty());
    assert_eq!(found.template, None);
    assert!(source(&b"not gguf at all"[..]).is_none());
}

#[test]
fn s5_23_a_hostile_vocabulary_is_bounded_in_time_and_memory() {
    // More delimiter-shaped tokens than are kept.
    let many: Vec<String> = (0..KEPT_LIMIT + 500).map(|n| format!("<t{n}>")).collect();
    let refs: Vec<&str> = many.iter().map(String::as_str).collect();
    let bytes = Builder::new()
        .strings("tokenizer.ggml.tokens", &refs)
        .bytes();
    let found = source(&bytes[..]).unwrap();
    assert_eq!(found.tokens.len(), KEPT_LIMIT);
    // A huge count of tokens in a tiny file.
    let mut bytes = b"GGUF".to_vec();
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(0u64.to_le_bytes());
    bytes.extend(1u64.to_le_bytes());
    let key = "tokenizer.ggml.tokens";
    bytes.extend((key.len() as u64).to_le_bytes());
    bytes.extend(key.as_bytes());
    bytes.extend(9u32.to_le_bytes());
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(u64::MAX.to_le_bytes());
    bytes.extend(3u64.to_le_bytes());
    bytes.extend(b"<a>");
    let started = Instant::now();
    let found = source(&bytes[..]);
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(found.is_none_or(|found| found.tokens.len() <= KEPT_LIMIT));
    // A token of a billion bytes is skipped, never allocated.
    let mut bytes = b"GGUF".to_vec();
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(0u64.to_le_bytes());
    bytes.extend(1u64.to_le_bytes());
    bytes.extend((key.len() as u64).to_le_bytes());
    bytes.extend(key.as_bytes());
    bytes.extend(9u32.to_le_bytes());
    bytes.extend(8u32.to_le_bytes());
    bytes.extend(1u64.to_le_bytes());
    bytes.extend(1_000_000_000u64.to_le_bytes());
    assert!(source(&bytes[..]).is_none_or(|found| found.tokens.is_empty()));
}
