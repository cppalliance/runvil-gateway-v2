//! Generated fault sequences exercise real blocking workers and export ownership.

use super::{Logs, Status, TOO_LONG};
use crate::{PlatformError, Secrets, scratch::Scratch};
use proptest::prelude::*;
use proptest::test_runner::{Config, RngSeed, TestRunner};
use std::sync::{Arc, Mutex, atomic::Ordering, mpsc};
use std::time::Duration;
use tokio::sync::oneshot;

const SEED: u64 = 0x5eed_2026_1216;
const WATCHDOG: Duration = Duration::from_secs(10);

#[derive(Clone, Copy, Debug)]
enum Method {
    List,
    Read,
    Export,
}

#[derive(Clone, Copy, Debug)]
enum Caller {
    Wait,
    Deadline,
    Cancel,
}

#[derive(Clone, Copy, Debug)]
struct Round {
    method: Method,
    caller: Caller,
    panic: bool,
    contenders: u8,
}

#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Completed,
    ListTimedOut,
    ReadTimedOut,
    ExportTimedOut,
    Panicked,
    Busy,
}

async fn call(logs: &Arc<Logs>, method: Method) -> Reply {
    let result = match method {
        Method::List => logs.list_within().await.map(|_| Reply::Completed),
        Method::Read => logs
            .read_within(Some("requested-source".to_owned()), None, 10)
            .await
            .map(|read| {
                if let Some(read) = read {
                    assert_eq!(read.status, Status::Unreadable);
                    assert_eq!(read.reason.as_deref(), Some(TOO_LONG));
                    assert_eq!(read.source_id.as_deref(), Some("requested-source"));
                    Reply::ReadTimedOut
                } else {
                    Reply::Completed
                }
            }),
        Method::Export => logs.export_within().await.map(|_| Reply::Completed),
    };
    match result {
        Ok(reply) => reply,
        Err(PlatformError::LogTaskTimedOut) => Reply::ListTimedOut,
        Err(PlatformError::LogExportTimedOut) => Reply::ExportTimedOut,
        Err(PlatformError::LogTaskPanicked) => Reply::Panicked,
        Err(PlatformError::LogExportBusy) => Reply::Busy,
        Err(other) => panic!("unexpected worker result: {other:?}"),
    }
}

struct Work {
    entered: oneshot::Sender<()>,
    release: mpsc::Receiver<bool>,
}

async fn quiescent(logs: &Arc<Logs>) {
    tokio::time::timeout(WATCHDOG, async {
        // The worker owns one Arc until its closure and export guard have
        // both dropped. Observe completion before changing the next deadline.
        while Arc::strong_count(logs) != 1 {
            tokio::task::yield_now().await;
        }
    })
    .await
    .expect("blocking worker did not finish after release");
}

fn worker(pending: Arc<Mutex<Option<Work>>>) -> super::Writing {
    Arc::new(move || {
        let job = pending.lock().unwrap().take();
        if let Some(job) = job {
            let _ = job.entered.send(());
            // Dropping the sender also releases the worker when a property
            // assertion unwinds; runtime teardown never waits on a test gate.
            let panic = job.release.recv().unwrap_or(false);
            assert!(!panic, "injected log worker panic");
        }
        Vec::new()
    })
}

