use super::ALREADY_INSTALLED;
use super::Asked;
use super::InstallRequest;
use super::RUNNING;
use super::parse;
use crate::llama::find::Source;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use crate::llama::scratch::Scratch;
use axum::http::StatusCode;
use std::fs;
fn asked(replace: bool) -> Asked {
    Asked {
        backend: "auto".to_owned(),
        confirm_large: false,
        replace,
    }
}

#[test]
fn s13_42_the_body_is_checked_first_and_may_be_empty() {
    assert_eq!(parse(b"").unwrap(), asked(false));
    assert_eq!(parse(b"{}").unwrap(), asked(false));
    let all = parse(br#"{"backend": "cpu", "confirm_large": true, "replace": true}"#).unwrap();
    assert_eq!(
        all,
        Asked {
            backend: "cpu".to_owned(),
            confirm_large: true,
            replace: true,
        }
    );
    for wrong in [
        &br#"{"other": 1}"#[..],
        br#"{"confirm_large": "yes"}"#,
        br#"{"replace": null}"#,
        br#"{"backend": 5}"#,
        b"[]",
        b"{",
    ] {
        let error = parse(wrong).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.code(), "malformed_request");
    }
    // Another key comes before an unknown backend.
    let other = parse(br#"{"backend": "gpu", "other": 1}"#).unwrap_err();
    assert!(
        !other.object()["message"]
            .as_str()
            .unwrap()
            .contains("unknown llama.cpp backend"),
        "{:?}",
        other.object()
    );
    let unknown = parse(br#"{"backend": "gpu"}"#).unwrap_err();
    assert_eq!(
        unknown.object()["message"],
        "unknown llama.cpp backend \"gpu\"; choose one of auto, cpu, cuda, rocm, vulkan, metal"
    );
}

/// The refusal's code and message.
async fn code(manage: &Manage, replace: bool) -> (&'static str, serde_json::Value) {
    let error = manage.start_install(&asked(replace)).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);
    (error.code(), error.object()["message"].clone())
}

#[tokio::test]
async fn s13_42_refusals_in_order() {
    let scratch = Scratch::new("s13_42_refusals_in_order");
    let mut manage = Manage::for_tests();
    manage.folders.install = scratch.join("llama.cpp");
    fs::create_dir_all(&manage.folders.install).unwrap();
    fs::write(manage.folders.install.join("other.txt"), b"not ours").unwrap();
    let other = manage.job.clone();
    assert!(other.begin(Start {
        operation: Operation::Install,
        requested_backend: Some("auto"),
        from_tag: None,
        automatic: true,
    }));
    manage.found(Some(Source::Env));
    assert_eq!(code(&manage, false).await.0, "llama_update_unsupported");
    manage.found(Some(Source::ConfigFile));
    assert_eq!(
        code(&manage, false).await,
        (
            "llama_update_unsupported",
            "llama_server_path in gateway.toml names the llama-server to use; the Gateway only updates its own install".into()
        )
    );
    manage.found(Some(Source::Own));
    assert_eq!(
        code(&manage, false).await,
        ("llama_already_installed", ALREADY_INSTALLED.into())
    );
    manage.found(Some(Source::Path));
    assert_eq!(
        code(&manage, false).await,
        ("llama_update_running", RUNNING.into())
    );
    other.fail("failed", "a reason");
    manage.found(None);
    let (refusal, message) = code(&manage, false).await;
    assert_eq!(refusal, "llama_folder_not_empty");
    assert_eq!(
        message,
        format!(
            "{} holds files that are not the Gateway's own llama.cpp install; install again with replace to replace them",
            manage.folders.install.display()
        )
    );
    let job = manage.start_install(&asked(true)).await.unwrap();
    assert_eq!(job.state, JobState::Running);
    assert_eq!(job.operation, Some(Operation::Install));
    assert_eq!(job.requested_backend.as_deref(), Some("auto"));
    assert!(!job.automatic);
    // Nothing was changed in the folder yet.
    assert_eq!(
        fs::read(manage.folders.install.join("other.txt")).unwrap(),
        b"not ours"
    );
}

#[test]
fn s13_42_the_documented_example_is_a_body_the_route_takes() {
    let example = include_str!("examples/install_llama_cpp-request.json");
    let documented: InstallRequest = serde_json::from_str(example).unwrap();
    let asked = parse(example.as_bytes()).unwrap();
    assert_eq!(documented.backend.as_deref(), Some(asked.backend.as_str()));
    assert_eq!(documented.confirm_large, Some(asked.confirm_large));
    assert_eq!(documented.replace, Some(asked.replace));
}
