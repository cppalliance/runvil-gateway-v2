//! At most 8 live sessions, no queue, and a closed session's place kept
//! until its passes end (S-23.7, S-23.1's 429).

use std::time::Duration;

use tokio::task::JoinHandle;

use super::{MAX_SESSIONS, Registry};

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
    running.await.expect("the pass starts");
    let mut closing = places.pop().expect("a session to close");
    closing.retire(vec![pass], Vec::<JoinHandle<Option<()>>>::new());
    drop(closing);
    assert!(registry.register().is_none(), "the pass keeps the place");

    release.send(()).expect("the pass waits");
    tokio::time::timeout(Duration::from_secs(5), async {
        while registry.active() == MAX_SESSIONS {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("the place frees once the pass ends");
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
