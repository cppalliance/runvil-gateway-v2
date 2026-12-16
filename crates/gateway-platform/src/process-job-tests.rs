#![cfg(windows)]

use super::in_job;
use super::limit_flags;
use super::spawn_tied;
use super::spawn_with;
use crate::scratch::Scratch;
use std::process::Command;
use std::process::Stdio;
use std::time::Duration;
use std::time::Instant;

fn ping(seconds: u32) -> Command {
    let mut command = Command::new("ping");
    command
        .args(["-n", &seconds.to_string(), "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

#[test]
fn s1_22_a_model_server_is_in_the_job_before_it_runs_and_then_runs() {
    let mut child = spawn_tied(&mut ping(30)).unwrap();
    assert!(in_job(&child).unwrap());
    // Resumed: it runs (still running a moment later, then it ends when
    // killed by its handle).
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(child.try_wait().unwrap().is_none());
    child.kill().unwrap();
    child.wait().unwrap();
    // A short one runs to its end, so its main thread was resumed.
    let mut command = Command::new("cmd");
    command.args(["/c", "exit 7"]);
    let status = spawn_tied(&mut command).unwrap().wait().unwrap();
    assert_eq!(status.code(), Some(7));
}

/// What the log got, shared with the subscriber that writes it.
#[derive(Clone, Default)]
struct Logs(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn s1_22_a_model_server_that_cannot_be_tied_is_warned_about_and_runs_on() {
    let logs = Logs::default();
    let writer = logs.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _default = tracing::subscriber::set_default(subscriber);
    let mut command = Command::new("cmd");
    command.args(["/c", "exit 7"]);
    let child = spawn_with(&mut command, |_| Err("refused for the test"));
    // It runs on: resumed, it runs to its end.
    let status = child.unwrap().wait().unwrap();
    assert_eq!(status.code(), Some(7));
    let text = String::from_utf8_lossy(&logs.0.lock().unwrap()).into_owned();
    assert!(
        text.contains(" WARN ")
            && text.contains("could not tie child to gateway lifetime: refused for the test"),
        "{text}"
    );
}

/// Names the file where [`killed_gateway_helper`] writes its model server's
/// process id; set only on the process the test below starts.
const HELPER: &str = "RUNVIL_GATEWAY_JOB_TEST_PID_FILE";

/// Not a test on its own (it does nothing unless [`HELPER`] is set): the
/// "Gateway" of the test below, run as a process of its own. It starts a
/// model server and hangs before placing it in the job or resuming it,
/// until it is killed.
#[test]
fn killed_gateway_helper() {
    let Some(pid_file) = std::env::var_os(HELPER) else {
        return;
    };
    let _ = spawn_with(&mut ping(60), |child| -> Result<(), std::io::Error> {
        let pid_file = std::path::Path::new(&pid_file);
        let partial = pid_file.with_extension("partial");
        std::fs::write(&partial, child.id().to_string()).unwrap();
        std::fs::rename(&partial, pid_file).unwrap();
        loop {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
}

/// Whether the process `pid` is a running `ping`.
fn ping_running(pid: u32) -> bool {
    let listed = Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .stdin(Stdio::null())
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout)
        .to_ascii_lowercase()
        .contains("ping.exe")
}

#[test]
fn s1_22_a_model_server_being_started_when_the_gateway_is_killed_ends_with_it() {
    let dir = Scratch::new("killed-gateway");
    let pid_file = dir.join("model-server.pid");
    let mut gateway = Command::new(std::env::current_exe().unwrap())
        .args([
            "process::job_tests::killed_gateway_helper",
            "--exact",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(HELPER, &pid_file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    let pid = loop {
        if let Some(pid) = std::fs::read_to_string(&pid_file)
            .ok()
            .and_then(|text| text.parse::<u32>().ok())
        {
            break pid;
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "the helper never started its model server"
        );
        std::thread::sleep(Duration::from_millis(20));
    };
    // Killed by its handle between starting the model server and placing
    // it in the job.
    gateway.kill().unwrap();
    gateway.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut alive = ping_running(pid);
    while alive && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(100));
        alive = ping_running(pid);
    }
    if alive {
        // Left behind: end it, by its id, before failing.
        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    assert!(
        !alive,
        "the model server (process {pid}) outlived its killed Gateway"
    );
}

#[test]
fn s1_22_c3_9_the_job_ends_its_programs_and_lets_only_detached_ones_leave() {
    use windows_sys::Win32::System::JobObjects::{
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
    };
    let flags = limit_flags().unwrap();
    assert_ne!(flags & JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, 0);
    // Only a program started asking to leave may (Workshop and the
    // browser, `gateway_platform::start_detached`); a model server never asks.
    assert_ne!(flags & JOB_OBJECT_LIMIT_BREAKAWAY_OK, 0);
    assert_eq!(flags & JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK, 0);
    let mut child = spawn_tied(&mut ping(30)).unwrap();
    assert!(in_job(&child).unwrap());
    child.kill().unwrap();
    child.wait().unwrap();
}
