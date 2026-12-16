//! The switch route (S-13.32): its body, its steps in order, the rate-limit
//! hold (S-13.9) and a request that goes away before the switch starts
//! (S-13.34).

use super::Asked;
use super::CONFIG_FILE;
use super::ENV;
use super::NOT_MANAGED;
use super::RELEASE_UNAVAILABLE;
use super::RUNNING;
use super::SwitchRequest;
use super::parse;
use crate::llama::find as record;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::github::Release;
use crate::llama::manage::DROPPED;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::scratch::Scratch;
use axum::http::StatusCode;
use gateway_platform::GitHubAsset as Asset;
use std::net::TcpListener;
use std::time::Duration;
fn asked(backend: &str) -> Asked {
    Asked {
        backend: backend.to_owned(),
        confirm_large: false,
    }
}

/// A release with Windows, Linux and macOS processor builds.
fn release() -> Release {
    let names = [
        "llama-b7-bin-win-cpu-x64.zip",
        "llama-b7-bin-ubuntu-x64.zip",
        "llama-b7-bin-macos-arm64.zip",
        "llama-b7-bin-macos-x64.zip",
    ];
    Release {
        tag_name: "b7".to_owned(),
        draft: false,
        published_at: None,
        assets: names
            .iter()
            .map(|name| Asset {
                name: (*name).to_owned(),
                size: 10,
                digest: None,
                browser_download_url: format!("https://example.invalid/{name}"),
            })
            .collect(),
    }
}

