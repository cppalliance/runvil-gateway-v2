//! Discovery file (`gateway.json`), instance lock, and Workshop `/health`
//! probe tests.

use super::{
    InstanceLock, Published, healthy, live_elsewhere, publish, take_instance_lock, withdraw,
};
use crate::atomic_write::atomic_save as save;
use crate::scratch::Scratch;
use std::fs;
use std::io::{Read as _, Write as _};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

const TEST_VERSION: &str = "0.4.0-dev";

/// Scratch run folder, discovery file, and instance lock paths.
fn run_paths(scratch: &Scratch) -> (PathBuf, PathBuf, PathBuf) {
    let run_dir = scratch.join("home").join(".runvil").join("run");
    fs::create_dir_all(&run_dir).unwrap();
    (
        run_dir.clone(),
        run_dir.join("gateway.json"),
        run_dir.join("gateway.instance.lock"),
    )
}

fn published(pid: u32) -> Published {
    Published::new(
        8081,
        "k",
        pid,
        UNIX_EPOCH + Duration::from_secs(1_757_000_000),
        TEST_VERSION,
    )
    .unwrap()
}

/// A one-request server on a free port answering `answer`.
fn answering(answer: &'static str) -> (u16, thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = vec![0u8; 1024];
        let read = stream.read(&mut request).unwrap();
        stream.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&request[..read]).into_owned()
    });
    (port, server)
}

#[test]
fn a_200_is_healthy_and_the_probe_is_workshops() {
    let (port, server) = answering("HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\n{}");
    assert!(healthy(port));
    assert_eq!(
        server.join().unwrap(),
        format!("GET /health HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n\r\n")
    );
}

#[test]
fn other_answers_are_not_healthy() {
    for answer in [
        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\n\r\n",
        "HTTP/1.1 2000 OK\r\n\r\n",
        "nonsense\r\n\r\n",
    ] {
        let (port, server) = answering(answer);
        assert!(!healthy(port), "{answer}");
        server.join().unwrap();
    }
}

#[test]
fn the_file_holds_the_contract_fields_in_order() {
    let scratch = Scratch::new("fields");
    let (run_dir, discovery_file, _) = run_paths(&scratch);
    publish(&discovery_file, &published(4242)).unwrap();
    let text = fs::read_to_string(&discovery_file).unwrap();
    assert_eq!(
        text,
        format!(
            "{{\"port\":8081,\"api_key\":\"k\",\"pid\":4242,\"epoch\":1757000000,\"version\":\"{TEST_VERSION}\",\"started_at\":\"2025-09-04T15:33:20Z\"}}\n",
        )
    );
    let leftovers: Vec<_> = fs::read_dir(&run_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".rv-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
    #[cfg(unix)]
    assert!(crate::owner_only::only_owner(&discovery_file).unwrap());
}

#[cfg(unix)]
#[test]
fn c1_3_on_unix_the_discovery_file_is_readable_by_its_owner_only() {
    let scratch = Scratch::new("owner-only");
    let (_, discovery_file, _) = run_paths(&scratch);
    publish(&discovery_file, &published(1)).unwrap();
    assert!(
        crate::owner_only::only_owner(&discovery_file).unwrap(),
        "gateway.json is readable by its owner only"
    );
    // A file made the ordinary way is not, so the check means something.
    let ordinary = scratch.join("ordinary.txt");
    fs::write(&ordinary, "x").unwrap();
    assert!(!crate::owner_only::only_owner(&ordinary).unwrap());
    // Replacing it keeps the owner-only permissions.
    publish(&discovery_file, &published(2)).unwrap();
    assert!(crate::owner_only::only_owner(&discovery_file).unwrap());
}

#[test]
fn publishing_again_replaces_the_file() {
    let scratch = Scratch::new("replace");
    let (_, discovery_file, _) = run_paths(&scratch);
    publish(&discovery_file, &published(1)).unwrap();
    publish(&discovery_file, &published(2)).unwrap();
    let text = fs::read_to_string(&discovery_file).unwrap();
    assert!(text.contains("\"pid\":2"), "{text}");
}

#[test]
fn withdrawing_removes_only_our_own_file() {
    let scratch = Scratch::new("withdraw");
    let (_, discovery_file, _) = run_paths(&scratch);
    publish(&discovery_file, &published(7)).unwrap();
    assert!(!withdraw(&discovery_file, 8).unwrap());
    assert!(discovery_file.exists());
    assert!(withdraw(&discovery_file, 7).unwrap());
    assert!(!discovery_file.exists());
    assert!(!withdraw(&discovery_file, 7).unwrap());
    // A file that cannot be read as JSON is not ours to remove.
    fs::write(&discovery_file, "not json").unwrap();
    assert!(!withdraw(&discovery_file, 7).unwrap());
    assert!(discovery_file.exists());
}

#[test]
fn the_instance_lock_is_held_once_and_released_with_its_file() {
    let scratch = Scratch::new("lock");
    let (_, _, instance_lock) = run_paths(&scratch);
    fs::write(&instance_lock, "keep").unwrap();
    let InstanceLock::Held(first) = take_instance_lock(&instance_lock).unwrap() else {
        panic!("the free lock was not taken");
    };
    assert!(matches!(
        take_instance_lock(&instance_lock).unwrap(),
        InstanceLock::HeldElsewhere
    ));
    drop(first);
    assert!(matches!(
        take_instance_lock(&instance_lock).unwrap(),
        InstanceLock::Held(_)
    ));
    assert_eq!(fs::read_to_string(&instance_lock).unwrap(), "keep");
}

#[test]
fn the_key_never_shows_in_debug_output() {
    let file = published(1).with_api_key("hidden-key");
    assert!(!format!("{file:?}").contains("hidden-key"));
    let live = super::Live::new(8081, "hidden-live-key");
    assert!(!format!("{live:?}").contains("hidden-live-key"));
}

/// A killed earlier process may have left half-written files in the run folder;
/// publishing still succeeds cleanly.
#[test]
fn leftover_new_files_from_an_earlier_process_with_the_same_id_do_not_block() {
    let scratch = Scratch::new("leftover");
    let (run_dir, discovery_file, _) = run_paths(&scratch);
    for counter in 0..64 {
        fs::write(
            run_dir.join(format!("gateway.json.4242-{counter}.rv-tmp")),
            "half a file",
        )
        .unwrap();
    }
    publish(&discovery_file, &published(4242)).unwrap();
    let text = fs::read_to_string(&discovery_file).unwrap();
    assert!(text.contains("\"pid\":4242"), "{text}");
}

/// A one-request `/health` server answering 200 on a free port.
fn healthy_server() -> (u16, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 15\r\n\r\n{\"status\":\"ok\"}")
            .unwrap();
    });
    (port, server)
}

