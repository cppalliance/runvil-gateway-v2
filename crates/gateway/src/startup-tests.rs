//! The end of a run: every wait of the stop has a time limit (S-1.20,
//! S-1.24, S-1.25, C-3.7), so the process exits even when something it
//! waits for never ends.

use super::STOP_GRACE;
use super::run_then_end;
use super::stop::stop_work;
use crate::downloads::Downloads;
use crate::library::Library;
use crate::llama::models::Models;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
use tokio::sync::oneshot;
use tokio::sync::watch;
#[test]
fn s1_24_c3_7_the_run_ends_within_its_limit_when_a_blocking_task_never_ends() {
    let (release, held) = mpsc::channel::<()>();
    let (done, ended) = mpsc::channel();
    // The run is on a thread of its own, so a run that never ends fails
    // the test instead of holding it.
    let run = std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let work = async move {
            // Stands in for work off the runtime's thread that never ends
            // (a cache being cleared, say): it runs until released.
            let (started, running) = oneshot::channel();
            drop(tokio::task::spawn_blocking(move || {
                let _ = started.send(());
                let _ = held.recv();
            }));
            running.await.unwrap();
            7
        };
        let answer = run_then_end(runtime, work, Duration::from_millis(200));
        let _ = done.send(answer);
    });
    let began = Instant::now();
    let answer = ended.recv_timeout(Duration::from_secs(10));
    // Lets the stand-in end either way, so nothing is left running.
    drop(release);
    assert_eq!(
        answer,
        Ok(7),
        "the run did not end while a blocking task ran on"
    );
    assert!(began.elapsed() < Duration::from_secs(5));
    run.join().unwrap();
}

#[test]
fn s1_24_the_grace_for_open_connections_is_10_seconds() {
    assert_eq!(STOP_GRACE, Duration::from_secs(10));
}

#[test]
fn s1_24_c3_7_work_still_on_the_runtime_when_serving_returns_is_stopped() {
    let (kept, gone) = mpsc::channel::<()>();
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let work = async move {
        // Stands in for a task still running when serving returns (an
        // open stream, say): it never ends by itself.
        drop(tokio::spawn(async move {
            let _kept = kept;
            std::future::pending::<()>().await;
        }));
        tokio::task::yield_now().await;
        7
    };
    assert_eq!(run_then_end(runtime, work, Duration::from_millis(200)), 7);
    // The runtime's end stopped it, letting go of what it held.
    assert_eq!(
        gone.recv_timeout(Duration::from_secs(5)),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

#[tokio::test]
async fn s1_24_c3_7_a_drain_that_never_ends_is_cut_off_after_the_grace() {
    let models = Models::new([], 0);
    let library = Arc::new(Library::new(PathBuf::new(), Vec::new(), models.clone()).unwrap());
    let downloads = Downloads::for_tests(models.clone(), library, PathBuf::new());
    let gate = crate::http::AppState {
        downloads: Arc::new(downloads),
        models: models.clone(),
        ..crate::http::tests::gate(true)
    };
    let (close, closed) = watch::channel(false);
    // Stands in for the server with a connection that never finishes.
    let mut server = tokio::spawn(std::future::pending::<()>());
    let grace = Duration::from_millis(200);
    let began = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(10),
        stop_work(&gate, close, Some(&mut server), grace),
    )
    .await
    .expect("the stop's work waited past its limit");
    assert!(began.elapsed() >= grace);
    assert!(*closed.borrow(), "the server was not told to close");
    assert!(server.await.unwrap_err().is_cancelled());
    assert!(models.is_stopping());
}
