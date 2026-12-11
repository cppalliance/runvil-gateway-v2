use super::InstanceLock;
use super::Published;
use super::live_elsewhere;
use super::publish;
use super::save;
use super::take_instance_lock;
use super::withdraw;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::UNIX_EPOCH;
/// A folder for one test inside the temporary folder, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-discovery-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn places(&self) -> Places {
        let home = self.0.join("home").into_os_string();
        let places =
            Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone())).unwrap();
        fs::create_dir_all(&places.run_dir).unwrap();
        places
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

fn published(pid: u32) -> Published {
    Published::new(
        8081,
        "k",
        pid,
        UNIX_EPOCH + Duration::from_secs(1_757_000_000),
    )
    .unwrap()
}

#[test]
fn the_file_holds_the_contract_fields_in_order() {
    let scratch = Scratch::new("fields");
    let places = scratch.places();
    publish(&places, &published(4242)).unwrap();
    let text = fs::read_to_string(&places.discovery_file).unwrap();
    assert_eq!(
        text,
        format!(
            "{{\"port\":8081,\"api_key\":\"k\",\"pid\":4242,\"epoch\":1757000000,\"version\":\"{}\",\"started_at\":\"2025-09-04T15:33:20Z\"}}\n",
            env!("CARGO_PKG_VERSION")
        )
    );
    let leftovers: Vec<_> = fs::read_dir(&places.run_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .filter(|name| name.to_string_lossy().ends_with(".rv-tmp"))
        .collect();
    assert!(leftovers.is_empty(), "{leftovers:?}");
}

#[test]
fn publishing_again_replaces_the_file() {
    let scratch = Scratch::new("replace");
    let places = scratch.places();
    publish(&places, &published(1)).unwrap();
    publish(&places, &published(2)).unwrap();
    let text = fs::read_to_string(&places.discovery_file).unwrap();
    assert!(text.contains("\"pid\":2"), "{text}");
}

#[test]
fn withdrawing_removes_only_our_own_file() {
    let scratch = Scratch::new("withdraw");
    let places = scratch.places();
    publish(&places, &published(7)).unwrap();
    assert!(!withdraw(&places, 8).unwrap());
    assert!(places.discovery_file.exists());
    assert!(withdraw(&places, 7).unwrap());
    assert!(!places.discovery_file.exists());
    assert!(!withdraw(&places, 7).unwrap());
    fs::write(&places.discovery_file, "not json").unwrap();
    assert!(!withdraw(&places, 7).unwrap());
    assert!(places.discovery_file.exists());
}

#[test]
fn the_instance_lock_is_held_once_and_released_with_its_file() {
    let scratch = Scratch::new("lock");
    let places = scratch.places();
    fs::write(&places.instance_lock, "keep").unwrap();
    let InstanceLock::Held(first) = take_instance_lock(&places.instance_lock).unwrap() else {
        panic!("the free lock was not taken");
    };
    assert!(matches!(
        take_instance_lock(&places.instance_lock).unwrap(),
        InstanceLock::HeldElsewhere
    ));
    drop(first);
    assert!(matches!(
        take_instance_lock(&places.instance_lock).unwrap(),
        InstanceLock::Held(_)
    ));
    assert_eq!(fs::read_to_string(&places.instance_lock).unwrap(), "keep");
}

#[test]
fn the_key_never_shows_in_debug_output() {
    let mut file = published(1);
    file.api_key = "hidden-key".to_owned();
    assert!(!format!("{file:?}").contains("hidden-key"));
}

#[test]
fn leftover_new_files_from_an_earlier_process_with_the_same_id_do_not_block() {
    let scratch = Scratch::new("leftover");
    let places = scratch.places();
    // A killed earlier run with this process's id may have left any of them.
    for counter in 0..64 {
        fs::write(places.discovery_temp(4242, counter), "half a file").unwrap();
    }
    publish(&places, &published(4242)).unwrap();
    let text = fs::read_to_string(&places.discovery_file).unwrap();
    assert!(text.contains("\"pid\":4242"), "{text}");
}

/// A server on a free port answering one request with 200.
fn healthy_server() -> (u16, std::thread::JoinHandle<()>) {
    use std::io::{Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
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
    let places = scratch.places();
    assert_eq!(live_elsewhere(&places.discovery_file, 7), None);
    let (port, server) = healthy_server();
    let mut file = published(8);
    file.port = port;
    publish(&places, &file).unwrap();
    let live = live_elsewhere(&places.discovery_file, 7).unwrap();
    assert_eq!(
        (live.port, live.api_key.as_str()),
        (port, file.api_key.as_str())
    );
    server.join().unwrap();
}

#[test]
fn our_own_file_or_a_silent_port_is_not_another_live_gateway() {
    let scratch = Scratch::new("not-live");
    let places = scratch.places();
    // Our own pid: not looked at further.
    publish(&places, &published(7)).unwrap();
    assert_eq!(live_elsewhere(&places.discovery_file, 7), None);
    // Another pid, but nothing listens on its port.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut file = published(8);
    file.port = free.local_addr().unwrap().port();
    drop(free);
    publish(&places, &file).unwrap();
    assert_eq!(live_elsewhere(&places.discovery_file, 7), None);
    fs::write(&places.discovery_file, "{\"pid\":8}").unwrap();
    assert_eq!(live_elsewhere(&places.discovery_file, 7), None);
}

/// The names of the files in `folder`, sorted.
fn names_in(folder: &std::path::Path) -> Vec<String> {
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
    let target = scratch.0.join("state.json");
    save(&target, b"first").unwrap();
    save(&target, b"second").unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"second");
    assert_eq!(names_in(&scratch.0), ["state.json"]);
}

#[test]
fn a_safe_save_that_fails_keeps_what_was_there_and_removes_its_temporary_file() {
    let scratch = Scratch::new("save-fails");
    // A folder in the target's place: the rename over it fails.
    let target = scratch.0.join("state.json");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("kept"), b"kept").unwrap();
    assert!(save(&target, b"new").is_err());
    assert_eq!(fs::read(target.join("kept")).unwrap(), b"kept");
    assert_eq!(names_in(&scratch.0), ["state.json"]);
}
