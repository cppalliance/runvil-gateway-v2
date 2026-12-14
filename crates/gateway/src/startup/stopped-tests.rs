use super::Ended;
use super::LLAMA_JOB_WAIT;
use super::hold;
use super::let_go;
use super::llama_job_ended;
use super::reason;
use super::taken_elsewhere;

use crate::llama::manage::Job;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use crate::startup::StartError;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use crate::startup::registry::StandIn;
use crate::startup::stop::Stop;
use crate::startup::tray::Choice;
use crate::startup::tray::Feed;
use crate::startup::tray::Gateway;
use crate::startup::tray::Tray;
use crate::startup::tray::react;
use gateway_platform::InstanceLock;
use gateway_platform::Published;
use std::io;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use std::time::SystemTime;
use tokio::sync::Notify;
fn bind_error(address: &str, kind: io::ErrorKind) -> StartError {
    StartError::Bind {
        address: address.parse::<SocketAddr>().unwrap(),
        source: io::Error::new(kind, r"C:\Users\someone\secret-key-0123 was in the way"),
    }
}

#[test]
fn s1_28_the_reason_line_is_one_short_plain_line() {
    for (error, expected) in [
        (
            bind_error("127.0.0.1:52011", io::ErrorKind::AddrInUse),
            "Port 52011 is in use",
        ),
        (
            bind_error("0.0.0.0:52011", io::ErrorKind::AddrInUse),
            "Port 52011 is in use",
        ),
        (
            bind_error("192.168.1.50:52011", io::ErrorKind::AddrNotAvailable),
            "The address 192.168.1.50 is not on this computer",
        ),
        (
            bind_error("127.0.0.1:52011", io::ErrorKind::PermissionDenied),
            "Port 52011 cannot be used: access denied",
        ),
        (
            bind_error("[::1]:52011", io::ErrorKind::Other),
            "Cannot listen on [::1]:52011",
        ),
        (
            StartError::ServerEnded("JoinError::Panic(Id(7), ...)".to_owned()),
            "The listener stopped unexpectedly",
        ),
    ] {
        let line = reason(&error);
        assert_eq!(line, expected, "{error:?}");
        // No path, no key and none of the system's own words (D-133): the
        // full reason is the log's.
        for word in ["\\", "/", "secret", "key", "Join", "\n"] {
            assert!(!line.contains(word), "{word:?} in {line:?}");
        }
    }
}

#[tokio::test]
async fn s1_28_s1_1_a_port_already_taken_reads_port_n_is_in_use() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = taken.local_addr().unwrap();
    let source = tokio::net::TcpListener::bind(address).await.unwrap_err();
    let error = StartError::Bind { address, source };
    assert_eq!(reason(&error), format!("Port {} is in use", address.port()));
}

/// The places of a home inside `folder`.
fn places_in(folder: &Scratch) -> Places {
    let home = folder.join("home");
    Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone().into_os_string())).unwrap()
}

/// A tray whose icon stays until the process exits.
fn staying(feed: &Feed) -> Tray {
    Tray::spawn(feed, |feed| {
        while !feed.closing() {
            std::thread::sleep(Duration::from_millis(10));
        }
    })
    .unwrap()
}

