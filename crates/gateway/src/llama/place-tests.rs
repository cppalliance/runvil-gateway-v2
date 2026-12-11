use super::Folders;
use super::Repair;
use super::program_in;
use super::put_in_place;
use super::repair;
#[cfg(windows)]
use super::{Bounds, run_stopping, run_with_limit, wait_within};
use crate::llama::find::PROGRAM;
use crate::llama::find::RECORD_FILE;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
fn folders(root: &Path) -> Folders {
    Folders {
        install: root.join("llama.cpp"),
        download: root.join("llama.cpp.download"),
        staging: root.join("llama.cpp.staging"),
        rollback: root.join("llama.cpp.rollback"),
    }
}

/// Makes `folder` holding the file `marker`.
fn holding(folder: &Path, marker: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(marker), marker).unwrap();
}

#[test]
fn s13_13_the_shallowest_program_is_found_folders_in_name_order() {
    let dir = Scratch::new("bfs");
    let root = dir.path();
    holding(&root.join("b").join("deep"), PROGRAM);
    holding(&root.join("c"), PROGRAM);
    holding(&root.join("a"), "other");
    assert_eq!(program_in(root), Some(root.join("c").join(PROGRAM)));
    holding(&root.join("a").join("x"), PROGRAM);
    assert_eq!(program_in(root), Some(root.join("c").join(PROGRAM)));
    holding(&root.join("a"), PROGRAM);
    assert_eq!(program_in(root), Some(root.join("a").join(PROGRAM)));
    holding(root, PROGRAM);
    assert_eq!(program_in(root), Some(root.join(PROGRAM)));
    assert_eq!(program_in(&root.join("a").join("x").join("none")), None);
}

#[test]
fn s13_14_a_first_install_is_renamed_into_place() {
    let dir = Scratch::new("first");
    let folders = folders(dir.path());
    holding(&folders.staging, "new");
    put_in_place(&folders).unwrap();
    assert!(folders.install.join("new").is_file());
    assert!(!folders.staging.exists() && !folders.rollback.exists());
}

#[test]
fn s13_14_the_old_build_is_replaced_and_its_rollback_removed() {
    let dir = Scratch::new("replace");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    holding(&folders.rollback, "older");
    holding(&folders.staging, "new");
    put_in_place(&folders).unwrap();
    assert!(folders.install.join("new").is_file());
    assert!(!folders.install.join("old").exists());
    assert!(!folders.staging.exists() && !folders.rollback.exists());
}

#[test]
fn s13_14_when_the_new_build_cannot_be_put_in_place_the_old_one_is_put_back() {
    let dir = Scratch::new("back");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    let error = put_in_place(&folders).unwrap_err();
    assert!(
        error.starts_with(&format!(
            "putting the new build in place at {} (",
            folders.install.display()
        )),
        "{error}"
    );
    assert!(folders.install.join("old").is_file());
    assert!(!folders.rollback.exists());
}

#[test]
fn s13_15_an_interrupted_install_is_renamed_back() {
    let dir = Scratch::new("repair");
    let folders = folders(dir.path());
    assert_eq!(repair(&folders), Repair::Nothing);
    holding(&folders.rollback, "old");
    assert_eq!(
        repair(&folders),
        Repair::Nothing,
        "no record: not an install"
    );
    fs::write(
        folders.rollback.join(RECORD_FILE),
        r#"{"tag":"b1","backend":"vulkan","asset":"a.zip","sha256":"00","size_bytes":1,"binary":"llama-server.exe","installed_at":"2026-11-18T08:00:00Z"}"#,
    )
    .unwrap();
    holding(&folders.install, "current");
    assert_eq!(repair(&folders), Repair::Nothing, "an install is in place");
    fs::remove_dir_all(&folders.install).unwrap();
    assert_eq!(repair(&folders), Repair::Restored);
    assert!(folders.install.join("old").is_file());
    assert!(!folders.rollback.exists());
}

#[test]
fn s13_14_an_old_build_that_cannot_be_moved_aside_is_left_in_place() {
    let dir = Scratch::new("aside");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    holding(&folders.staging, "new");
    // A rollback "folder" that is a file cannot be removed as a folder.
    fs::write(&folders.rollback, b"in the way").unwrap();
    let error = put_in_place(&folders).unwrap_err();
    assert!(
        error.starts_with("moving the old build aside (")
            && error.ends_with("); is a llama-server from it still running?"),
        "{error}"
    );
    assert!(folders.install.join("old").is_file());
    assert!(folders.staging.join("new").is_file());
}

/// `ping` from the system folder, waiting about `seconds`.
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
    .0;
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
        .0;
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
