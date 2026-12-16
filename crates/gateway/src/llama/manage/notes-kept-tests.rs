use super::*;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
fn listing(total: usize) -> Listing {
    Listing {
        changes: Vec::new(),
        total_changes: total,
        truncated: false,
        complete: true,
    }
}

/// What a read that did not reach the installed release gives.
fn partial(total: usize) -> Listing {
    Listing {
        complete: false,
        ..listing(total)
    }
}

/// A deadline far off.
fn far() -> tokio::time::Instant {
    tokio::time::Instant::now() + Duration::from_secs(60)
}

/// The ages, each in seconds.
fn ages(success: Option<u64>, failure: Option<u64>, asked: Option<u64>) -> Ages {
    Ages {
        success: success.map(Duration::from_secs),
        failure: failure.map(Duration::from_secs),
        asked: asked.map(Duration::from_secs),
    }
}

#[test]
fn s13_28_each_read_is_kept_a_day_and_not_asked_for_a_minute_after_a_failure() {
    // Nothing kept: asked.
    assert_eq!(step(Ages::default(), false, false), Step::Ask);
    // A success is used for 24 hours.
    let day = 24 * 3600;
    let kept = ages(Some(day - 1), None, Some(day - 1));
    assert_eq!(step(kept, false, false), Step::Kept);
    let old = ages(Some(day), None, Some(day));
    assert_eq!(step(old, false, false), Step::Ask);
    // After a failure, not asked again for 60 s, even when forced; the
    // copy under 24 hours old is used meanwhile.
    assert_eq!(
        step(ages(None, Some(59), Some(59)), false, false),
        Step::Kept
    );
    assert_eq!(
        step(ages(Some(3600), Some(59), Some(59)), true, false),
        Step::Kept
    );
    assert_eq!(
        step(ages(None, Some(60), Some(60)), false, false),
        Step::Ask
    );
    // The store: a failure answers with the success kept under 24 hours.
    let reads = Kept::default();
    assert_eq!(reads.store("b1", "b4", Ok(listing(3))), Some(listing(3)));
    assert_eq!(
        reads.store("b1", "b4", Err("down".to_owned())),
        Some(listing(3))
    );
    assert_eq!(reads.store("b1", "b5", Err("down".to_owned())), None);
}

#[tokio::test]
async fn s13_28_force_refresh_at_most_every_30_s() {
    let success = |age| ages(Some(age), None, Some(age));
    assert_eq!(step(success(29), true, false), Step::Kept);
    assert_eq!(step(success(30), true, false), Step::Ask);
    // Not forced, a success under a day old is used whatever its age.
    assert_eq!(step(success(30), false, false), Step::Kept);
    // A read, then a forced read straight after: GitHub is asked once.
    let reads = Kept::default();
    let hold = Hold::default();
    let asked = AtomicUsize::new(0);
    let read = || async {
        asked.fetch_add(1, Ordering::SeqCst);
        Ok(listing(3))
    };
    assert_eq!(
        reads.get("b1", "b4", false, &hold, far(), read).await,
        Some(listing(3))
    );
    assert_eq!(
        reads.get("b1", "b4", true, &hold, far(), read).await,
        Some(listing(3))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    // Per release: another newest release is read on its own.
    assert_eq!(
        reads.get("b1", "b5", true, &hold, far(), read).await,
        Some(listing(3))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn s13_28_s13_9_never_asked_during_a_hold() {
    let kept_for = |age| ages(Some(age), None, Some(age));
    assert_eq!(step(Ages::default(), true, true), Step::Kept);
    assert_eq!(step(kept_for(day()), false, true), Step::Kept);
    let reads = Kept::default();
    let hold = Hold::default();
    let asked = AtomicUsize::new(0);
    let read = || async {
        asked.fetch_add(1, Ordering::SeqCst);
        Ok(listing(1))
    };
    hold.start(Duration::from_secs(60));
    assert_eq!(reads.get("b1", "b2", true, &hold, far(), read).await, None);
    assert_eq!(reads.get("b1", "b2", false, &hold, far(), read).await, None);
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    // A copy kept under a day is still used during a hold.
    reads.store("b1", "b3", Ok(listing(2)));
    assert_eq!(
        reads.get("b1", "b3", true, &hold, far(), read).await,
        Some(listing(2))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 0);
}

fn day() -> u64 {
    24 * 3600
}

#[tokio::test]
async fn s13_28_reads_arriving_together_share_one_request() {
    let reads = Kept::default();
    let hold = Hold::default();
    let asked = AtomicUsize::new(0);
    let read = || async {
        asked.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(200)).await;
        Ok(listing(4))
    };
    let (first, second, third) = tokio::join!(
        reads.get("b1", "b4", false, &hold, far(), read),
        reads.get("b1", "b4", true, &hold, far(), read),
        reads.get("b1", "b4", false, &hold, far(), read),
    );
    assert_eq!(
        (first, second, third),
        (Some(listing(4)), Some(listing(4)), Some(listing(4)))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn s13_28_waiting_for_another_read_stops_at_the_overall_limit() {
    let reads = Kept::default();
    let hold = Hold::default();
    let slow = || async {
        tokio::time::sleep(Duration::from_secs(2)).await;
        Ok(listing(1))
    };
    let waiting = async {
        tokio::time::sleep(Duration::from_millis(50)).await;
        let started = std::time::Instant::now();
        let deadline = tokio::time::Instant::now() + Duration::from_millis(200);
        let got = reads.get("b1", "b4", true, &hold, deadline, slow).await;
        (got, started.elapsed())
    };
    let (first, (second, waited)) =
        tokio::join!(reads.get("b1", "b4", false, &hold, far(), slow), waiting);
    assert_eq!(first, Some(listing(1)));
    // Answered as when GitHub cannot be reached, at the limit.
    assert_eq!(second, None);
    assert!(waited < Duration::from_secs(1), "{waited:?}");
}

#[tokio::test]
async fn s13_28_s13_29_a_partial_read_is_kept_as_a_failure_with_what_was_read() {
    let reads = Kept::default();
    let hold = Hold::default();
    let asked = AtomicUsize::new(0);
    let read = || async {
        asked.fetch_add(1, Ordering::SeqCst);
        Ok(listing(9))
    };
    // A read that did not reach the installed release is answered, and
    // GitHub is not asked again for 60 s, forced or not.
    assert_eq!(
        reads.store("b1", "b4", Ok(partial(250))),
        Some(partial(250))
    );
    assert_eq!(
        reads.get("b1", "b4", false, &hold, far(), read).await,
        Some(partial(250))
    );
    assert_eq!(
        reads.get("b1", "b4", true, &hold, far(), read).await,
        Some(partial(250))
    );
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    // A whole read kept under a day comes first.
    assert_eq!(reads.store("b1", "b5", Ok(listing(3))), Some(listing(3)));
    assert_eq!(reads.store("b1", "b5", Ok(partial(250))), Some(listing(3)));
}
