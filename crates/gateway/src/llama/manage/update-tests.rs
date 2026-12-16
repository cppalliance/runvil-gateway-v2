//! The update route (S-13.25): its body, its refusals in order, loads
//! during it (S-13.27), a failed update, and a request that goes away
//! while models are unloaded (S-13.34).

use super::Asked;
use super::FAILED;
use super::RUNNING;
use super::UpdateRequest;
use super::parse;
use crate::llama::find as record;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::github::Release;
use crate::llama::loads::Loads;
use crate::llama::manage::DROPPED;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use axum::http::StatusCode;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
fn asked(force: bool) -> Asked {
    Asked {
        backend: None,
        force,
        confirm_large: false,
    }
}

/// The record of an installed processor build `b6`.
fn record() -> Record {
    Record::new(gateway_llama::test_support::RecordFields {
        tag: "b6".to_owned(),
        backend: gateway_llama::Backend::Cpu,
        asset: "llama-b6-bin-win-cpu-x64.zip".to_owned(),
        sha256: "00".to_owned(),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: Some("cpu".to_owned()),
        backend_choice_unavailable: false,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

/// A Gateway with its own install in `scratch`, GitHub out of reach.
fn own(scratch: &Scratch) -> Manage {
    let mut manage = Manage::for_tests();
    manage.folders.install = scratch.join("llama.cpp");
    manage.folders.download = scratch.join("download");
    manage.folders.staging = scratch.join("staging");
    manage.folders.rollback = scratch.join("rollback");
    std::fs::create_dir_all(&manage.folders.install).unwrap();
    record::write(&manage.folders.install, &record()).unwrap();
    manage.found(Some(Source::Own));
    manage
}

/// Loads of `models`, sharing `manage`'s job.
fn loads(manage: &Manage, models: &Models) -> Loads {
    let library =
        Arc::new(crate::library::Library::new(PathBuf::new(), Vec::new(), models.clone()).unwrap());
    Loads::for_tests(models.clone(), library).with_job(manage.job.clone())
}

#[test]
fn s13_25_the_body_is_checked_first_and_may_be_empty() {
    assert_eq!(parse(b"").unwrap(), asked(false));
    assert_eq!(parse(b"{}").unwrap(), asked(false));
    assert_eq!(
        parse(br#"{"backend": "auto", "force": true, "confirm_large": true}"#).unwrap(),
        Asked {
            backend: Some("auto".to_owned()),
            force: true,
            confirm_large: true,
        }
    );
    for wrong in [
        &br#"{"replace": true}"#[..],
        br#"{"force": "yes"}"#,
        br#"{"confirm_large": null}"#,
        br#"{"backend": 5}"#,
        b"[]",
        b"{",
    ] {
        let error = parse(wrong).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.code(), "malformed_request");
        assert_eq!(error.object()["type"], "invalid_request_error");
    }
    // Another key comes before an unknown backend.
    let other = parse(br#"{"backend": "gpu", "other": 1}"#).unwrap_err();
    let message = other.object()["message"].as_str().unwrap().to_owned();
    assert!(!message.contains("unknown llama.cpp backend"), "{message}");
    let unknown = parse(br#"{"backend": "gpu"}"#).unwrap_err();
    assert!(
        unknown.object()["message"]
            .as_str()
            .unwrap()
            .starts_with("unknown llama.cpp backend \"gpu\""),
        "{:?}",
        unknown.object()
    );
    // The documented body is the one read.
    let documented: UpdateRequest =
        serde_json::from_str(include_str!("examples/update_llama_cpp-request.json")).unwrap();
    assert!(documented.backend.is_some() && documented.force.is_some());
    assert!(documented.confirm_large.is_some());
}

#[tokio::test]
async fn s13_25_s13_41_refusals_in_order() {
    let scratch = Scratch::new("s13_25_refusals_in_order");
    let manage = own(&scratch);
    let models = Models::new(["tiny".to_owned()], 0);
    let loads = loads(&manage, &models);
    // Not the Gateway's own install: S-13.22's reason.
    for source in [
        Some(Source::ConfigFile),
        Some(Source::Env),
        Some(Source::Path),
        None,
    ] {
        manage.found(source);
        let refused = manage.begin_update(&asked(true), &loads).await.unwrap_err();
        assert_eq!(refused.status(), StatusCode::CONFLICT);
        assert_eq!(refused.code(), "llama_update_unsupported");
        assert_eq!(
            refused.object()["message"],
            super::unsupported_reason(source).unwrap()
        );
    }
    manage.found(Some(Source::Own));
    // A job running, the automatic install's included (S-13.41).
    assert!(manage.job.begin(Start {
        operation: Operation::Install,
        requested_backend: Some("auto"),
        from_tag: None,
        automatic: true,
    }));
    let refused = manage.begin_update(&asked(true), &loads).await.unwrap_err();
    assert_eq!(refused.code(), "llama_update_running");
    assert_eq!(refused.object()["message"], RUNNING);
    manage
        .job
        .fail("The automatic llama.cpp install failed.", "no build");
    // Requests in progress, without force.
    let answering = models.request("tiny");
    let refused = manage
        .begin_update(&asked(false), &loads)
        .await
        .unwrap_err();
    assert_eq!(refused.status(), StatusCode::CONFLICT);
    assert_eq!(refused.code(), "model_busy");
    assert_eq!(
        refused.object()["message"],
        "1 request(s) are being answered; wait, or update with force (which cuts them off)"
    );
    assert_eq!(refused.object()["type"], "invalid_request_error");
    assert_eq!(manage.job.view().state, JobState::Error, "nothing started");
    // With force it starts: the job runs and loads are refused.
    let job = manage.begin_update(&asked(true), &loads).await.unwrap();
    drop(answering);
    assert_eq!(job.state, JobState::Running);
    assert_eq!(job.operation, Some(Operation::Update));
    assert_eq!(job.from_tag.as_deref(), Some("b6"));
    assert_eq!(job.requested_backend, None);
    assert!(loads.refused().is_err());
    assert!(manage.job.loads_refused());
}

#[test]
fn s13_25_s13_27_failed_update_keeps_build_and_allows_loads() {
    let scratch = Scratch::new("s13_25_failed_update_keeps_build");
    let manage = own(&scratch);
    let models = Models::new(["tiny".to_owned()], 0);
    let loads = loads(&manage, &models);
    let kept: Release = serde_json::from_value(serde_json::json!({"tag_name": "b7"})).unwrap();
    assert!(manage.latest.keep(Ok(kept)).is_ok());
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime
        .block_on(manage.begin_update(&asked(false), &loads))
        .unwrap();
    assert!(loads.refused().is_err());
    let mut found = None;
    manage.run_update(&asked(false), &Progress::new(), |program| {
        found = Some(program);
    });
    let job = manage.job.view();
    assert_eq!(job.state, JobState::Error, "{job:?}");
    assert_eq!(job.message.as_deref(), Some(FAILED));
    assert!(job.error.as_deref().is_some_and(|error| !error.is_empty()));
    assert!(job.finished_at.is_some());
    // The installed build is kept, not looked for again, and loads are
    // allowed again (S-13.27).
    assert_eq!(record::read(&manage.folders.install), Some(record()));
    assert!(found.is_none());
    assert!(loads.refused().is_ok());
    // The kept latest release was dropped (S-13.23).
    let asked_again = runtime.block_on(manage.latest.get(false, &manage.hold, || async {
        Err("asked GitHub".to_owned())
    }));
    assert_eq!(asked_again.unwrap_err(), "asked GitHub");
}

#[tokio::test]
async fn s13_34_an_update_whose_request_ends_while_unloading_ends_the_job() {
    let scratch = Scratch::new("s13_34_an_update_whose_request_ends");
    let manage = own(&scratch);
    let models = Models::new(["tiny".to_owned()], 0);
    let loads = loads(&manage, &models);
    // A load that never ends by itself: the unload waits for it.
    assert!(models.try_begin("tiny", State::Loading));
    let begun = tokio::time::timeout(
        Duration::from_millis(300),
        manage.begin_update(&asked(true), &loads),
    )
    .await;
    assert!(begun.is_err(), "still unloading");
    let job = manage.job.view();
    assert_eq!(job.state, JobState::Error, "{job:?}");
    assert_eq!(job.message.as_deref(), Some(DROPPED));
    assert_eq!(job.error.as_deref(), Some(DROPPED));
    assert!(job.finished_at.is_some());
    assert!(loads.refused().is_ok(), "loads are allowed again");
}
