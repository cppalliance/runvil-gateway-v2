//! The switch in the background (S-13.33): a failure before any model is
//! stopped, the record rewritten for the build already installed, and the
//! job's words.

use super::Asked;
use super::failed;
use super::not_stopped;
use super::now_running;
use super::rechosen;
use crate::llama::find as record;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::loads::Loads;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use std::path::PathBuf;
use std::sync::Arc;
fn installed() -> Record {
    Record::new(gateway_llama::test_support::RecordFields {
        tag: "b6".to_owned(),
        backend: gateway_llama::Backend::Cpu,
        asset: "llama-b6-bin-win-cpu-x64.zip".to_owned(),
        sha256: "00".to_owned(),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: Some("vulkan".to_owned()),
        backend_choice_unavailable: true,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

#[test]
fn s13_33_the_jobs_words() {
    assert_eq!(
        not_stopped("cpu"),
        "Could not switch llama.cpp to cpu; no model was stopped."
    );
    assert_eq!(failed("auto"), "Could not switch llama.cpp to auto.");
    assert_eq!(
        now_running("vulkan", false),
        "llama.cpp is now running on vulkan."
    );
    assert_eq!(
        now_running("cpu", true),
        "llama.cpp is now running on cpu. Reload your model to use it."
    );
}

#[test]
fn s13_33_s13_19_same_build_rewrites_only_the_choice() {
    let record = installed();
    let rewritten = rechosen(&record, "cpu");
    assert_eq!(rewritten.backend_choice.as_deref(), Some("cpu"));
    assert!(!rewritten.backend_choice_unavailable);
    let mut back = rewritten;
    back.backend_choice.clone_from(&record.backend_choice);
    back.backend_choice_unavailable = true;
    assert_eq!(back, record);
}

#[test]
fn s13_33_failure_before_stopping_models_says_no_model_stopped() {
    let scratch = Scratch::new("s13_33_failure_before_stopping_models");
    let mut manage = Manage::for_tests();
    manage.folders.install = scratch.join("llama.cpp");
    std::fs::create_dir_all(&manage.folders.install).unwrap();
    record::write(&manage.folders.install, &installed()).unwrap();
    manage.found(Some(Source::Own));
    let models = Models::new(["tiny".to_owned()], 0);
    let library =
        Arc::new(crate::library::Library::new(PathBuf::new(), Vec::new(), models.clone()).unwrap());
    let loads = Loads::for_tests(models.clone(), library).with_job(manage.job.clone());
    assert!(models.try_begin("tiny", State::Loading));
    assert!(manage.job.begin(Start {
        operation: Operation::Switch,
        requested_backend: Some("vulkan"),
        from_tag: Some("b6"),
        automatic: false,
    }));
    let asked = Asked {
        backend: "vulkan".to_owned(),
        confirm_large: false,
    };
    // GitHub is out of reach: the installed release cannot be read.
    manage.run_switch(&asked, &loads, &Progress::new(), |_| {
        panic!("not looked for again")
    });
    let job = manage.job.view();
    assert_eq!(job.state, JobState::Error, "{job:?}");
    assert_eq!(job.message.as_deref(), Some(not_stopped("vulkan").as_str()));
    assert!(job.error.as_deref().is_some_and(|error| !error.is_empty()));
    assert_eq!(job.reload_required, Some(false));
    assert!(job.finished_at.is_some());
    // No model was stopped, loads were never refused, and the build stays.
    assert_eq!(
        models.state("tiny").map(|(state, _)| state),
        Some(State::Loading)
    );
    assert!(!models.is_cancelled("tiny"));
    assert!(loads.refused().is_ok());
    assert_eq!(record::read(&manage.folders.install), Some(installed()));
}
