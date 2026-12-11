//! A worker's bounded queue, a cancelled job, dropping and shutting down
//! (S-23.5, S-23.7).

use super::*;
use std::sync::Arc;
use std::sync::Condvar;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::time::Duration;
#[derive(Debug, Default, Eq, PartialEq)]
enum Phase {
    #[default]
    Ready,
    Entered,
    Released,
    Finished,
}

#[derive(Debug, Default)]
struct HoldState {
    calls: usize,
    phase: Phase,
    dropped: bool,
}

/// Holds the first decode inside the decoder until released.
#[derive(Debug, Clone, Default)]
struct Hold {
    state: Arc<(Mutex<HoldState>, Condvar)>,
}

impl Hold {
    fn wait_for(&self, predicate: impl Fn(&HoldState) -> bool, message: &str) {
        let (state, changed) = &*self.state;
        let guard = state.lock().unwrap_or_else(PoisonError::into_inner);
        let (guard, timeout) = changed
            .wait_timeout_while(guard, Duration::from_secs(5), |state| !predicate(state))
            .unwrap_or_else(PoisonError::into_inner);
        assert!(!timeout.timed_out() && predicate(&guard), "{message}");
    }

    fn release(&self) {
        let (state, changed) = &*self.state;
        state.lock().unwrap_or_else(PoisonError::into_inner).phase = Phase::Released;
        changed.notify_all();
    }

    fn calls(&self) -> usize {
        self.state
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .calls
    }
}

#[derive(Debug)]
struct HoldFactory(Hold);

impl ModelFactory for HoldFactory {
    fn create(&self, _mode: DecodeMode) -> Result<Box<dyn Decoder>, TranscribeError> {
        Ok(Box::new(HoldDecoder(self.0.clone())))
    }
}

struct HoldDecoder(Hold);

impl Decoder for HoldDecoder {
    fn decode(&mut self, _request: DecodeRequest) -> Result<DecodeOutput, TranscribeError> {
        let (state, changed) = &*self.0.state;
        let mut state = state.lock().unwrap_or_else(PoisonError::into_inner);
        state.calls += 1;
        if state.calls == 1 {
            state.phase = Phase::Entered;
            changed.notify_all();
            state = changed
                .wait_while(state, |state| state.phase != Phase::Released)
                .unwrap_or_else(PoisonError::into_inner);
        }
        state.phase = Phase::Finished;
        changed.notify_all();
        Ok(DecodeOutput::new("scripted"))
    }
}

impl Drop for HoldDecoder {
    fn drop(&mut self) {
        let (state, changed) = &*self.0.state;
        state.lock().unwrap_or_else(PoisonError::into_inner).dropped = true;
        changed.notify_all();
    }
}

fn request(mode: DecodeMode) -> DecodeRequest {
    DecodeRequest::new(mode, Vec::new(), Vec::new(), String::new())
}

fn held_worker(mode: DecodeMode) -> (Transcriber, Hold) {
    let hold = Hold::default();
    let factory: Arc<dyn ModelFactory> = Arc::new(HoldFactory(hold.clone()));
    let (worker, started) = Transcriber::spawn("speech-test", factory, mode).unwrap();
    started.recv().unwrap().unwrap();
    (worker, hold)
}

fn assert_queue_holds_eight(mode: DecodeMode) {
    let (worker, hold) = held_worker(mode);
    let running = worker.submit(request(mode)).unwrap();
    hold.wait_for(|state| state.phase == Phase::Entered, "the first job runs");

    let waiting = (0..8)
        .map(|_| worker.submit(request(mode)).unwrap())
        .collect::<Vec<_>>();
    let error = worker.submit(request(mode)).unwrap_err();
    assert!(matches!(error, TranscribeError::Overloaded), "{error:?}");
    assert_eq!(error.to_string(), "transcription worker queue is full");

    drop(waiting);
    hold.release();
    assert_eq!(
        running.blocking_recv().unwrap().unwrap(),
        DecodeOutput::new("scripted")
    );
    worker.shutdown().unwrap();
    assert_eq!(hold.calls(), 1, "cancelled waiting jobs never decode");
}

#[test]
fn s23_7_the_interim_worker_holds_8_waiting_jobs_and_refuses_the_next() {
    assert_eq!(JOB_CAPACITY, 8);
    assert_queue_holds_eight(DecodeMode::Interim);
}

#[test]
fn s23_7_the_final_worker_holds_8_waiting_jobs_and_refuses_the_next() {
    assert_queue_holds_eight(DecodeMode::Final);
}

#[test]
fn s23_7_a_cancelled_running_job_loses_only_its_own_answer() {
    let (worker, hold) = held_worker(DecodeMode::Interim);
    let cancelled = worker.submit(request(DecodeMode::Interim)).unwrap();
    hold.wait_for(|state| state.phase == Phase::Entered, "the job runs");
    drop(cancelled);
    hold.release();
    hold.wait_for(|state| state.phase == Phase::Finished, "the job ends");

    let next = worker.submit(request(DecodeMode::Interim)).unwrap();
    assert_eq!(
        next.blocking_recv().unwrap().unwrap(),
        DecodeOutput::new("scripted")
    );
    worker.shutdown().unwrap();
    assert_eq!(hold.calls(), 2);
}

#[test]
fn s23_5_dropping_a_worker_does_not_wait_for_a_running_decode() {
    let (worker, hold) = held_worker(DecodeMode::Interim);
    let reply = worker.submit(request(DecodeMode::Interim)).unwrap();
    hold.wait_for(|state| state.phase == Phase::Entered, "the job runs");
    // Released late, so a drop that waited fails the timing check instead
    // of hanging the test.
    let releaser = std::thread::spawn({
        let hold = hold.clone();
        move || {
            std::thread::sleep(Duration::from_millis(500));
            hold.release();
        }
    });

    let started = std::time::Instant::now();
    drop(worker);
    assert!(started.elapsed() < Duration::from_millis(250));

    releaser.join().unwrap();
    hold.wait_for(|state| state.dropped, "the worker ends on its own");
    assert!(
        reply.blocking_recv().is_err(),
        "a stopped worker answers nothing"
    );
}

#[test]
fn s23_5_shutdown_joins_the_worker_and_can_be_repeated() {
    let (worker, hold) = held_worker(DecodeMode::Interim);
    worker.shutdown().unwrap();
    worker.shutdown().unwrap();
    hold.wait_for(|state| state.dropped, "shutdown drops the decoder");
    let error = worker.submit(request(DecodeMode::Interim)).unwrap_err();
    assert!(matches!(error, TranscribeError::WorkerGone), "{error:?}");
}

#[test]
fn s23_5_shutdown_waits_for_a_running_decode() {
    let (worker, hold) = held_worker(DecodeMode::Interim);
    let reply = worker.submit(request(DecodeMode::Interim)).unwrap();
    hold.wait_for(|state| state.phase == Phase::Entered, "the job runs");
    let stopping = Arc::clone(&worker.stopping);
    let (returned_tx, returned_rx) = mpsc::channel();
    let shutdown = std::thread::spawn(move || {
        worker.shutdown().unwrap();
        let _ignored = returned_tx.send(());
    });

    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    while !stopping.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::yield_now();
    }
    assert!(
        stopping.load(Ordering::Acquire),
        "shutdown takes no more jobs"
    );
    assert!(matches!(
        returned_rx.try_recv(),
        Err(mpsc::TryRecvError::Empty)
    ));
    hold.release();
    returned_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    shutdown.join().unwrap();
    assert!(reply.blocking_recv().is_err(), "shutdown drops the answer");
}
