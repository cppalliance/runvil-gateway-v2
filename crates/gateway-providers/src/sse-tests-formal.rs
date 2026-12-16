//! Exhaustive equivalence of the incremental delimiter and a token scanner.

use std::collections::{BTreeSet, VecDeque};

use super::{Boundary, Delimiter, property_tests::reference};

#[test]
fn s8_1_formal_delimiter_equivalence_closes_every_reachable_transition() {
    let initial = (Delimiter::default(), Vec::<u8>::new());
    let mut reached = BTreeSet::from([initial.clone()]);
    let mut pending = VecDeque::from([(initial, Vec::<u8>::new())]);
    let mut transitions = 0;
    while let Some(((implementation, suffix), trace)) = pending.pop_front() {
        for byte in u8::MIN..=u8::MAX {
            let mut actual = implementation;
            let found = actual.push(byte);
            let mut specification = suffix.clone();
            specification.push(byte);
            let (events, mut tail) = reference(&specification);
            let expected = if events.is_empty() {
                Boundary::None
            } else if tail.is_empty() {
                Boundary::After
            } else {
                assert_eq!(
                    tail,
                    [byte],
                    "boundary must precede only the lookahead byte"
                );
                Boundary::Before
            };
            assert_eq!(found, expected, "counterexample: {trace:?} then {byte}");
            // No pending delimiter is longer than CRLF + CR. Retaining one
            // preceding byte also preserves the scanner's token alignment.
            let keep = tail.len().saturating_sub(4);
            tail.drain(..keep);
            for byte in &mut tail {
                if !matches!(*byte, b'\r' | b'\n') {
                    *byte = 0;
                }
            }
            transitions += 1;
            let next = (actual, tail);
            if reached.insert(next.clone()) {
                let mut witness = trace.clone();
                witness.push(byte);
                pending.push_back((next, witness));
            }
        }
    }
    assert_eq!(transitions, reached.len() * 256);
    println!(
        "verified {} reachable state pairs and {transitions} byte transitions",
        reached.len()
    );
}