fn check_sequence(rounds: &[Round]) {
    let scratch = Scratch::new("log_worker_property_sequence");
    let work: Arc<Mutex<Option<Work>>> = Arc::new(Mutex::new(None));
    let pending = Arc::clone(&work);
    let mut logs = Arc::new(Logs::new(
        scratch.path().to_path_buf(),
        Secrets::default(),
        worker(pending),
    ));
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_time()
        .build()
        .unwrap();
    runtime.block_on(async {
        for (index, round) in rounds.iter().enumerate() {
            let limits = &mut Arc::get_mut(&mut logs).unwrap().limits;
            let limit = if matches!(round.caller, Caller::Deadline) {
                Duration::ZERO
            } else {
                WATCHDOG
            };
            limits.read = limit;
            limits.export = limit;
            let (entered, started) = oneshot::channel();
            let (release, proceed) = mpsc::channel();
            *work.lock().unwrap() = Some(Work {
                entered,
                release: proceed,
            });
            let request_logs = Arc::clone(&logs);
            let method = round.method;
            let request = tokio::spawn(async move { call(&request_logs, method).await });
            tokio::time::timeout(WATCHDOG, started)
                .await
                .expect("worker did not start")
                .unwrap();
            // A zero deadline cannot win because a slow machine delayed the
            // worker: the callback is held until after the timeout is observed.
            let request = match round.caller {
                Caller::Wait => Some(request),
                Caller::Deadline => {
                    let expected = match round.method {
                        Method::List => Reply::ListTimedOut,
                        Method::Read => Reply::ReadTimedOut,
                        Method::Export => Reply::ExportTimedOut,
                    };
                    assert_eq!(
                        tokio::time::timeout(WATCHDOG, request)
                            .await
                            .expect("caller deadline did not finish")
                            .unwrap(),
                        expected,
                        "round {index}: {round:?}"
                    );
                    None
                }
                Caller::Cancel => {
                    request.abort();
                    assert!(request.await.unwrap_err().is_cancelled());
                    None
                }
            };
            let owns_export = matches!(round.method, Method::Export);
            assert_eq!(logs.exporting.load(Ordering::Acquire), owns_export);
            if owns_export {
                for _ in 0..round.contenders {
                    assert_eq!(
                        tokio::time::timeout(WATCHDOG, call(&logs, Method::Export))
                            .await
                            .expect("competing export did not finish"),
                        Reply::Busy
                    );
                }
            }
            release.send(round.panic).unwrap();
            if let Some(request) = request {
                assert_eq!(
                    tokio::time::timeout(WATCHDOG, request)
                        .await
                        .expect("released worker did not answer")
                        .unwrap(),
                    if round.panic {
                        Reply::Panicked
                    } else {
                        Reply::Completed
                    },
                    "round {index}: {round:?}"
                );
            }
            quiescent(&logs).await;
            assert!(!logs.exporting.load(Ordering::Acquire));
            let limits = &mut Arc::get_mut(&mut logs).unwrap().limits;
            limits.read = WATCHDOG;
            limits.export = WATCHDOG;
            // Every round must leave the same service usable, including a
            // worker that panicked after its caller timed out or disconnected.
            assert_eq!(
                tokio::time::timeout(WATCHDOG, call(&logs, Method::Export))
                    .await
                    .expect("recovery export did not finish"),
                Reply::Completed
            );
            quiescent(&logs).await;
        }
    });
}

fn round() -> impl Strategy<Value = Round> {
    (
        prop_oneof![Just(Method::List), Just(Method::Read), Just(Method::Export)],
        prop_oneof![
            Just(Caller::Wait),
            Just(Caller::Deadline),
            Just(Caller::Cancel)
        ],
        any::<bool>(),
        1u8..=3,
    )
        .prop_map(|(method, caller, panic, contenders)| Round {
            method,
            caller,
            panic,
            contenders,
        })
}

#[test]
fn s21_9_s21_10_property_worker_fault_sequences_preserve_results_and_export_ownership() {
    let mut runner = TestRunner::new(Config {
        cases: 64,
        rng_seed: RngSeed::Fixed(SEED),
        failure_persistence: None,
        ..Config::default()
    });
    let result = runner.run(&proptest::collection::vec(round(), 1..=8), |rounds| {
        check_sequence(&rounds);
        Ok(())
    });
    assert!(result.is_ok(), "seed {SEED:#x}: {result:?}");
}

#[cfg(fuzzing)]
#[test]
fn s21_9_s21_10_fuzz_worker_fault_sequences() {
    bolero::check!().with_max_len(8).for_each(|bytes: &[u8]| {
        let rounds: Vec<_> = bytes
            .iter()
            .take(8)
            .map(|byte| Round {
                method: match byte % 3 {
                    0 => Method::List,
                    1 => Method::Read,
                    _ => Method::Export,
                },
                caller: match (byte / 3) % 3 {
                    0 => Caller::Wait,
                    1 => Caller::Deadline,
                    _ => Caller::Cancel,
                },
                panic: byte & 32 != 0,
                contenders: 1 + (byte / 64),
            })
            .collect();
        check_sequence(&rounds);
    });
}
