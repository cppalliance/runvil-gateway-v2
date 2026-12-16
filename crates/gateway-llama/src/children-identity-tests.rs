#[cfg(windows)]
use gateway_platform::{
    RunningProcess as Running, child_started_secs as started, own_process_identity as own,
};
#[cfg(windows)]
use std::process::{Command, Stdio};
#[cfg(windows)]
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(windows)]
fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

#[test]
#[cfg(windows)]
fn s1_14_the_gateways_own_start_time_is_known_and_not_in_the_future() {
    let (pid, started) = own();
    assert_eq!(pid, std::process::id());
    assert!(started > 0 && started <= now(), "{started}");
}

#[test]
#[cfg(windows)]
fn s1_15_a_running_process_is_opened_read_and_ended_through_its_handle() {
    let mut child = Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let recorded = started(&child);
    assert!(recorded > 0 && recorded <= now(), "{recorded}");
    let running = Running::open(child.id(), true).unwrap();
    assert_eq!(running.started(), recorded);
    let program = running.program().unwrap();
    assert!(
        program
            .file_name()
            .unwrap()
            .to_string_lossy()
            .eq_ignore_ascii_case("ping.exe"),
        "{}",
        program.display()
    );
    assert!(!running.has_exited());
    running.end();
    assert!(running.wait_until(Instant::now() + Duration::from_secs(5)));
    child.wait().unwrap();
    // A process that has exited is not found running.
    assert!(Running::open(child.id(), false).is_none());
}
