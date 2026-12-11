use super::Kind;
use super::Place;
use super::Queue;
fn names(listed: &super::Listing) -> Vec<&str> {
    listed
        .pending
        .iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

#[test]
fn s18_36_the_last_started_running_command_is_active_and_the_rest_pending_oldest_first() {
    let queue = Queue::default();
    assert_eq!(queue.listing(), super::Listing::default());
    let _first = queue.add("a/one:Q4", Kind::Download(1), true);
    let _second = queue.add("a/two:Q4", Kind::Download(2), true);
    let _third = queue.add("applying settings", Kind::Apply, true);
    let listed = queue.listing();
    let (name, started_at) = listed.active.clone().unwrap();
    assert_eq!(name, "applying settings");
    assert!(started_at > 1_700_000_000);
    assert_eq!(names(&listed), ["a/one:Q4", "a/two:Q4"]);
    assert!(listed.pending.iter().all(|(_, at)| *at > 1_700_000_000));
}

#[test]
fn s18_36_a_waiting_apply_is_pending_never_active_and_moves_to_the_end_when_it_starts() {
    let queue = Queue::default();
    let waiting = queue.add("applying settings", Kind::Apply, false);
    let _job = queue.add("a/one:Q4", Kind::Download(1), true);
    let listed = queue.listing();
    assert_eq!(listed.active.unwrap().0, "a/one:Q4");
    assert_eq!(names(&queue.listing()), ["applying settings"]);
    waiting.start();
    let listed = queue.listing();
    assert_eq!(listed.active.unwrap().0, "applying settings");
    assert_eq!(names(&queue.listing()), ["a/one:Q4"]);
    // Only a waiting apply: nothing is active.
    let alone = Queue::default();
    let _apply = alone.add("applying settings", Kind::Apply, false);
    assert_eq!(alone.listing().active, None);
    assert_eq!(names(&alone.listing()), ["applying settings"]);
}

#[test]
fn s18_36_a_dropped_slot_leaves_the_queue() {
    let queue = Queue::default();
    let first = queue.add("a/one:Q4", Kind::Download(1), true);
    let _second = queue.add("a/two:Q4", Kind::Download(2), true);
    drop(first);
    let listed = queue.listing();
    assert_eq!(listed.active.unwrap().0, "a/two:Q4");
    assert!(listed.pending.is_empty());
}

#[test]
fn s18_36_a_place_names_the_active_command_or_the_nth_pending_one() {
    let queue = Queue::default();
    assert!(queue.at(Place::Active).is_none());
    assert!(queue.at(Place::Pending(0)).is_none());
    let _first = queue.add("a/one:Q4", Kind::Download(7), true);
    let _speech = queue.add("Getting the speech runtime", Kind::SpeechLoad, true);
    let _last = queue.add("a/two:Q4", Kind::Download(9), true);
    assert_eq!(queue.at(Place::Active).unwrap().kind, Kind::Download(9));
    assert_eq!(queue.at(Place::Pending(0)).unwrap().kind, Kind::Download(7));
    assert_eq!(queue.at(Place::Pending(1)).unwrap().kind, Kind::SpeechLoad);
    assert!(queue.at(Place::Pending(2)).is_none());
}

#[test]
fn s18_36_a_cancel_and_the_point_of_no_return_are_decided_once_by_whichever_comes_first() {
    let queue = Queue::default();
    let first = queue.add("applying settings", Kind::Apply, true);
    let found = queue.at(Place::Active).unwrap();
    assert!(first.commit());
    assert!(first.commit(), "committing again changes nothing");
    assert!(!found.flag.cancel(), "too late: the command goes on");
    let second = queue.add("applying settings", Kind::Apply, true);
    let found = queue.at(Place::Active).unwrap();
    assert!(found.flag.cancel());
    assert!(!found.flag.cancel(), "a second cancel stops nothing");
    assert!(!second.commit(), "the cancel came first: it may not go on");
}
