//! At most 8 live sessions, no queue, and a closed session's place kept
//! until its passes end (S-23.7, S-23.1's 429).

use super::MAX_SESSIONS;
use super::Registry;
use std::time::Duration;
use tokio::task::JoinHandle;
#[test]
fn s23_7_eight_sessions_are_admitted_and_a_ninth_is_refused() {
    assert_eq!(MAX_SESSIONS, 8);
    let registry = Registry::default();
    let places = (0..MAX_SESSIONS)
        .map(|_| registry.register().expect("a place is free"))
        .collect::<Vec<_>>();
    assert_eq!(registry.active(), MAX_SESSIONS);
    assert!(registry.register().is_none(), "there is no queue");
    drop(places);
    assert_eq!(registry.active(), 0);
}

#[test]
fn s23_7_a_place_frees_as_soon_as_a_session_closes() {
    let registry = Registry::default();
    let mut places = (0..MAX_SESSIONS)
        .map(|_| registry.register().expect("a place is free"))
        .collect::<Vec<_>>();
    drop(places.pop());
    let replacement = registry.register().expect("the freed place is reused");
    assert_eq!(registry.active(), MAX_SESSIONS);
    drop((replacement, places));
}

#[tokio::test]
async fn s23_7_a_closed_session_keeps_its_place_until_its_passes_end() {
    let registry = Registry::default();
    let mut places = (0..MAX_SESSIONS)
        .map(|_| registry.register().expect("a place is free"))
        .collect::<Vec<_>>();
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (started, running) = tokio::sync::oneshot::channel::<()>();
    // A blocking pass that has started cannot be cancelled, so it outlasts
    // the session (one not started yet would be).
    let pass = tokio::task::spawn_blocking(move || {
        started.send(()).ok();
        held.recv().ok()
    });
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("the pass starts in time")
        .expect("the pass starts");
    let mut closing = places.pop().expect("a session to close");
    closing.retire(vec![pass], Vec::<JoinHandle<Option<()>>>::new());
    drop(closing);
    assert!(registry.register().is_none(), "the pass keeps the place");

    release.send(()).expect("the pass waits");
    wait_for_count(&registry, MAX_SESSIONS - 1).await;
    assert!(registry.register().is_some());
    drop(places);
}

#[test]
fn s23_7_runtime_shutdown_releases_a_disconnected_sessions_place() {
    let registry = Registry::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    {
        let _entered = runtime.enter();
        let mut session = registry.register().unwrap();
        let pass = tokio::spawn(std::future::pending::<()>());
        session.retire(vec![pass], Vec::<JoinHandle<()>>::new());
        drop(session);
        assert_eq!(registry.active(), 1);
    }
    // Neither task has been polled: shutdown must drop the transferred
    // place even when the cleanup task never reaches its final statement.
    drop(runtime);
    assert_eq!(registry.active(), 0);
}

/// Signals when cleanup has consumed a completed pass's result, or when
/// cancellation has dropped a pending pass's future.
struct DropNotice(Option<tokio::sync::oneshot::Sender<()>>);

impl Drop for DropNotice {
    fn drop(&mut self) {
        if let Some(done) = self.0.take() {
            let _ = done.send(());
        }
    }
}

