//! Counting the work in hand so a stop can wait for it (S-1.24, S-23.5).

use super::AdmissionGate;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::Duration;
#[test]
fn s23_5_admission_counts_sessions_and_passes_until_each_ends() {
    let gate = Arc::new(AdmissionGate::default());
    let request = gate.admit().unwrap();
    let job = request.own_job().unwrap();
    assert_eq!(gate.counts(), (1, 1));
    let copy = request.clone();
    drop(request);
    assert_eq!(gate.counts(), (1, 1), "a copy keeps the session counted");
    drop(copy);
    assert_eq!(gate.counts(), (0, 1), "a pass outlives its session");
    drop(job);
    assert_eq!(gate.counts(), (0, 0));
}

#[test]
fn s1_24_a_stop_cancels_the_epoch_and_admits_nothing_more() {
    let gate = Arc::new(AdmissionGate::default());
    let request = gate.admit().unwrap();
    let epoch = request.epoch().clone();
    let flag = epoch.cancellation_flag();
    assert!(!flag.load(Ordering::Acquire));

    gate.shutdown();

    assert!(epoch.is_cancelled());
    assert!(
        flag.load(Ordering::Acquire),
        "a flag taken before reads true"
    );
    assert!(gate.admit().is_none(), "no new session");
    assert!(request.own_job().is_none(), "no new pass");
    drop(request);
    gate.wait_until_idle();
}

#[test]
fn s1_24_a_stop_waits_until_the_last_pass_has_ended() {
    let gate = Arc::new(AdmissionGate::default());
    let request = gate.admit().unwrap();
    let job = request.own_job().unwrap();
    drop(request);
    gate.shutdown();
    let (done_tx, done) = mpsc::channel();
    let waiter = Arc::clone(&gate);
    let thread = std::thread::spawn(move || {
        waiter.wait_until_idle();
        done_tx.send(()).unwrap();
    });
    assert!(
        done.recv_timeout(Duration::from_millis(100)).is_err(),
        "the running pass holds the stop"
    );
    drop(job);
    done.recv_timeout(Duration::from_secs(10)).unwrap();
    thread.join().unwrap();
}

#[tokio::test]
async fn s1_24_a_session_waiting_on_its_epoch_hears_the_stop() {
    let gate = Arc::new(AdmissionGate::default());
    let request = gate.admit().unwrap();
    let epoch = request.epoch().clone();
    let waiting = tokio::spawn(async move { epoch.cancelled().await });
    tokio::task::yield_now().await;
    gate.shutdown();
    tokio::time::timeout(Duration::from_secs(10), waiting)
        .await
        .unwrap()
        .unwrap();
    request.epoch().cancelled().await;
}
