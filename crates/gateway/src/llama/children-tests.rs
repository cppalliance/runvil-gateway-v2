use super as identity;
use super::Entry;
use super::RECORD_FILE;
use super::Record;
#[cfg(windows)]
use super::resident;
use super::same_program;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
/// A process a test started that runs for half a minute unless ended.
fn sleeper() -> Child {
    Command::new("ping")
        .args(["-n", "30", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap()
}

/// Its full program path, as the system reports it.
fn ping_program() -> PathBuf {
    let mut child = sleeper();
    let program = identity::Running::open(child.id(), false)
        .and_then(|process| process.program())
        .unwrap();
    child.kill().unwrap();
    child.wait().unwrap();
    program
}

/// An entry for `child` running `program`, of a Gateway no longer running
/// (process id 0 with start time 1 is never a running Gateway).
fn leftover(child: &Child, program: PathBuf) -> Entry {
    Entry {
        gateway_pid: 0,
        gateway_started: 1,
        pid: child.id(),
        started: identity::started(child),
        program,
    }
}

/// Whether `child` is still running; ends it if so.
fn still_running(mut child: Child) -> bool {
    let running = child.try_wait().unwrap().is_none();
    if running {
        child.kill().unwrap();
    }
    child.wait().unwrap();
    running
}

fn entry(pid: u32) -> Entry {
    Entry {
        gateway_pid: 7,
        gateway_started: 100,
        pid,
        started: 200,
        program: PathBuf::from("C:/llama/llama-server.exe"),
    }
}

#[test]
fn s1_14_s2_33_entries_are_added_and_removed_through_a_renamed_temporary_file() {
    let scratch = Scratch::new("record-add-remove");
    let record = Record::in_folder(&scratch.join("run"));
    record.add(&entry(1));
    record.add(&entry(2));
    assert_eq!(record.entries(), vec![entry(1), entry(2)]);
    record.remove(&entry(1));
    record.remove(&entry(3));
    assert_eq!(record.entries(), vec![entry(2)]);
    let text = fs::read_to_string(scratch.join("run").join(RECORD_FILE)).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(
        value,
        serde_json::json!({"model_servers": [{
            "gateway_pid": 7, "gateway_started": 100, "pid": 2, "started": 200,
            "program": "C:/llama/llama-server.exe"
        }]})
    );
    let names: Vec<String> = fs::read_dir(scratch.join("run"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec![RECORD_FILE.to_owned()]);
}

#[test]
fn s1_14_an_unreadable_record_counts_as_empty() {
    let scratch = Scratch::new("record-unreadable");
    let path = scratch.join(RECORD_FILE);
    fs::write(&path, b"{ half a fi").unwrap();
    let record = Record::in_folder(scratch.path());
    assert_eq!(record.entries(), Vec::new());
    record.add(&entry(5));
    assert_eq!(record.entries(), vec![entry(5)]);
}

#[test]
fn s1_14_a_record_without_a_place_keeps_nothing() {
    let record = Record::default();
    record.add(&entry(1));
    assert_eq!(record.entries(), Vec::new());
    assert_eq!(record.stop_leftovers(), 0);
}

#[test]
fn s1_15_same_program_compares_resolved_paths_or_else_literally() {
    let scratch = Scratch::new("same-program");
    let file = scratch.join("llama-server.exe");
    fs::write(&file, b"x").unwrap();
    let roundabout = scratch.join("sub").join("..").join("llama-server.exe");
    fs::create_dir(scratch.join("sub")).unwrap();
    assert!(same_program(&file, &roundabout));
    assert!(!same_program(&file, &scratch.join("other.exe")));
    let gone = scratch.join("gone.exe");
    assert!(same_program(&gone, &gone));
    assert!(!same_program(
        &gone,
        &scratch.join("sub").join("..").join("gone.exe")
    ));
}

#[test]
#[cfg(windows)]
fn s1_15_only_a_provable_leftover_of_a_gateway_no_longer_running_is_stopped() {
    let scratch = Scratch::new("leftovers");
    let program = ping_program();
    let ours = sleeper();
    let wrong_start = sleeper();
    let unknown_start = sleeper();
    let wrong_program = sleeper();
    let other_gateway = sleeper();
    let others_server = sleeper();
    let record = Record::in_folder(scratch.path());
    record.add(&leftover(&ours, program.clone()));
    record.add(&Entry {
        started: identity::started(&wrong_start) - 5,
        ..leftover(&wrong_start, program.clone())
    });
    record.add(&Entry {
        started: 0,
        ..leftover(&unknown_start, program.clone())
    });
    record.add(&leftover(&wrong_program, scratch.join("llama-server.exe")));
    let kept = Entry {
        gateway_pid: other_gateway.id(),
        gateway_started: identity::started(&other_gateway),
        ..leftover(&others_server, program)
    };
    record.add(&kept);
    assert_eq!(record.stop_leftovers(), 1);
    assert_eq!(record.entries(), vec![kept]);
    assert!(!still_running(ours));
    assert!(still_running(wrong_start));
    assert!(still_running(unknown_start));
    assert!(still_running(wrong_program));
    assert!(still_running(others_server));
    assert!(still_running(other_gateway));
}

#[test]
#[cfg(windows)]
fn s1_14_a_record_that_cannot_be_read_for_a_moment_keeps_its_other_entries() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new("record-held");
    let record = Record::in_folder(scratch.path());
    record.add(&entry(1));
    // Another program (a virus scanner, say) holds the file: reading it
    // fails, replacing it does not.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(4) // FILE_SHARE_DELETE only
        .open(scratch.join(RECORD_FILE))
        .unwrap();
    record.add(&entry(2));
    drop(held);
    assert_eq!(record.entries(), vec![entry(1), entry(2)]);
}

#[test]
#[cfg(windows)]
fn s1_14_s1_15_a_record_that_cannot_be_read_before_anything_is_known_is_left_as_it_is() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new("record-held-at-start");
    Record::in_folder(scratch.path()).add(&entry(1));
    let record = Record::in_folder(scratch.path());
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(4) // FILE_SHARE_DELETE only
        .open(scratch.join(RECORD_FILE))
        .unwrap();
    assert_eq!(record.stop_leftovers(), 0);
    record.add(&entry(2));
    drop(held);
    assert_eq!(record.entries(), vec![entry(1)]);
}

#[test]
#[cfg(windows)]
fn s1_11_a_running_programs_resident_memory_is_read() {
    let mut child = Command::new("cmd")
        .args(["/C", "ping -n 3 127.0.0.1 >NUL"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    let bytes = resident(&child);
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(bytes.is_some_and(|bytes| bytes > 0), "{bytes:?}");
}
