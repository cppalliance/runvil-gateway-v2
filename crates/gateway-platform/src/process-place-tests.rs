#[cfg(windows)]
use super::{Bounds, run_stopping, run_with_limit, wait_within};
#[cfg(windows)]
use std::path::Path;

#[cfg(windows)]
fn pinging(seconds: u32, extra: &[&str]) -> std::process::Command {
    let root = std::env::var_os("SystemRoot").unwrap();
    let ping = Path::new(&root).join("System32").join("PING.EXE");
    let mut command = std::process::Command::new(ping);
    command
        .args(["-n", &seconds.to_string(), "127.0.0.1"])
        .args(extra);
    command
}

#[cfg(windows)]
#[test]
fn s13_13_a_program_that_does_not_answer_in_time_is_stopped() {
    let started = std::time::Instant::now();
    let error = run_with_limit(
        pinging(30, &[]),
        std::time::Duration::from_secs(1),
        std::time::Duration::from_secs(1),
    )
    .unwrap_err()
    .to_string();
    assert!(error.starts_with("no answer within 1 s"), "{error}");
    assert!(started.elapsed() < std::time::Duration::from_secs(10));
}

#[cfg(windows)]
#[test]
fn s13_13_the_wait_for_a_stopped_program_to_end_has_a_limit() {
    // KNOWN-PROBLEMS.md, 2026-11-23: after its time is up a program is
    // stopped, then waited for; a program that does not end (Windows can
    // hold one that is stuck in the system) must not hold the caller.
    let mut child = pinging(8, &[])
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let (send, receive) = std::sync::mpsc::channel();
    let waiter = std::thread::spawn(move || {
        let started = std::time::Instant::now();
        let ended = wait_within(&mut child, std::time::Duration::from_millis(300));
        let _ = send.send((ended, started.elapsed()));
        child
    });
    let answer = receive.recv_timeout(std::time::Duration::from_secs(4));
    // Stopped by its own handle, whatever the answer.
    if let Ok(mut child) = waiter.join() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let (ended, took) = answer.expect("the wait had no limit");
    assert!(ended.is_none(), "{ended:?}");
    assert!(took < std::time::Duration::from_secs(2), "{took:?}");
}

#[cfg(windows)]
#[test]
fn s13_13_a_program_that_does_not_end_when_stopped_does_not_hold_up_the_answer() {
    // KNOWN-PROBLEMS.md, 2026-11-23: here the stop does nothing, as when
    // Windows holds a stopped program; the ping would run 8 s. The answer
    // still comes one grace after the limit, and the ping then ends with
    // its job (by the job's handle).
    let limit = std::time::Duration::from_millis(500);
    let grace = std::time::Duration::from_secs(1);
    let bounds = Bounds {
        limit,
        grace,
        most: 1024,
        stdout_only: false,
        tree: true,
    };
    let started = std::time::Instant::now();
    let error = run_stopping(pinging(8, &[]), bounds, |_, _| {})
        .unwrap_err()
        .to_string();
    let took = started.elapsed();
    assert!(error.starts_with("no answer within 500 ms"), "{error}");
    assert!(
        took < limit + grace + std::time::Duration::from_secs(2),
        "{took:?}"
    );
}

#[cfg(windows)]
#[test]
fn s13_13_a_process_left_holding_the_output_does_not_hold_up_the_try() {
    // cmd ends at once, leaving a ping that keeps the output pipes open.
    let root = std::env::var_os("SystemRoot").unwrap();
    let cmd = Path::new(&root).join("System32").join("cmd.exe");
    let mut command = std::process::Command::new(cmd);
    command.args(["/c", "start", "/b", "PING.EXE", "-n", "8", "127.0.0.1"]);
    let started = std::time::Instant::now();
    let (status, _) = run_with_limit(
        command,
        std::time::Duration::from_secs(20),
        std::time::Duration::from_secs(1),
    )
    .unwrap();
    assert!(status.success());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );
}
