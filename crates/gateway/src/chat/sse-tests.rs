//! Generated and fuzzed inputs exercise the production stream splitter.

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed, TestRunner};

use super::{Splitter, data};

const SEED: u64 = 0x5eed_2026_1214;

fn runner() -> TestRunner {
    TestRunner::new(Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    })
}

// A deliberately simple oracle: recognize a delimiter at each byte end.
// It does not use the production delimiter search or its state.
fn reference(bytes: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut events = Vec::new();
    let mut start = 0;
    for end in 1..=bytes.len() {
        let pending = &bytes[start..end];
        if pending.ends_with(b"\n\n") || pending.ends_with(b"\r\n\r\n") {
            events.push(pending.to_vec());
            start = end;
        }
    }
    (events, bytes[start..].to_vec())
}

fn check_chunks(bytes: &[u8], sizes: &[u8]) {
    let expected = reference(bytes);
    let mut splitter = Splitter::default();
    let mut events = Vec::new();
    let mut offset = 0;
    let mut turn = 0;
    while offset < bytes.len() {
        assert!(splitter.push(&[]).is_empty());
        let width = sizes.get(turn % sizes.len().max(1)).copied().unwrap_or(0);
        let end = (offset + usize::from(width) + 1).min(bytes.len());
        events.extend(splitter.push(&bytes[offset..end]));
        offset = end;
        turn += 1;
    }
    assert_eq!(splitter.is_empty(), expected.1.is_empty());
    let tail = splitter.take();
    assert_eq!((&events, &tail), (&expected.0, &expected.1));
    let reconstructed: Vec<u8> = events.iter().flatten().chain(&tail).copied().collect();
    assert_eq!(reconstructed, bytes, "no bytes lost or duplicated");
    for event in &events {
        let _ = data(event);
    }
    // Taking a partial event resets delimiter recognition as well as bytes.
    assert!(splitter.is_empty());
    assert!(splitter.push(b"\n").is_empty());
    assert_eq!(splitter.take(), b"\n");
    assert!(splitter.push(b"data: fresh\n").is_empty());
    assert_eq!(splitter.push(b"\n"), vec![b"data: fresh\n\n".to_vec()]);
}

#[test]
fn s8_1_property_arbitrary_bytes_are_independent_of_network_chunking() {
    let inputs = (
        prop::collection::vec(any::<u8>(), 0..2048),
        prop::collection::vec(any::<u8>(), 0..32),
    );
    runner()
        .run(&inputs, |(bytes, sizes)| {
            check_chunks(&bytes, &sizes);
            Ok(())
        })
        .unwrap_or_else(|failure| panic!("seed={SEED:#x}: {failure}"));
}

#[test]
fn s8_1_property_valid_events_preserve_unicode_and_multiline_data() {
    let inputs = (
        prop::collection::vec("[^\r\n]{0,48}", 0..16),
        any::<bool>(),
        prop::collection::vec(any::<u8>(), 0..32),
    );
    runner()
        .run(&inputs, |(lines, crlf, sizes)| {
            let newline = if crlf { "\r\n" } else { "\n" };
            let mut event = format!(": comment{newline}");
            for line in &lines {
                write!(event, "data: {line}{newline}").unwrap();
            }
            write!(event, "data: [DONE]{newline}{newline}").unwrap();
            let mut expected = lines;
            expected.push("[DONE]".to_owned());
            prop_assert_eq!(data(event.as_bytes()), Some(expected.join("\n")));
            check_chunks(event.as_bytes(), &sizes);
            Ok(())
        })
        .unwrap_or_else(|failure| panic!("seed={SEED:#x}: {failure}"));
}

#[test]
fn s8_1_fuzz_regressions_cover_delimiters_truncation_and_invalid_utf8() {
    for bytes in [
        &b""[..],
        b"\r\n\r\n\n\n",
        b"\n\r\n\r\n",
        b"data: \xf0\x9f\x92\xa9\n\ndata: \xff\xfe\r\n\r\n",
        b"data: one\ndata: two\n\ndata: [DONE]\r\n\r",
    ] {
        for end in 0..=bytes.len() {
            check_chunks(&bytes[..end], &[0]);
            check_chunks(&bytes[..end], &[1, 3, 0, 7]);
        }
    }
}

#[test]
fn s8_1_taking_a_partial_delimiter_starts_a_fresh_event() {
    for partial in [&b"\n"[..], b"\r\n\r"] {
        let mut splitter = Splitter::default();
        assert!(splitter.push(partial).is_empty());
        assert_eq!(splitter.take(), partial);
        assert!(splitter.push(b"\n").is_empty());
        assert_eq!(splitter.take(), b"\n");
    }
}

// Ordinary runs use the fixed-seed properties above. This entry is built
// only by cargo-bolero, whose command supplies an explicit seed and budget.
#[cfg(fuzzing)]
#[test]
fn s8_1_fuzz_sse() {
    bolero::check!()
        .with_max_len(4096)
        .for_each(|bytes: &[u8]| {
            check_chunks(bytes, bytes.get(..16).unwrap_or(bytes));
            check_chunks(bytes, &[0]);
        });
}
