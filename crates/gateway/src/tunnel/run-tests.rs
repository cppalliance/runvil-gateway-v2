//! `cloudflared` is stood in for by a batch file on Windows or a shell
//! script on Unix (no real tunnel ever runs in a test, REQUIREMENTS.md).

use super::args;
use super::start;
use crate::llama::scratch::Scratch;
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::time::Instant;

/// A stand-in at `folder` that records its arguments in `args.txt`, then
/// runs `body` (batch lines).
#[cfg(windows)]
fn stand_in(folder: &Path, body: &str) -> PathBuf {
    let program = folder.join("cloudflared.cmd");
    let record = folder.join("args.txt");
    std::fs::write(
        &program,
        format!(
            "@echo off\r\necho %* > \"{}\"\r\n{body}\r\n",
            record.display()
        ),
    )
    .unwrap();
    program
}

/// A stand-in at `folder` that records its arguments in `args.txt`, then
/// runs `body` (shell lines). Written atomically and made executable before
/// any spawn, so Linux never sees the script still open for writing.
#[cfg(unix)]
fn stand_in(folder: &Path, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;
    let program = folder.join("cloudflared");
    let record = folder.join("args.txt");
    let quoted = record.to_string_lossy().replace('\'', "'\\''");
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$*\" > '{quoted}'\n{body}\n");
    gateway_platform::atomic_save(&program, script.as_bytes()).unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    program
}

/// Waits up to 10 seconds for `process` to have ended.
fn ends(process: &super::Process) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if process.ended().is_some() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    false
}

#[test]
fn s3_21_it_runs_a_quick_tunnel_to_the_listener_only() {
    assert_eq!(
        args(4321),
        [
            "tunnel",
            "--no-autoupdate",
            "--url",
            "http://127.0.0.1:4321"
        ]
    );
}

#[tokio::test]
async fn s3_21_the_reported_address_is_taken_and_ending_it_stops_it() {
    let scratch = Scratch::new("tunnel_run_reports");
    let program = stand_in(
        scratch.path(),
        if cfg!(windows) {
            "echo INF starting 1>&2\r\necho INF ^|  https://calm-river.trycloudflare.com  ^| 1>&2\r\nping -n 60 127.0.0.1 >nul"
        } else {
            "echo 'INF starting' >&2\necho 'INF |  https://calm-river.trycloudflare.com  |' >&2\nsleep 60"
        },
    );
    let (process, address) = start(&program, 4321, Duration::from_secs(20))
        .await
        .unwrap();
    assert_eq!(address, "https://calm-river.trycloudflare.com");
    let given = std::fs::read_to_string(scratch.join("args.txt")).unwrap();
    assert_eq!(
        given.trim(),
        "tunnel --no-autoupdate --url http://127.0.0.1:4321"
    );
    assert_eq!(process.ended(), None);
    process.end();
    assert!(ends(&process));
    drop(process);
}

#[tokio::test]
async fn s3_21_no_address_within_the_limit_ends_it_with_the_reason() {
    let scratch = Scratch::new("tunnel_run_silent");
    let program = stand_in(
        scratch.path(),
        if cfg!(windows) {
            "echo INF starting\r\nping -n 60 127.0.0.1 >nul"
        } else {
            "echo 'INF starting'\nsleep 60"
        },
    );
    let began = Instant::now();
    let why = start(&program, 4321, Duration::from_millis(1500))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "cloudflared did not report the public address within 1.5 seconds"
    );
    assert!(began.elapsed() < Duration::from_secs(10));
}

#[tokio::test]
async fn s3_21_ending_before_the_address_is_the_reason() {
    let scratch = Scratch::new("tunnel_run_ends");
    let program = stand_in(
        scratch.path(),
        if cfg!(windows) {
            "echo ERR failed to connect 1>&2\r\nexit /b 3"
        } else {
            "echo 'ERR failed to connect' >&2\nexit 3"
        },
    );
    let why = start(&program, 4321, Duration::from_secs(20))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "cloudflared ended without reporting the public address"
    );
}

#[tokio::test]
async fn s3_21_a_program_that_cannot_start_is_the_reason() {
    let scratch = Scratch::new("tunnel_run_missing");
    let why = start(&scratch.join("missing.exe"), 4321, Duration::from_secs(5))
        .await
        .unwrap_err();
    assert!(why.starts_with("cloudflared cannot be started: "), "{why}");
}

#[tokio::test]
async fn s3_21_ending_it_while_it_starts_ends_the_wait_at_once() {
    let scratch = Scratch::new("tunnel_run_ended_while_starting");
    let program = stand_in(
        scratch.path(),
        if cfg!(windows) {
            "echo INF starting\r\nping -n 60 127.0.0.1 >nul"
        } else {
            "echo 'INF starting'\nsleep 60"
        },
    );
    let (process, lines) = super::spawn(&program, 4321).unwrap();
    let process = std::sync::Arc::new(process);
    let ender = std::sync::Arc::clone(&process);
    let began = Instant::now();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(300)).await;
        // Ending never waits for it to be gone.
        let asked = Instant::now();
        ender.end();
        assert!(asked.elapsed() < Duration::from_millis(500));
    });
    let why = super::address(lines, Duration::from_secs(30))
        .await
        .unwrap_err();
    assert_eq!(
        why,
        "cloudflared ended without reporting the public address"
    );
    assert!(
        began.elapsed() < Duration::from_secs(10),
        "{:?}",
        began.elapsed()
    );
    assert!(ends(&process));
}

#[tokio::test]
async fn bounded_line_queue_drops_overflow_and_still_captures_address() {
    let (sink, mut lines) = super::Lines::channel(2);
    let mut warned = false;
    assert!(super::push_line(&sink, "one".to_owned(), &mut warned));
    assert!(super::push_line(&sink, "two".to_owned(), &mut warned));
    assert!(!warned);
    assert!(super::push_line(
        &sink,
        "INF | https://burst-url.trycloudflare.com |".to_owned(),
        &mut warned
    ));
    assert!(warned);
    assert_eq!(lines.rx.try_recv().unwrap(), "one");
    assert_eq!(lines.rx.try_recv().unwrap(), "two");
    assert!(lines.rx.try_recv().is_err());

    let extracted = super::address(lines, Duration::from_secs(1)).await.unwrap();
    assert_eq!(extracted, "https://burst-url.trycloudflare.com");

    // Once address() finishes and its drain task sees all senders dropped,
    // verify closed-channel detection on a fresh channel.
    let (sink2, lines2) = super::Lines::channel(1);
    drop(lines2);
    assert!(!super::push_line(
        &sink2,
        "after-close".to_owned(),
        &mut warned
    ));
}
