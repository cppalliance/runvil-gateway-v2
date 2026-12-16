use super::*;
use crate::llama::find as record;
use crate::llama::find::Record;
use crate::llama::find::Source;
use crate::llama::github::Release;
use crate::llama::scratch::Scratch;
use crate::llama::scratch::release_list;
use crate::llama::scratch::serving;
use crate::llama::scratch::serving_list;
use serde_json::json;
use std::time::Duration;
use std::time::Instant;
fn release(tag: &str) -> Release {
    serde_json::from_value(json!({"tag_name": tag})).unwrap()
}

/// The Gateway's own install of release `tag`, in `scratch`.
fn installed(scratch: &Scratch, manage: &mut Manage, tag: &str) {
    manage.folders.install = scratch.join("llama.cpp");
    std::fs::create_dir_all(&manage.folders.install).unwrap();
    let record = Record::new(gateway_llama::test_support::RecordFields {
        tag: tag.to_owned(),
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
    record::write(&manage.folders.install, &record).unwrap();
    manage.found(Some(Source::Own));
}

/// GitHub's release list holding `tags` (no build files), as one answer.
fn list(tags: &[&str]) -> Vec<u8> {
    let releases: Vec<_> = tags
        .iter()
        .map(|tag| json!({"tag_name": tag, "body": format!("change {tag}")}))
        .collect();
    let body = serde_json::Value::Array(releases).to_string();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

fn asked(installed: Option<&str>, latest: Option<&str>) -> Asked {
    Asked {
        force: false,
        installed_tag: installed.map(str::to_owned),
        latest_tag: latest.map(str::to_owned),
    }
}

fn summaries(notes: &Notes) -> Vec<&str> {
    notes
        .changes
        .iter()
        .map(|change| change.summary.as_str())
        .collect()
}

#[tokio::test]
async fn s13_28_the_defaults_when_not_own_or_without_a_record() {
    assert_eq!(
        serde_json::to_string(&Notes::default()).unwrap(),
        r#"{"matched":false,"installed_tag":null,"latest_tag":null,"changes":[],"total_changes":0,"truncated":false,"release_url":null,"error":null}"#
    );
    let manage = Manage::for_tests();
    assert!(manage.latest.keep(Ok(release("b9"))).is_ok());
    for source in [
        Some(Source::ConfigFile),
        Some(Source::Env),
        Some(Source::Path),
        None,
        // The Gateway's own, but no install record.
        Some(Source::Own),
    ] {
        manage.found(source);
        let notes = manage.release_notes(&asked(Some("b1"), Some("b2"))).await;
        assert_eq!(notes, Notes::default(), "{source:?}");
    }
}

#[tokio::test]
async fn s13_28_s13_29_the_changes_since_the_installed_release() {
    let scratch = Scratch::new("s13_28_the_changes_since_the_installed_release");
    let mut manage = Manage::for_tests();
    manage.environment.github_api = Some(serving(list(&["b9", "b8", "b7", "b6", "b5"])).await);
    installed(&scratch, &mut manage, "b6");
    assert!(manage.latest.keep(Ok(release("b8"))).is_ok());
    let notes = manage.release_notes(&Asked::default()).await;
    assert!(notes.matched, "{notes:?}");
    assert_eq!(notes.installed_tag.as_deref(), Some("b6"));
    assert_eq!(notes.latest_tag.as_deref(), Some("b8"));
    assert_eq!(summaries(&notes), ["change b8", "change b7"]);
    assert_eq!((notes.total_changes, notes.truncated), (2, false));
    assert_eq!(
        notes.release_url.as_deref(),
        Some("https://github.com/ggml-org/llama.cpp/releases/tag/b8")
    );
    assert_eq!(notes.error, None);
    // `force_refresh` does not refresh the latest release (S-13.23's,
    // kept): GitHub's list here has no build release to be the latest.
    let forced = Asked {
        force: true,
        ..Asked::default()
    };
    let notes = manage.release_notes(&forced).await;
    assert_eq!(notes.latest_tag.as_deref(), Some("b8"));
    // Both tags, the installed one right: the query's newest is used.
    let notes = manage.release_notes(&asked(Some("b6"), Some("b9"))).await;
    assert_eq!(notes.latest_tag.as_deref(), Some("b9"));
    assert_eq!(summaries(&notes), ["change b9", "change b8", "change b7"]);
    // The wrong installed tag, or only one tag: the query is not used.
    for query in [asked(Some("b5"), Some("b9")), asked(None, Some("b9"))] {
        let notes = manage.release_notes(&query).await;
        assert_eq!(notes.latest_tag.as_deref(), Some("b8"), "{query:?}");
    }
}

#[tokio::test]
async fn s13_28_stops_when_not_behind_or_when_the_latest_is_unknown() {
    let scratch = Scratch::new("s13_28_stops_when_not_behind");
    let mut manage = Manage::for_tests();
    installed(&scratch, &mut manage, "b8");
    for latest in ["b8", "b7"] {
        assert!(manage.latest.keep(Ok(release(latest))).is_ok());
        let notes = manage.release_notes(&Asked::default()).await;
        let wanted = Notes {
            installed_tag: Some("b8".to_owned()),
            latest_tag: Some(latest.to_owned()),
            ..Notes::default()
        };
        assert_eq!(notes, wanted);
    }
    assert!(manage.latest.keep(Err("down".to_owned())).is_err());
    let notes = manage.release_notes(&Asked::default()).await;
    let wanted = Notes {
        installed_tag: Some("b8".to_owned()),
        ..Notes::default()
    };
    assert_eq!(notes, wanted);
    // A newest tag that cannot be a GitHub page: no `release_url`; GitHub
    // out of reach: the notes are unavailable.
    let notes = manage.release_notes(&asked(Some("b8"), Some("b9/x"))).await;
    assert_eq!(notes.latest_tag.as_deref(), Some("b9/x"));
    assert_eq!(notes.release_url, None);
    assert!(!notes.matched);
    assert_eq!(notes.error, Some(UNAVAILABLE));
}

#[tokio::test]
async fn s13_28_the_read_stops_at_the_overall_limit() {
    let scratch = Scratch::new("s13_28_the_read_stops_at_the_overall_limit");
    // Connections are taken by the system but never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut manage = Manage::for_tests().with_update_limit(Duration::from_millis(300));
    manage.environment.github_api = Some(format!("http://{}", silent.local_addr().unwrap()));
    installed(&scratch, &mut manage, "b1");
    let started = Instant::now();
    let notes = manage.release_notes(&asked(Some("b1"), Some("b2"))).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!notes.matched);
    assert_eq!(notes.error, Some(UNAVAILABLE));
    assert_eq!(
        notes.release_url.as_deref(),
        Some("https://github.com/ggml-org/llama.cpp/releases/tag/b2")
    );
    drop(silent);
}

#[tokio::test]
async fn s13_28_s13_29_an_installed_release_not_reached_answers_what_was_read() {
    let scratch = Scratch::new("s13_28_an_installed_release_not_reached");
    let mut manage = Manage::for_tests();
    // 300 releases above the installed one: the pages read stop at 250.
    let (address, _) = serving_list(release_list(400, 99, 10)).await;
    manage.environment.github_api = Some(address);
    installed(&scratch, &mut manage, "b99");
    let notes = manage
        .release_notes(&asked(Some("b99"), Some("b400")))
        .await;
    assert!(!notes.matched);
    assert_eq!(notes.error, Some(UNAVAILABLE));
    assert_eq!(notes.changes.len(), 50);
    assert_eq!(notes.changes[0].summary, "change 400");
    assert_eq!((notes.total_changes, notes.truncated), (250, true));
    assert_eq!(notes.latest_tag.as_deref(), Some("b400"));
    assert_eq!(
        notes.release_url.as_deref(),
        Some("https://github.com/ggml-org/llama.cpp/releases/tag/b400")
    );
}
