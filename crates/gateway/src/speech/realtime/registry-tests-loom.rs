//! Disconnects are modeled as drops; Loom explores the actual registry's
//! locks and ownership transfer. Tokio cancellation is tested separately.

use loom::thread;

use super::{MAX_SESSIONS, Registry};

#[test]
fn s23_7_loom_disconnect_without_passes_keeps_one_owner_until_drop() {
    loom::model(|| {
        let registry = Registry::default();
        let mut disconnected = registry.register().unwrap();
        disconnected.retire(
            Vec::<tokio::task::JoinHandle<()>>::new(),
            Vec::<tokio::task::JoinHandle<()>>::new(),
        );
        assert_eq!(registry.active(), 1);
        drop(disconnected);
        assert_eq!(registry.active(), 0);
    });
}

#[test]
fn s23_7_loom_two_connections_cannot_take_the_last_place() {
    loom::model(|| {
        let registry = Registry::default();
        let held: Vec<_> = (1..MAX_SESSIONS)
            .map(|_| registry.register().unwrap())
            .collect();
        let first = registry.clone();
        let second = registry.clone();
        let one = thread::spawn(move || first.register());
        let two = thread::spawn(move || second.register());
        let admitted = [one.join().unwrap(), two.join().unwrap()];
        assert_eq!(admitted.iter().filter(|place| place.is_some()).count(), 1);
        assert_eq!(registry.active(), MAX_SESSIONS);
        drop((admitted, held));
        assert_eq!(registry.active(), 0);
    });
}

#[test]
fn s23_7_loom_disconnect_and_reconnect_preserve_the_count() {
    loom::model(|| {
        let registry = Registry::default();
        let mut held: Vec<_> = (0..MAX_SESSIONS)
            .map(|_| registry.register().unwrap())
            .collect();
        let disconnected = held.pop().unwrap();
        let reconnect = registry.clone();
        let close = thread::spawn(move || drop(disconnected));
        let open = thread::spawn(move || reconnect.register());
        close.join().unwrap();
        let replacement = open.join().unwrap();
        assert_eq!(
            registry.active(),
            MAX_SESSIONS - 1 + usize::from(replacement.is_some())
        );
        drop((replacement, held));
        assert_eq!(registry.active(), 0);
    });
}

#[test]
fn s23_7_loom_cancelled_cleanup_returns_its_place_exactly_once() {
    loom::model(|| {
        let registry = Registry::default();
        let mut held: Vec<_> = (0..MAX_SESSIONS)
            .map(|_| registry.register().unwrap())
            .collect();
        let mut disconnected = held.pop().unwrap();
        let cleanup = disconnected.take().unwrap();
        assert!(disconnected.take().is_none());
        let reconnect = registry.clone();
        let cancelled = thread::spawn(move || drop(cleanup));
        let close = thread::spawn(move || {
            drop(disconnected);
            reconnect.register()
        });
        cancelled.join().unwrap();
        let replacement = close.join().unwrap();
        assert_eq!(
            registry.active(),
            MAX_SESSIONS - 1 + usize::from(replacement.is_some())
        );
        drop((replacement, held));
        assert_eq!(registry.active(), 0);
    });
}
