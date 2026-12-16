use super::GIB;
use super::allowed;
use super::estimate;
use super::limit;
use super::not_saved;
use crate::library::gguf::Header;
use std::ffi::OsString;
fn args(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}

/// A header of 2 layers, 64 wide, 4 heads, 2 of them for the cache: 32
/// numbers per layer and token for each of keys and values.
fn header() -> Header {
    let mut header = Header::default();
    header.block_count = Some(2);
    header.embedding_length = Some(64);
    header.head_count = Some(4);
    header.head_count_kv = Some(2);
    header
}

#[test]
fn s10_21_the_limit_is_10_gib_or_the_environment_value() {
    assert_eq!(limit(None), 10_737_418_240);
    assert_eq!(limit(Some("5000")), 5000);
    for bad in ["0", "abc", "-1", "12.5", ""] {
        assert_eq!(limit(Some(bad)), 10_737_418_240, "{bad:?}");
    }
}

#[test]
fn s10_21_nothing_is_saved_above_the_limit() {
    assert!(allowed(Some(1001), 1000, Some(u64::MAX)).is_err());
    assert!(allowed(Some(1000), 1000, Some(u64::MAX)).is_ok());
    assert!(
        allowed(Some(1001), 1000, None).is_err(),
        "free space unknown does not lift the limit"
    );
}

#[test]
fn s10_21_nothing_is_saved_with_less_than_the_estimate_plus_1_gib_free() {
    assert!(allowed(Some(100), 1000, Some(100 + GIB - 1)).is_err());
    assert!(allowed(Some(100), 1000, Some(100 + GIB)).is_ok());
}

#[test]
fn s10_21_an_unknown_estimate_counts_as_the_limit_plus_1_gib() {
    assert!(allowed(None, 1000, Some(1000 + GIB - 1)).is_err());
    assert!(allowed(None, 1000, Some(1000 + GIB)).is_ok());
}

#[test]
fn s10_21_free_space_that_cannot_be_read_lets_the_save_go_ahead() {
    assert!(allowed(Some(1), 1000, None).is_ok());
    assert!(allowed(None, 1000, None).is_ok());
}

#[test]
fn s10_21_the_estimate_follows_the_context_the_layers_and_the_memory_formats() {
    // 2 layers x 1000 tokens x 32 numbers x (keys + values) x 2 bytes.
    assert_eq!(estimate(&header(), &args(&[]), Some(1000)), Some(256_000));
    // `-c` wins over the context the model server reports.
    assert_eq!(
        estimate(&header(), &args(&["-c", "2000"]), Some(1000)),
        Some(512_000)
    );
    assert_eq!(
        estimate(&header(), &args(&["--ctx-size", "2000"]), None),
        Some(512_000)
    );
    // 8-bit formats take 34 bytes for 32 numbers.
    assert_eq!(
        estimate(
            &header(),
            &args(&["-ctk", "q8_0", "--cache-type-v", "q8_0"]),
            Some(1000)
        ),
        Some(136_000)
    );
    // No cache heads given: as many as the heads.
    let mut wide = header();
    wide.head_count_kv = None;
    assert_eq!(estimate(&wide, &args(&[]), Some(1000)), Some(512_000));
}

#[test]
fn s10_21_an_estimate_needs_the_header_and_a_context() {
    assert_eq!(estimate(&Header::default(), &args(&[]), Some(1000)), None);
    assert_eq!(estimate(&header(), &args(&[]), None), None);
    assert_eq!(estimate(&header(), &args(&["-c", "0"]), None), None);
}

#[test]
fn s10_18_a_model_server_without_a_save_folder_saves_nothing() {
    assert!(not_saved(&args(&["--metrics"]), None).is_some());
    assert!(not_saved(&args(&["--slot-save-path", "x"]), None).is_none());
}

#[test]
fn s10_18_a_prompt_cache_that_is_off_saves_nothing() {
    let folder = ["--slot-save-path", "x"];
    let with = |more: &[&str]| args(&[&folder[..], more].concat());
    assert!(not_saved(&with(&["--no-cache-prompt"]), None).is_some());
    assert!(not_saved(&with(&["--cache-prompt", "--no-cache-prompt"]), None).is_some());
    assert!(not_saved(&with(&["--no-cache-prompt", "--cache-prompt"]), None).is_none());
    assert!(not_saved(&with(&["--cache-prompt"]), None).is_none());
}

#[test]
fn s10_18_a_sliding_window_needs_swa_full_to_save() {
    let mut windowed = header();
    windowed.sliding_window = Some(512);
    let folder = args(&["--slot-save-path", "x"]);
    assert!(not_saved(&folder, Some(&windowed)).is_some());
    let full = args(&["--slot-save-path", "x", "--swa-full"]);
    assert!(not_saved(&full, Some(&windowed)).is_none());
    assert!(not_saved(&folder, Some(&header())).is_none());
}
