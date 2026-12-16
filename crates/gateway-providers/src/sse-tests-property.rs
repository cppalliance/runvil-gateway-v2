//! Generated and fuzzed inputs exercise the production stream splitter.

use std::fmt::Write as _;

use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed, TestRunner};

use super::{SseSplitter as Splitter, data};
use crate::error::ProviderError;

const SEED: u64 = 0x5eed_2026_1214;

fn runner() -> TestRunner {
    TestRunner::new(Config {
        cases: 512,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    })
}

// Parse complete line-ending tokens from scratch. This deliberately keeps
// the simple scanning specification independent of the incremental DFA.
pub(super) fn reference(bytes: &[u8]) -> (Vec<Vec<u8>>, Vec<u8>) {
    let mut events = Vec::new();
    let mut start = 0;
    let mut at = 0;
    let mut previous_break = false;
    while at < bytes.len() {
        let width = if bytes[at..].starts_with(b"\r\n") {
            2
        } else if matches!(bytes[at], b'\r' | b'\n') {
            1
        } else {
            previous_break = false;
            at += 1;
            continue;
        };
        if previous_break {
            let end = at + width;
            if end == bytes.len() && bytes[at] == b'\r' && width == 1 {
                break;
            }
            events.push(bytes[start..end].to_vec());
            start = end;
            previous_break = false;
        } else {
            previous_break = true;
        }
        at += width;
    }
    (events, bytes[start..].to_vec())
}

fn pushed(splitter: &mut Splitter, bytes: &[u8]) -> Vec<Vec<u8>> {
    let result = splitter.push(bytes);
    assert!(result.is_ok(), "unexpected cap error: {result:?}");
    result.unwrap_or_default()
}