#[test]
fn another_live_gateway_is_found_by_its_file_and_health() {
    let scratch = Scratch::new("live");
    let (_, discovery_file, _) = run_paths(&scratch);
    assert_eq!(live_elsewhere(&discovery_file, 7), None);
    let (port, server) = healthy_server();
    let file = published(8).with_port(port);
    publish(&discovery_file, &file).unwrap();
    let live = live_elsewhere(&discovery_file, 7).unwrap();
    assert_eq!((live.port(), live.api_key()), (port, file.api_key()));
    server.join().unwrap();
}

#[test]
fn our_own_file_or_a_silent_port_is_not_another_live_gateway() {
    let scratch = Scratch::new("not-live");
    let (_, discovery_file, _) = run_paths(&scratch);
    publish(&discovery_file, &published(7)).unwrap();
    assert_eq!(live_elsewhere(&discovery_file, 7), None);
    // Reserve a port, drop the listener so nothing answers there, and publish it.
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let file = published(8).with_port(free.local_addr().unwrap().port());
    drop(free);
    publish(&discovery_file, &file).unwrap();
    assert_eq!(live_elsewhere(&discovery_file, 7), None);
    // Missing key: ignored.
    fs::write(&discovery_file, "{\"pid\":8}").unwrap();
    assert_eq!(live_elsewhere(&discovery_file, 7), None);
}

fn names_in(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[test]
fn a_safe_save_replaces_the_file_and_leaves_no_temporary_file() {
    let scratch = Scratch::new("save");
    let target = scratch.join("state.json");
    save(&target, b"first").unwrap();
    save(&target, b"second").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(names_in(scratch.path()), ["state.json"]);
    #[cfg(unix)]
    assert!(crate::owner_only::only_owner(&target).unwrap());
}

#[test]
fn a_safe_save_that_fails_keeps_what_was_there_and_removes_its_temporary_file() {
    let scratch = Scratch::new("save-fails");
    let target = scratch.join("state.json");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("kept"), b"kept").unwrap();
    assert!(save(&target, b"new").is_err());
    assert_eq!(fs::read(target.join("kept")).unwrap(), b"kept");
    assert_eq!(names_in(scratch.path()), ["state.json"]);
}