#[expect(
    clippy::expect_used,
    reason = "A missed test deadline must fail the calling regression."
)]
async fn wait_for_count(registry: &Registry, expected: usize) {
    tokio::time::timeout(Duration::from_secs(5), async {
        while registry.active() != expected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("cleanup reaches the expected session count");
}

/// Returns only after cleanup has consumed an interim panic and result,
/// and must wait for a final pass. Dropping the sender releases the blocking pass,
/// including when an assertion unwinds before the normal release.
#[expect(
    clippy::expect_used,
    reason = "Failed setup or ordering handshakes must fail the calling regression."
)]
#[expect(
    clippy::panic,
    reason = "A panicking interim pass verifies that cleanup still waits for final passes."
)]
async fn retire_with_running_final(registry: &Registry) -> std::sync::mpsc::Sender<()> {
    let (release, held) = std::sync::mpsc::channel::<()>();
    let (started, running) = tokio::sync::oneshot::channel();
    let final_pass = tokio::task::spawn_blocking(move || {
        let _ = started.send(());
        let _ = held.recv();
    });
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("the final pass starts in time")
        .expect("the final pass starts");

    let (consumed, observed) = tokio::sync::oneshot::channel();
    let interim = tokio::spawn(async move { DropNotice(Some(consumed)) });
    let panicked: JoinHandle<DropNotice> =
        tokio::spawn(async { panic!("intentional pass failure") });
    tokio::time::timeout(Duration::from_secs(5), async {
        while !interim.is_finished() || !panicked.is_finished() {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("the interim pass completes before retirement");
    let mut closing = registry.register().expect("a place is free");
    closing.retire(vec![panicked, interim], vec![final_pass]);
    drop(closing);
    tokio::time::timeout(Duration::from_secs(5), observed)
        .await
        .expect("cleanup consumes the interim result in time")
        .expect("cleanup consumes the interim result");
    release
}

#[tokio::test]
async fn s23_7_cleanup_keeps_its_place_after_interim_ends_until_final_ends() {
    let registry = Registry::default();
    let held: Vec<_> = (1..MAX_SESSIONS)
        .map(|_| registry.register().unwrap())
        .collect();
    let release = retire_with_running_final(&registry).await;
    assert_eq!(registry.active(), MAX_SESSIONS);
    assert!(
        registry.register().is_none(),
        "the final pass keeps the place"
    );
    drop(release);
    wait_for_count(&registry, MAX_SESSIONS - 1).await;
    let replacement = registry
        .register()
        .expect("the final pass released one place");
    assert!(
        registry.register().is_none(),
        "exactly one place was released"
    );
    drop((replacement, held));
    assert_eq!(registry.active(), 0);
}

#[test]
fn s23_7_runtime_shutdown_releases_cleanup_that_already_started_waiting() {
    let registry = Registry::default();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    let release = runtime.block_on(retire_with_running_final(&registry));
    assert_eq!(registry.active(), 1);
    // No further block_on: releasing the blocking pass lets runtime drop
    // finish, but the suspended cleanup future cannot run to completion.
    drop(release);
    drop(runtime);
    assert_eq!(registry.active(), 0);
}

#[expect(
    clippy::expect_used,
    reason = "A failed startup handshake must fail the calling regression."
)]
async fn pending_pass() -> (JoinHandle<()>, tokio::sync::oneshot::Receiver<()>) {
    let (dropped, observed) = tokio::sync::oneshot::channel();
    let (started, running) = tokio::sync::oneshot::channel();
    let pass = tokio::spawn(async move {
        let _notice = DropNotice(Some(dropped));
        let _ = started.send(());
        std::future::pending::<()>().await;
    });
    tokio::time::timeout(Duration::from_secs(5), running)
        .await
        .expect("the pending pass starts in time")
        .expect("the pending pass starts");
    (pass, observed)
}

#[tokio::test]
async fn s23_7_cleanup_cancels_both_pass_kinds() {
    let registry = Registry::default();
    let mut closing = registry.register().unwrap();
    let (interim, interim_dropped) = pending_pass().await;
    let (final_pass, final_dropped) = pending_pass().await;
    closing.retire(vec![interim], vec![final_pass]);
    drop(closing);
    for dropped in [interim_dropped, final_dropped] {
        tokio::time::timeout(Duration::from_secs(5), dropped)
            .await
            .expect("retirement cancels each pass kind in time")
            .expect("retirement drops each pending pass");
    }
    wait_for_count(&registry, 0).await;
    let places: Vec<_> = (0..MAX_SESSIONS)
        .map(|_| registry.register().expect("all places are reusable"))
        .collect();
    assert!(registry.register().is_none());
    drop(places);
    assert_eq!(registry.active(), 0);
}
