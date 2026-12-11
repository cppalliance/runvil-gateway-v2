use super::Next;
use super::Refusal;
use super::Rules;
use super::next;
use super::would_unload;
use crate::llama::models::Slot;
use crate::settings::CoResidency;
use std::time::Duration;
use std::time::Instant;
/// Slots named `names`, the first used longest ago; `busy` names are not
/// candidates.
fn slots(names: &[&str], busy: &[&str]) -> Vec<Slot> {
    let start = Instant::now();
    names
        .iter()
        .enumerate()
        .map(|(at, name)| Slot {
            name: (*name).to_owned(),
            candidate: !busy.contains(name),
            last_used: start + Duration::from_secs(at as u64),
        })
        .collect()
}

fn rules(limit: usize, co: CoResidency) -> Rules {
    Rules {
        limit,
        co,
        keep_loaded: false,
    }
}

fn unloaded(slots: Vec<Slot>, rules: &Rules) -> Vec<String> {
    would_unload(slots, rules).unwrap()
}

#[test]
fn s10_11_with_a_limit_of_one_the_least_recently_used_gives_way() {
    assert_eq!(
        unloaded(slots(&["a"], &[]), &rules(1, CoResidency::Off)),
        ["a"]
    );
    // `a` was used after `b`, so `b` gives way, not the first slot.
    let mut two = slots(&["a", "b"], &[]);
    two[0].last_used = two[1].last_used + Duration::from_secs(5);
    assert_eq!(unloaded(two, &rules(2, CoResidency::Off)), ["b"]);
}

#[test]
fn s10_11_a_limit_of_zero_is_no_limit_and_two_leaves_room_for_one_more() {
    let all = &["a", "b", "c"];
    assert!(unloaded(slots(all, &[]), &rules(0, CoResidency::Off)).is_empty());
    assert!(unloaded(slots(&["a"], &[]), &rules(2, CoResidency::Off)).is_empty());
    assert_eq!(
        unloaded(slots(&["a", "b"], &[]), &rules(2, CoResidency::Off)),
        ["a"]
    );
    // More loaded than the limit (a start-up profile): down to room for one.
    assert_eq!(
        unloaded(slots(all, &[]), &rules(2, CoResidency::Off)),
        ["a", "b"]
    );
}

#[test]
fn s10_7_s10_8_s10_11_a_busy_model_is_skipped_and_all_busy_refuses() {
    assert_eq!(
        unloaded(slots(&["a", "b"], &["a"]), &rules(2, CoResidency::Off)),
        ["b"]
    );
    let refused = would_unload(slots(&["a", "b"], &["a", "b"]), &rules(2, CoResidency::Off));
    assert_eq!(refused, Err(Refusal::Busy { limit: 2 }));
}

#[test]
fn s10_11_a_model_still_loading_or_downloading_cannot_give_way_so_the_load_is_refused() {
    // One idle model and one not ready: the limit of 1 cannot be met.
    let refused = would_unload(
        slots(&["idle", "loading"], &["loading"]),
        &rules(1, CoResidency::Off),
    );
    assert_eq!(refused, Err(Refusal::Busy { limit: 1 }));
}

#[test]
fn s10_12_fit_and_always_unload_every_candidate_unless_asked_to_keep() {
    for co in [CoResidency::Fit, CoResidency::Always] {
        let mut rules = rules(3, co);
        assert_eq!(
            unloaded(slots(&["a", "b", "c"], &["b"]), &rules),
            ["a", "c"],
            "{co:?}"
        );
        rules.keep_loaded = true;
        assert!(
            unloaded(slots(&["a", "b"], &[]), &rules).is_empty(),
            "{co:?}"
        );
    }
    // Off: keep_loaded changes nothing.
    assert!(unloaded(slots(&["a"], &[]), &rules(0, CoResidency::Off)).is_empty());
}

#[test]
fn s10_12_the_limit_still_applies_first_when_keeping() {
    let mut rules = rules(1, CoResidency::Always);
    rules.keep_loaded = true;
    assert_eq!(unloaded(slots(&["a"], &[]), &rules), ["a"]);
}

#[test]
fn s10_11_the_next_step_names_one_model_or_says_why_it_is_stuck() {
    let rules = rules(1, CoResidency::Off);
    assert_eq!(
        next(&slots(&["a", "b"], &[]), &rules),
        Next::Unload("a".to_owned())
    );
    assert_eq!(
        next(&slots(&["a", "b"], &["a", "b"]), &rules),
        Next::Stuck(Refusal::Busy { limit: 1 })
    );
    assert_eq!(next(&[], &rules), Next::Done);
}