/// An installed `b6` build of `backend`, remembering `choice`.
fn record(backend: &str, choice: &str) -> Record {
    Record::new(gateway_llama::test_support::RecordFields {
        tag: "b6".to_owned(),
        backend: gateway_llama::Backend::parse(backend).unwrap(),
        asset: format!("llama-b6-bin-win-{backend}-x64.zip"),
        sha256: "00".to_owned(),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: Some(choice.to_owned()),
        backend_choice_unavailable: false,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

/// A Gateway with its own install `installed` in `scratch`, GitHub at a
/// port nobody listens on.
fn own(scratch: &Scratch, installed: &Record) -> Manage {
    let mut manage = Manage::for_tests();
    manage.folders.install = scratch.join("llama.cpp");
    std::fs::create_dir_all(&manage.folders.install).unwrap();
    record::write(&manage.folders.install, installed).unwrap();
    manage.found(Some(Source::Own));
    manage
}

#[test]
fn s13_32_the_body_is_checked_with_param() {
    assert_eq!(parse(br#"{"backend": "cpu"}"#).unwrap(), asked("cpu"));
    assert_eq!(
        parse(br#"{"backend": "auto", "confirm_large": true, "other": 1}"#).unwrap(),
        Asked {
            backend: "auto".to_owned(),
            confirm_large: true,
        }
    );
    assert_eq!(
        parse(br#"{"backend": "vulkan", "confirm_large": null}"#).unwrap(),
        asked("vulkan")
    );
    let check = |body: &[u8], message: &str, param: Option<&str>| {
        let error = parse(body).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        let object = error.object();
        assert_eq!(object["code"], "malformed_request", "{object}");
        assert_eq!(object["type"], "invalid_request_error", "{object}");
        let text = object["message"].as_str().unwrap();
        assert!(text.starts_with(message), "{text}");
        assert_eq!(
            object.get("param").and_then(|p| p.as_str()),
            param,
            "{object}"
        );
    };
    for not_an_object in [&b""[..], b"{", b"[]", br#""cpu""#] {
        check(not_an_object, "Invalid JSON in request body: ", None);
    }
    check(b"{}", "backend: required field is missing", Some("backend"));
    // `backend` comes before `confirm_large`.
    check(
        br#"{"confirm_large": "yes"}"#,
        "backend: required field is missing",
        Some("backend"),
    );
    for other in [
        &br#"{"backend": "metal"}"#[..],
        br#"{"backend": "CPU"}"#,
        br#"{"backend": 5}"#,
        br#"{"backend": null}"#,
    ] {
        check(
            other,
            "backend: must be one of auto, cpu, cuda, rocm, vulkan",
            Some("backend"),
        );
    }
    check(
        br#"{"backend": "cpu", "confirm_large": 1}"#,
        "confirm_large: must be true or false",
        Some("confirm_large"),
    );
    // The documented body is the one read.
    let documented: SwitchRequest =
        serde_json::from_str(include_str!("examples/switch_llama_backend-request.json")).unwrap();
    assert_eq!(documented.backend, "cpu");
    assert_eq!(documented.confirm_large, Some(false));
}

#[tokio::test]
async fn s13_32_s13_41_steps_and_reasons_in_order() {
    let scratch = Scratch::new("s13_32_steps_and_reasons_in_order");
    let manage = own(&scratch, &record("cpu", "cpu"));
    // (1) A job running, the automatic install's included (S-13.41): not
    // started, the job unchanged.
    assert!(manage.job.begin(Start {
        operation: Operation::Install,
        requested_backend: Some("auto"),
        from_tag: None,
        automatic: true,
    }));
    let before = manage.job.view();
    let answer = manage.start_switch(&asked("cpu")).await;
    assert!(!answer.started);
    assert_eq!(answer.reason, Some("llama_switch_running"));
    assert_eq!(answer.message.as_deref(), Some(RUNNING));
    assert_eq!(answer.job, before);
    manage.job.fail("The install failed.", "no build");
    // (2) and (3): the job is taken, then ended by the source's refusal.
    for (source, reason, message) in [
        (
            Some(Source::ConfigFile),
            "llama_path_configured",
            CONFIG_FILE,
        ),
        (Some(Source::Env), "llama_path_configured", ENV),
        (Some(Source::Path), "llama_not_managed", NOT_MANAGED),
        (None, "llama_not_managed", NOT_MANAGED),
    ] {
        manage.found(source);
        let answer = manage.start_switch(&asked("vulkan")).await;
        assert!(!answer.started, "{source:?}");
        assert_eq!(answer.reason, Some(reason));
        assert_eq!(answer.message.as_deref(), Some(message));
        let job = answer.job;
        assert_eq!(job.state, JobState::Error, "{job:?}");
        assert_eq!(job.operation, Some(Operation::Switch));
        assert_eq!(job.requested_backend.as_deref(), Some("vulkan"));
        assert_eq!(job.message.as_deref(), Some(message));
        assert_eq!(job.error.as_deref(), Some(message));
        assert!(job.started_at.is_some() && job.finished_at.is_some());
    }
    // (4) The latest release cannot be looked up.
    manage.found(Some(Source::Own));
    let answer = manage.start_switch(&asked("cpu")).await;
    assert_eq!(answer.reason, Some("llama_release_unavailable"));
    assert_eq!(answer.message.as_deref(), Some(RELEASE_UNAVAILABLE));
    assert_eq!(answer.job.state, JobState::Error);
}

#[tokio::test]
async fn s13_32_s13_9_during_a_hold_the_kept_release_is_used_for_the_build_steps() {
    let scratch = Scratch::new("s13_32_s13_9_during_a_hold");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut manage = own(&scratch, &record("cpu", "cpu"));
    manage.environment.github_api = Some(format!("http://{}", listener.local_addr().unwrap()));
    assert!(manage.latest.keep(Ok(release())).is_ok());
    manage.hold.start(Duration::from_secs(60));
    // (5) No build for the backend asked for.
    let answer = manage.start_switch(&asked("rocm")).await;
    assert_eq!(answer.reason, Some("llama_backend_unavailable"));
    assert_eq!(
        answer.message.as_deref(),
        Some("No rocm llama.cpp build is available for this machine.")
    );
    assert_eq!(answer.job.state, JobState::Error);
    // (6) Already set to it: the job ends as a success.
    let answer = manage.start_switch(&asked("cpu")).await;
    assert!(!answer.started);
    assert_eq!(answer.reason, Some("llama_backend_selected"));
    assert_eq!(
        answer.message.as_deref(),
        Some("llama.cpp is already set to cpu.")
    );
    let job = answer.job;
    assert_eq!(job.state, JobState::Success, "{job:?}");
    assert_eq!(job.progress, Some(1.0));
    assert!(job.finished_at.is_some());
    // (7) Another choice for the same build: started.
    record::write(&manage.folders.install, &record("cpu", "auto")).unwrap();
    let answer = manage.start_switch(&asked("cpu")).await;
    assert!(answer.started, "{answer:?}");
    assert_eq!(answer.reason, None);
    assert_eq!(answer.message, None);
    let job = answer.job;
    assert_eq!(job.state, JobState::Running);
    assert_eq!(
        job.message.as_deref(),
        Some("Installing the cpu llama.cpp build...")
    );
    assert_eq!(job.from_tag.as_deref(), Some("b6"));
    // GitHub was never asked, since the hold was on (S-13.9).
    assert!(listener.accept().is_err());
}

#[tokio::test]
async fn s13_34_a_switch_whose_request_ends_before_it_starts_ends_the_job() {
    let scratch = Scratch::new("s13_34_a_switch_whose_request_ends");
    // A GitHub that takes the connection and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut manage = own(&scratch, &record("cpu", "cpu"));
    manage.environment.github_api = Some(format!("http://{}", listener.local_addr().unwrap()));
    let started = tokio::time::timeout(
        Duration::from_millis(300),
        manage.start_switch(&asked("cpu")),
    )
    .await;
    assert!(started.is_err(), "still looking up the release");
    let job = manage.job.view();
    assert_eq!(job.state, JobState::Error, "{job:?}");
    assert_eq!(job.message.as_deref(), Some(DROPPED));
    assert_eq!(job.error.as_deref(), Some(DROPPED));
    assert!(job.finished_at.is_some());
    drop(listener);
}

/// A slow hardware look past the overall limit does not replace a good
/// kept latest release with a failure: only a lookup that ran late is kept
/// as one. A stand-in `nvidia-smi` that
/// never ends.
#[cfg(windows)]
#[tokio::test]
async fn s13_32_s13_23_a_slow_hardware_look_keeps_the_kept_release() {
    let scratch = Scratch::new("s13_32_s13_23_a_slow_hardware_look");
    let program = scratch.join("nvidia-smi.cmd");
    std::fs::write(&program, "@echo off\r\n:loop\r\ngoto loop\r\n").unwrap();
    let mut manage =
        own(&scratch, &record("cpu", "auto")).with_update_limit(Duration::from_millis(300));
    manage.environment.tools.set_nvidia_smi(program);
    assert!(manage.latest.keep(Ok(release())).is_ok());
    // During a hold the forced lookup uses the kept release at once.
    manage.hold.start(Duration::from_secs(60));
    let answer = manage.start_switch(&asked("cpu")).await;
    assert_eq!(
        answer.reason,
        Some("llama_release_unavailable"),
        "{answer:?}"
    );
    let kept = manage
        .latest
        .get(false, &manage.hold, || async {
            Err("asked GitHub".to_owned())
        })
        .await;
    assert_eq!(kept.unwrap().tag_name, "b7");
    // Let the stand-in reach its own 10 s limit before its folder goes.
    let tools = manage.environment.tools.clone();
    tokio::task::spawn_blocking(move || tools.probe_once())
        .await
        .unwrap();
}
