//! `Manage::builds()` itself (S-13.31): the source and its reason, the
//! options for each source, the rate-limit hold and the overall limit.

use super::Manage;
use super::unsupported_reason;
use crate::llama::find as record;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::github::Release;
use crate::llama::scratch::Scratch;
use gateway_platform::GitHubAsset as Asset;
use std::net::TcpListener;
use std::time::Duration;
use std::time::Instant;
/// A release with Windows, Linux and macOS processor builds.
fn release() -> Release {
    let names = [
        "llama-b7-bin-win-cpu-x64.zip",
        "llama-b7-bin-ubuntu-x64.zip",
        "llama-b7-bin-macos-arm64.zip",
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

/// A Gateway whose kept latest release is [`release`].
fn with_release() -> Manage {
    let manage = Manage::for_tests();
    assert!(manage.latest.keep(Ok(release())).is_ok());
    manage
}

#[tokio::test]
async fn s13_31_s13_22_reason_for_config_file_env_and_path_sources() {
    let manage = with_release();
    for (source, name) in [
        (Some(Source::ConfigFile), "config_file"),
        (Some(Source::Env), "env"),
        (Some(Source::Path), "path"),
        (None, "none"),
    ] {
        manage.found(source);
        let builds = manage.builds().await;
        assert!(!builds.supported, "{name}");
        assert_eq!(builds.source, name);
        assert_eq!(builds.reason, unsupported_reason(source), "{name}");
        assert!(builds.reason.is_some(), "{name}");
        assert_eq!(builds.installed_tag, None, "{name}");
    }
}

#[tokio::test]
async fn s13_31_options_are_listed_with_no_program_or_one_found_on_path() {
    // OVERNIGHT-DECISIONS.md 192: the Install button offers a choice.
    let manage = with_release();
    for source in [Some(Source::Path), None] {
        manage.found(source);
        let builds = manage.builds().await;
        let backends: Vec<_> = builds.options.iter().map(|option| option.backend).collect();
        assert_eq!(
            backends,
            ["cpu", "cuda", "rocm", "vulkan", "metal"],
            "{source:?}"
        );
        assert!(
            builds
                .options
                .iter()
                .all(|option| option.release_tag == "b7")
        );
        assert_eq!(builds.error, None);
    }
    // A program named by the settings or the environment: none.
    manage.found(Some(Source::Env));
    assert!(manage.builds().await.options.is_empty());
}

#[tokio::test]
async fn s13_31_the_gateways_own_install_and_its_options() {
    let scratch = Scratch::new("s13_31_the_gateways_own_install_and_its_options");
    let mut manage = with_release();
    manage.folders.install = scratch.join("llama.cpp");
    std::fs::create_dir_all(&manage.folders.install).unwrap();
    let installed = Record::new(gateway_llama::test_support::RecordFields {
        tag: "b6".to_owned(),
        backend: gateway_llama::Backend::Cpu,
        asset: "a.zip".to_owned(),
        sha256: "00".to_owned(),
        size_bytes: 1,
        binary: "llama-server.exe".to_owned(),
        installed_at: "2026-11-18T08:28:45Z".to_owned(),
        backend_choice: Some("cpu".to_owned()),
        backend_choice_unavailable: false,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap();
    record::write(&manage.folders.install, &installed).unwrap();
    manage.found(Some(Source::Own));
    let builds = manage.builds().await;
    assert!(builds.supported);
    assert_eq!(builds.reason, None);
    assert_eq!(builds.source, "own");
    assert_eq!(builds.installed_tag.as_deref(), Some("b6"));
    assert_eq!(builds.backend.as_deref(), Some("cpu"));
    assert_eq!(builds.backend_choice, "cpu");
    assert!(builds.backend_choice_applied);
    assert_eq!(builds.options.len(), 5);
    assert_eq!(builds.error, None);
}

#[tokio::test]
async fn s13_31_s13_9_never_asks_github_during_a_rate_limit_hold() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut manage = Manage::for_tests();
    manage.environment.github_api = Some(format!("http://{}", listener.local_addr().unwrap()));
    manage.found(Some(Source::Own));
    manage.hold.start(Duration::from_secs(60));
    let builds = manage.builds().await;
    let error = builds.error.unwrap();
    assert!(error.contains("rate limit"), "{error}");
    assert!(builds.options.is_empty());
    // Nobody connected.
    assert!(listener.accept().is_err());
}

#[tokio::test]
async fn s13_31_gives_up_after_the_overall_limit() {
    // A GitHub that takes the connection and never answers.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let mut manage = Manage::for_tests().with_update_limit(Duration::from_millis(300));
    manage.environment.github_api = Some(format!("http://{}", listener.local_addr().unwrap()));
    manage.found(Some(Source::Own));
    let started = Instant::now();
    let builds = manage.builds().await;
    assert!(started.elapsed() < Duration::from_secs(5));
    let error = builds.error.unwrap();
    assert!(error.contains("no answer within"), "{error}");
    assert!(builds.options.is_empty());
    drop(listener);
}

/// The hardware look counts toward the 30 seconds (OVERNIGHT-DECISIONS.md
/// 193): a stand-in `nvidia-smi` that never ends.
#[cfg(windows)]
#[tokio::test]
async fn s13_31_the_hardware_look_is_inside_the_overall_limit() {
    let scratch = Scratch::new("s13_31_the_hardware_look_is_inside_the_overall_limit");
    let program = scratch.join("nvidia-smi.cmd");
    std::fs::write(&program, "@echo off\r\n:loop\r\ngoto loop\r\n").unwrap();
    let mut manage = with_release().with_update_limit(Duration::from_millis(300));
    manage.environment.tools.set_nvidia_smi(program);
    manage.found(Some(Source::Path));
    let started = Instant::now();
    let builds = manage.builds().await;
    assert!(started.elapsed() < Duration::from_secs(5), "{builds:?}");
    let error = builds.error.unwrap();
    assert!(error.contains("no answer within"), "{error}");
    // Let the stand-in reach its own 10 s limit before its folder goes.
    let tools = manage.environment.tools.clone();
    tokio::task::spawn_blocking(move || tools.probe_once())
        .await
        .unwrap();
}
