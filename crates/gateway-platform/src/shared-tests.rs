use super::Outcome;
use super::Shared;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
#[tokio::test]
async fn s9_17_work_that_ends_in_time_gives_its_answer() {
    let shared: Shared<u8, u32> = Shared::new();
    let outcome = shared.run(1, Duration::from_secs(5), || 7).await;
    assert_eq!(outcome, Outcome::Done(7));
}

#[tokio::test]
async fn s9_17_slow_work_is_waited_for_only_so_long_and_never_started_twice() {
    let shared: Arc<Shared<u8, u32>> = Arc::new(Shared::new());
    let started = Arc::new(AtomicUsize::new(0));
    let (release, held) = std::sync::mpsc::channel::<()>();
    let held = Arc::new(std::sync::Mutex::new(held));
    let work = |started: Arc<AtomicUsize>,
                held: Arc<std::sync::Mutex<std::sync::mpsc::Receiver<()>>>| {
        move || {
            started.fetch_add(1, Ordering::SeqCst);
            let _ = held.lock().unwrap().recv();
            5
        }
    };
    let begun = Instant::now();
    let first = shared
        .run(
            1,
            Duration::from_millis(100),
            work(Arc::clone(&started), Arc::clone(&held)),
        )
        .await;
    assert_eq!(first, Outcome::TimedOut);
    assert!(begun.elapsed() < Duration::from_secs(5));
    let second = shared
        .run(
            1,
            Duration::from_millis(100),
            work(Arc::clone(&started), Arc::clone(&held)),
        )
        .await;
    assert_eq!(second, Outcome::TimedOut);
    while started.load(Ordering::SeqCst) == 0 && begun.elapsed() < Duration::from_secs(5) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(
        started.load(Ordering::SeqCst),
        1,
        "one read in flight per key"
    );
    // One for the read in flight, one for a new read if it ended first.
    release.send(()).unwrap();
    release.send(()).unwrap();
    let third = shared
        .run(
            1,
            Duration::from_secs(5),
            work(Arc::clone(&started), Arc::clone(&held)),
        )
        .await;
    assert!(matches!(third, Outcome::Done(5)), "{third:?}");
}

#[tokio::test]
async fn s9_17_work_that_panics_is_a_failure_not_an_answer() {
    let shared: Shared<u8, u32> = Shared::new();
    let outcome = shared
        .run(1, Duration::from_secs(5), || panic!("broken disk"))
        .await;
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    let again = shared.run(1, Duration::from_secs(5), || 3).await;
    assert_eq!(again, Outcome::Done(3), "the key is free again");
}
