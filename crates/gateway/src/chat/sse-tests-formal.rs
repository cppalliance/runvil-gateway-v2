//! Exhaustive equivalence of the production delimiter and a suffix model.
//! This closes the reachable state graph, rather than sampling input words.

use std::collections::{BTreeSet, VecDeque};

use super::Delimiter;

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
            let expected = specification.ends_with(b"\n\n") || specification.ends_with(b"\r\n\r\n");
            assert_eq!(found, expected, "counterexample: {trace:?} then {byte}");
            if expected {
                specification.clear();
            } else {
                // Only the last three bytes can begin a future delimiter.
                let keep = specification.len().saturating_sub(3);
                specification.drain(..keep);
                for byte in &mut specification {
                    if !matches!(*byte, b'\r' | b'\n') {
                        *byte = 0;
                    }
                }
            }
            transitions += 1;
            let next = (actual, specification);
            if reached.insert(next.clone()) {
                let mut witness = trace.clone();
                witness.push(byte);
                pending.push_back((next, witness));
            }
        }
    }
    assert!(!reached.is_empty());
    assert_eq!(transitions, reached.len() * 256);
    println!(
        "verified {} reachable state pairs and {transitions} byte transitions",
        reached.len()
    );
}