#[tokio::test]
async fn s1_28_c3_9_s1_24_after_serving_stops_the_stop_work_runs_and_the_error_stays_until_quit() {
    // D-135, the owner's answer B (OVERNIGHT-DECISIONS.md 116).
    let folder = Scratch::new("s1_28_error_stays_until_quit");
    let stop = Stop::new();
    let feed = Feed::new(&Progress::new());
    let tray = staying(&feed);
    let gateway = Gateway {
        stop: stop.clone(),
        settings_url: "http://127.0.0.1:1/auth?key=k".to_owned(),
        places: places_in(&folder),
        workshop: None,
        registry: Arc::new(StandIn::default()),
        program: None,
    };
    let worked = AtomicBool::new(false);
    let error = bind_error("127.0.0.1:52011", io::ErrorKind::AddrInUse);
    {
        // Stands in for the stop's work: downloads cancelled, model
        // servers and start-up loads stopped. It runs with the error and
        // its reason shown.
        let work = async {
            assert_eq!(feed.line(), "Error - serving stopped");
            assert_eq!(feed.reason().as_deref(), Some("Port 52011 is in use"));
            worked.store(true, Ordering::Relaxed);
        };
        let never = std::future::pending::<()>();
        let held = hold(&tray, &error, (work, async {}), (stop.requested(), never));
        tokio::pin!(held);
        // It stays: no time limit ends it.
        let waited = tokio::time::timeout(Duration::from_millis(300), &mut held).await;
        assert!(waited.is_err(), "the error did not stay");
        assert!(
            worked.load(Ordering::Relaxed),
            "the stop's work did not run"
        );
        assert_eq!(feed.line(), "Error - serving stopped");
        assert!(!feed.serving());
        assert!(!feed.closing());
        // Quit ends it with the usual stop, and the icon goes.
        react(Choice::Quit, &gateway);
        let ended = tokio::time::timeout(Duration::from_secs(5), held)
            .await
            .unwrap();
        assert_eq!(ended, Ended::Asked);
    }
    // The icon stays, unchanged, until the process exits (12.10).
    assert!(!feed.closing());
    assert_eq!(feed.line(), "Error - serving stopped");
    assert_eq!(feed.reason().as_deref(), Some("Port 52011 is in use"));
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[tokio::test]
async fn s1_28_c3_9_s1_24_a_serving_error_does_not_wait_for_an_icon_that_is_gone() {
    // The icon's thread ended (it could not be shown): no Quit can come,
    // so the Gateway goes on to exit instead of waiting unseen.
    let feed = Feed::new(&Progress::new());
    let tray = Tray::spawn(&feed, |_| {}).unwrap();
    let never = std::future::pending::<()>();
    let error = StartError::ServerEnded("ended".to_owned());
    let held = hold(
        &tray,
        &error,
        (async {}, async {}),
        (never, std::future::pending()),
    );
    let ended = tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .unwrap();
    assert_eq!(ended, Ended::IconGone);
    assert_eq!(
        feed.reason().as_deref(),
        Some("The listener stopped unexpectedly")
    );
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[tokio::test]
async fn s1_28_c3_3_it_lets_go_after_the_stop_work_and_leaves_once_another_gateway_starts() {
    // D-135: while it stays it holds nothing a fresh Gateway needs, and it
    // leaves by itself once one has started.
    let feed = Feed::new(&Progress::new());
    let tray = staying(&feed);
    let steps = Mutex::new(Vec::new());
    let started = Notify::new();
    let error = bind_error("127.0.0.1:52011", io::ErrorKind::AddrInUse);
    let work = async { steps.lock().unwrap().push("work") };
    let gone = async { steps.lock().unwrap().push("let go") };
    let taken = async {
        started.notified().await;
        steps.lock().unwrap().push("taken");
    };
    {
        let held = hold(&tray, &error, (work, gone), (std::future::pending(), taken));
        tokio::pin!(held);
        let waited = tokio::time::timeout(Duration::from_millis(300), &mut held).await;
        assert!(waited.is_err(), "it did not stay");
        assert_eq!(*steps.lock().unwrap(), ["work", "let go"]);
        started.notify_one();
        let ended = tokio::time::timeout(Duration::from_secs(5), held)
            .await
            .unwrap();
        assert_eq!(ended, Ended::AnotherGateway);
    }
    assert_eq!(*steps.lock().unwrap(), ["work", "let go", "taken"]);
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[tokio::test]
async fn s1_28_quit_while_it_waits_to_let_go_ends_it_at_once() {
    // A llama.cpp job still running holds up the letting go (up to its
    // limit); Quit is never held up by it.
    let feed = Feed::new(&Progress::new());
    let tray = staying(&feed);
    let stop = Stop::new();
    stop.request();
    let error = StartError::ServerEnded("ended".to_owned());
    let held = hold(
        &tray,
        &error,
        (async {}, std::future::pending()),
        (stop.requested(), std::future::pending()),
    );
    let ended = tokio::time::timeout(Duration::from_secs(5), held)
        .await
        .unwrap();
    assert_eq!(ended, Ended::Asked);
    assert!(tray.end_now(Duration::from_secs(5)));
}

#[tokio::test]
async fn s1_28_c3_3_the_lock_is_looked_at_without_keeping_it_and_another_holder_is_seen() {
    let folder = Scratch::new("s1_28_lock_looked_at");
    let path = folder.join("gateway.instance.lock");
    let looking = taken_elsewhere(&path, Duration::from_millis(20));
    tokio::pin!(looking);
    // Free: it keeps looking.
    let waited = tokio::time::timeout(Duration::from_millis(300), &mut looking).await;
    assert!(waited.is_err(), "it saw a holder where there is none");
    // It never keeps the lock: another Gateway can take it.
    let held = loop {
        match gateway_platform::take_instance_lock(&path).unwrap() {
            InstanceLock::Held(file) => break file,
            InstanceLock::HeldElsewhere => tokio::time::sleep(Duration::from_millis(5)).await,
        }
    };
    tokio::time::timeout(Duration::from_secs(5), looking)
        .await
        .unwrap();
    drop(held);
}

/// The places of a home inside `folder`, with its run folder made.
fn places_with_run_dir(folder: &Scratch) -> Places {
    let places = places_in(folder);
    std::fs::create_dir_all(&places.run_dir).unwrap();
    places
}

#[tokio::test]
async fn s1_28_c3_3_c1_2_letting_go_removes_its_gateway_json_and_releases_the_lock() {
    let folder = Scratch::new("s1_28_let_go");
    let places = places_with_run_dir(&folder);
    let InstanceLock::Held(file) =
        gateway_platform::take_instance_lock(&places.instance_lock).unwrap()
    else {
        panic!("the lock is held");
    };
    let mut lock = Some(file);
    let published = Published::new(
        4321,
        "k",
        std::process::id(),
        SystemTime::now(),
        env!("CARGO_PKG_VERSION"),
    )
    .unwrap();
    gateway_platform::publish(&places.discovery_file, &published).unwrap();
    let_go(&places, &mut lock, None).await;
    assert!(lock.is_none());
    assert!(!places.discovery_file.exists());
    assert!(matches!(
        gateway_platform::take_instance_lock(&places.instance_lock).unwrap(),
        InstanceLock::Held(_)
    ));
}

#[tokio::test]
async fn s1_28_c1_2_letting_go_leaves_another_gateways_gateway_json() {
    let folder = Scratch::new("s1_28_let_go_other_file");
    let places = places_with_run_dir(&folder);
    let other = std::process::id().wrapping_add(1);
    let published = Published::new(
        4321,
        "k",
        other,
        SystemTime::now(),
        env!("CARGO_PKG_VERSION"),
    )
    .unwrap();
    gateway_platform::publish(&places.discovery_file, &published).unwrap();
    let mut lock = None;
    let_go(&places, &mut lock, None).await;
    assert!(places.discovery_file.exists());
}

fn running_job() -> Job {
    let job = Job::default();
    assert!(job.begin(Start {
        operation: Operation::Install,
        requested_backend: None,
        from_tag: None,
        automatic: true,
    }));
    job
}

#[tokio::test]
async fn s1_28_a_running_llama_cpp_job_is_waited_for_before_the_lock_goes() {
    // The proposed decision (16.24): a fresh Gateway's start-up repair
    // must not work on the llama.cpp folder while this one still installs
    // into it.
    let job = running_job();
    let waiting = llama_job_ended(&job, Duration::from_secs(30));
    tokio::pin!(waiting);
    let waited = tokio::time::timeout(Duration::from_millis(300), &mut waiting).await;
    assert!(waited.is_err(), "it did not wait for the job");
    job.succeed("b1", false, "done".to_owned());
    tokio::time::timeout(Duration::from_secs(5), waiting)
        .await
        .unwrap();
    // No job running: no wait.
    tokio::time::timeout(
        Duration::from_secs(1),
        llama_job_ended(&Job::default(), Duration::from_secs(30)),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn s1_28_the_wait_for_a_llama_cpp_job_has_its_limit() {
    assert_eq!(LLAMA_JOB_WAIT, Duration::from_mins(10));
    let job = running_job();
    let began = Instant::now();
    llama_job_ended(&job, Duration::from_millis(200)).await;
    let took = began.elapsed();
    assert!(took >= Duration::from_millis(200), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
}