fn check_chunks(bytes: &[u8], sizes: &[u8]) -> Vec<Vec<u8>> {
    let expected = reference(bytes);
    let mut splitter = Splitter::default();
    let mut events = Vec::new();
    let mut offset = 0;
    let mut turn = 0;
    while offset < bytes.len() {
        assert!(pushed(&mut splitter, &[]).is_empty());
        let width = sizes.get(turn % sizes.len().max(1)).copied().unwrap_or(0);
        let end = (offset + usize::from(width) + 1).min(bytes.len());
        events.extend(pushed(&mut splitter, &bytes[offset..end]));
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
    assert!(pushed(&mut splitter, b"\n").is_empty());
    assert_eq!(splitter.take(), b"\n");
    assert!(pushed(&mut splitter, b"data: fresh\n").is_empty());
    assert_eq!(
        pushed(&mut splitter, b"\n"),
        vec![b"data: fresh\n\n".to_vec()]
    );
    events
}

// The selector chooses a field spelling, line ending, and event boundary.
// Values are bytes so structured cases still reach lossy UTF-8 decoding.
type Field = (u8, Vec<u8>);

fn check_fields(fields: &[Field], sizes: &[u8]) {
    let mut wire = Vec::new();
    let mut expected = Vec::new();
    let mut values = Vec::new();
    let mut unfinished = false;
    let mut newline: &[u8] = b"\n";
    for (selector, payload) in fields.iter().take(32) {
        // Construct line contents directly, without rejecting generated cases.
        let payload: Vec<u8> = payload
            .iter()
            .take(64)
            .map(|&byte| {
                if matches!(byte, b'\r' | b'\n') {
                    b'x'
                } else {
                    byte
                }
            })
            .collect();
        let (prefix, retained): (&[u8], Option<&str>) = match selector % 8 {
            0 => (b"data:", Some("")),
            1 => (b"data: ", Some("")),
            2 => (b"data:  ", Some(" ")),
            3 => (b"data:\t", Some("\t")),
            4 => (b": data:", None),
            5 => (b"event:", None),
            6 => (b"id:", None),
            _ => (b"Data:", None),
        };
        if let Some(retained) = retained {
            // Expected values come from the generated fields, never by parsing
            // the serialized wire or calling the production data function.
            // Without a separator space, a payload's first space itself serves
            // as the optional separator and is not part of the decoded value.
            let value = if selector % 8 == 0 && payload.first() == Some(&b' ') {
                &payload[1..]
            } else {
                &payload
            };
            values.push(format!("{retained}{}", String::from_utf8_lossy(value)));
        }
        newline = match (selector / 8) % 3 {
            0 => b"\n",
            1 => b"\r\n",
            _ => b"\r",
        };
        wire.extend_from_slice(prefix);
        wire.extend_from_slice(&payload);
        wire.extend_from_slice(newline);
        unfinished = true;
        if selector & 16 != 0 {
            wire.extend_from_slice(newline);
            expected.push((!values.is_empty()).then(|| values.join("\n")));
            values.clear();
            unfinished = false;
        }
    }
    if unfinished {
        wire.extend_from_slice(newline);
        expected.push((!values.is_empty()).then(|| values.join("\n")));
    }
    wire.extend_from_slice(b"data: unfinished\r");
    for chunking in [sizes, &[0][..]] {
        let events = check_chunks(&wire, chunking);
        let actual: Vec<_> = events.iter().map(|event| data(event)).collect();
        assert_eq!(actual, expected, "fields={fields:?}, chunks={chunking:?}");
    }
}

#[test]
fn s8_1_property_structured_streams_preserve_field_semantics() {
    let payload = prop_oneof![
        prop::collection::vec(any::<u8>(), 0..65),
        "[^\r\n]{0,16}".prop_map(String::into_bytes),
        Just(Vec::new()),
        Just(b" \t value ".to_vec()),
    ];
    let inputs = (
        prop::collection::vec((0u8..32, payload), 0..33),
        prop::collection::vec(any::<u8>(), 0..32),
    );
    runner()
        .run(&inputs, |(fields, sizes)| {
            check_fields(&fields, &sizes);
            Ok(())
        })
        .unwrap_or_else(|failure| panic!("seed={SEED:#x}: {failure}"));
}

#[test]
fn s8_1_structured_fields_cover_empty_values_whitespace_and_invalid_utf8() {
    for payload in [
        &b""[..],
        b" \t value ",
        "\u{1f4a9}".as_bytes(),
        b"\xff\xf0\x9f",
    ] {
        for selector in 0..32 {
            check_fields(&[(selector, payload.to_vec())], &[1, 0, 7]);
        }
        let fields: Vec<_> = (0..32)
            .map(|selector| (selector, payload.to_vec()))
            .collect();
        check_fields(&fields, &[1, 0, 7]);
    }
}

#[derive(Clone, Debug)]
enum Operation {
    Push(Vec<u8>),
    Take,
    Inspect,
}

fn check_operations(operations: &[Operation]) {
    check_capped_operations(operations, 16 * 1024 * 1024);
}

fn reference_push(
    pending: &mut Vec<u8>,
    bytes: &[u8],
    limit: usize,
) -> Result<Vec<Vec<u8>>, ProviderError> {
    let mut emitted = Vec::new();
    for byte in bytes {
        pending.push(*byte);
        let (events, tail) = reference(pending);
        if tail.len() > limit || events.iter().any(|event| event.len() > limit) {
            pending.clear();
            return Err(ProviderError::EventTooLarge { limit });
        }
        emitted.extend(events);
        *pending = tail;
    }
    Ok(emitted)
}

fn check_capped_operations(operations: &[Operation], limit: usize) {
    let mut splitter = Splitter::new().with_max_event_bytes(limit);
    let mut pending = Vec::new();
    for (step, operation) in operations.iter().enumerate() {
        match operation {
            Operation::Push(bytes) => {
                let expected = reference_push(&mut pending, bytes, limit);
                assert_eq!(
                    splitter.push(bytes),
                    expected,
                    "limit={limit}, step={step}: {operation:?}"
                );
            }
            Operation::Take => {
                assert_eq!(splitter.take(), pending, "step={step}: {operation:?}");
                pending.clear();
            }
            Operation::Inspect => {}
        }
        assert_eq!(
            splitter.is_empty(),
            pending.is_empty(),
            "step={step}: {operation:?}"
        );
    }
    assert_eq!(splitter.take(), pending, "final retained bytes");
    assert!(splitter.is_empty());
}

#[test]
fn s8_1_property_operations_agree_with_the_model_after_every_step() {
    // Bias a second byte strategy toward delimiters: uniform random bytes
    // rarely finish an event, particularly between successive take calls.
    let chunks = prop_oneof![
        prop::collection::vec(any::<u8>(), 0..65),
        prop::collection::vec(prop_oneof![Just(b'\r'), Just(b'\n'), any::<u8>()], 0..65),
        Just(Vec::new()),
    ];
    let operation = prop_oneof![
        4 => chunks.prop_map(Operation::Push),
        2 => Just(Operation::Take),
        1 => Just(Operation::Inspect),
    ];
    runner()
        .run(&prop::collection::vec(operation, 0..65), |operations| {
            check_operations(&operations);
            Ok(())
        })
        .unwrap_or_else(|failure| panic!("seed={SEED:#x}: {failure}"));
}

#[test]
fn s8_1_stateful_operations_emit_at_boundaries_and_reset_after_each_take() {
    use Operation::{Inspect, Push, Take};
    check_operations(&[
        Inspect,
        Take,
        Push(b"\r\n\r".to_vec()),
        Inspect,
        Push(Vec::new()),
        Take,
        Take,
        Push(b"\n".to_vec()),
        Inspect,
        Push(b"\ndata: one\r\n\r\ndata: two\n\ntail".to_vec()),
        Take,
        Push(b"\n".to_vec()),
        Push(b"\n".to_vec()),
        Inspect,
    ]);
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
        assert!(pushed(&mut splitter, partial).is_empty());
        assert_eq!(splitter.take(), partial);
        assert!(pushed(&mut splitter, b"\n").is_empty());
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
            let operations: Vec<_> = bytes
                .chunks(65)
                .map(|part| match part[0] % 3 {
                    0 => Operation::Push(part[1..].to_vec()),
                    1 => Operation::Take,
                    _ => Operation::Inspect,
                })
                .collect();
            check_operations(&operations);
        });
}

