//! The tunnel's own bookkeeping across starts and stops (S-3.21, S-1.24):
//! a start that a stop overtook never touches a newer start, and a
//! deliberate stop leaves the state `off`.

use super::State;
use super::Tunnel;
use crate::llama::scratch::Scratch;
use std::path::PathBuf;
use std::time::Duration;
use std::time::Instant;
/// A tunnel keeping its program in `scratch`.
fn tunnel(scratch: &Scratch) -> std::sync::Arc<Tunnel> {
    std::sync::Arc::new(Tunnel::new(scratch.join("cloudflared"), None))
}

/// A stand-in `cloudflared` that stays running until it is ended.
fn sleeping_program(scratch: &Scratch) -> PathBuf {
    let program = scratch.join(if cfg!(windows) {
        "cloudflared.cmd"
    } else {
        "cloudflared"
    });
    #[cfg(windows)]
    std::fs::write(&program, "@echo off\r\nping -n 60 127.0.0.1 >nul\r\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        gateway_platform::atomic_save(&program, b"#!/bin/sh\nsleep 60\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    program
}

#[tokio::test]
async fn s3_21_an_overtaken_start_never_lets_go_of_a_newer_start_s_process() {
    let scratch = Scratch::new("tunnel_overtaken_start");
    let program = sleeping_program(&scratch);
    let tunnel = tunnel(&scratch);
    let old = tunnel.begin().unwrap();
    tunnel.stop();
    let new = tunnel.begin().unwrap();
    let (process, _lines) = super::run::spawn(&program, 4321).unwrap();
    let process = std::sync::Arc::new(process);
    assert!(tunnel.register(new, &process));
    // The old start ends late: not the current one, and it keeps nothing.
    assert!(!tunnel.finish(old));
    // A stop during the new start still ends its process at once.
    let stopped = Instant::now();
    tunnel.stop();
    let deadline = Instant::now() + Duration::from_secs(10);
    while process.ended().is_none() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        process.ended().is_some(),
        "the new start's process still runs"
    );
    assert!(stopped.elapsed() < Duration::from_secs(10));
}

#[test]
fn s3_21_a_stop_during_the_start_up_start_leaves_it_off() {
    let scratch = Scratch::new("tunnel_stop_during_launch");
    let tunnel = tunnel(&scratch);
    // Stopped (turned off at apply, or the Gateway stopping) while it
    // started: off, with no error.
    let generation = tunnel.begin().unwrap();
    tunnel.stop();
    tunnel.failed_at_launch(
        generation,
        "the public address was turned off while it started".to_owned(),
    );
    let report = tunnel.report();
    assert_eq!(report.state, State::Off);
    assert_eq!(report.error, None);
    // A start that failed by itself: failed, with the reason.
    let generation = tunnel.begin().unwrap();
    assert!(tunnel.finish(generation));
    tunnel.lock().report.state = State::Off;
    tunnel.failed_at_launch(generation, "cloudflared exited".to_owned());
    let report = tunnel.report();
    assert_eq!(report.state, State::Failed);
    assert_eq!(report.error.as_deref(), Some("cloudflared exited"));
}

#[tokio::test]
async fn s3_21_on_in_the_file_a_start_is_tried_at_launch() {
    let scratch = Scratch::new("s3_21_tunnel_tried_at_launch");
    // Nothing answers GitHub's address: the download fails.
    let tunnel = std::sync::Arc::new(Tunnel::new(
        scratch.join("cloudflared"),
        Some("http://127.0.0.1:9".to_owned()),
    ));
    let state = std::sync::Arc::new(crate::http::tests::gate(false));
    tunnel.launch(state.public_router_factory(), true);
    let deadline = Instant::now() + Duration::from_secs(60);
    while tunnel.report().state != State::Failed && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let report = tunnel.report();
    assert_eq!(report.state, State::Failed, "{report:?}");
    assert_eq!(report.address, None);
    assert!(report.error.is_some(), "{report:?}");
    assert!(!tunnel.is_up());
}