#[cfg(fuzzing)]
#[test]
fn s8_1_fuzz_structured_sse() {
    let fields = bolero::r#gen::<Vec<Field>>()
        .with()
        .len(0..=32usize)
        .values((0u8..32, bolero::r#gen::<Vec<u8>>().with().len(0..=64usize)));
    let sizes = bolero::r#gen::<Vec<u8>>().with().len(0..32usize);
    bolero::check!()
        .with_max_len(4096)
        .with_generator((fields, sizes))
        .for_each(|(fields, sizes)| check_fields(fields, sizes));
}

#[test]
fn s8_1_property_event_caps_and_recovery_agree_after_every_operation() {
    let bytes = prop::collection::vec(prop_oneof![Just(b'\r'), Just(b'\n'), any::<u8>()], 0..65);
    let operation = prop_oneof![
        4 => bytes.prop_map(Operation::Push),
        1 => Just(Operation::Take),
        1 => Just(Operation::Inspect),
    ];
    runner()
        .run(
            &(0usize..65, prop::collection::vec(operation, 0..65)),
            |(limit, operations)| {
                check_capped_operations(&operations, limit);
                Ok(())
            },
        )
        .unwrap_or_else(|failure| panic!("seed={SEED:#x}: {failure}"));
}

#[test]
fn s8_1_exact_cap_waits_for_crlf_and_errors_reset_the_delimiter() {
    let mut splitter = Splitter::new().with_max_event_bytes(3);
    assert!(splitter.push(b"x\r\r").unwrap().is_empty());
    assert_eq!(splitter.push(b"y").unwrap(), [b"x\r\r".to_vec()]);
    assert_eq!(splitter.take(), b"y");
    assert!(splitter.push(b"x\r\r").unwrap().is_empty());
    assert_eq!(
        splitter.push(b"\nignored"),
        Err(ProviderError::EventTooLarge { limit: 3 })
    );
    assert!(splitter.is_empty());
    assert!(splitter.push(b"\n").unwrap().is_empty());
    assert_eq!(splitter.push(b"\n").unwrap(), [b"\n\n".to_vec()]);
}

#[test]
fn s8_1_lowering_the_cap_checks_a_pending_cr_boundary_before_emitting() {
    let mut splitter = Splitter::new();
    assert!(splitter.push(b"data: value\r\r").unwrap().is_empty());
    splitter = splitter.with_max_event_bytes(3);
    assert_eq!(
        splitter.push(b"x"),
        Err(ProviderError::EventTooLarge { limit: 3 })
    );
    assert!(splitter.is_empty());
}
