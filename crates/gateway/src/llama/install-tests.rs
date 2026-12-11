use super::Plan;
use super::Request;
use super::downloading_text;
use super::install;
use super::megabytes;
use super::percent;
use super::phase_text;
use crate::llama::find::Platform;
use crate::llama::find::RECORD_FILE;
use crate::llama::github::GitHub;
use crate::llama::place::Folders;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use crate::system::hardware::Hardware;
use std::fs;
use std::path::Path;
use std::time::Duration;
const RECORD: &str = r#"{"tag":"b1","backend":"vulkan","asset":"a.zip","sha256":"00","size_bytes":1,"binary":"llama-server.exe","installed_at":"2026-11-18T08:00:00Z"}"#;

/// Runs an install of the latest release into `folders` with GitHub out of
/// reach.
async fn install_into(folders: &Folders) -> Result<std::path::PathBuf, String> {
    let github = GitHub::new(Some("http://127.0.0.1:0"), None).unwrap();
    let progress = Progress::new();
    let hardware = Hardware::default();
    let plan = Plan {
        github: &github,
        folders,
        request: Request {
            tag: None,
            backend: Some("auto"),
            large_allowed: false,
            confirm_with: "confirm_large",
            job: None,
            hold: None,
        },
        hardware: &hardware,
        platform: Platform::this(),
        progress: &progress,
        version_limit: Duration::from_secs(5),
    };
    install(&plan).await
}

fn folders(root: &Path, install: &Path) -> Folders {
    Folders {
        install: install.to_path_buf(),
        download: root.join("llama.cpp.download"),
        staging: root.join("llama.cpp.staging"),
        rollback: root.join("llama.cpp.rollback"),
    }
}

#[tokio::test]
async fn s13_15_the_repair_runs_before_every_install() {
    let dir = Scratch::new("repair-first");
    let folders = folders(dir.path(), &dir.join("llama.cpp"));
    fs::create_dir(&folders.rollback).unwrap();
    fs::write(folders.rollback.join(RECORD_FILE), RECORD).unwrap();
    let error = install_into(&folders).await.unwrap_err();
    assert!(error.starts_with("cannot reach GitHub"), "{error}");
    assert!(folders.install.join(RECORD_FILE).is_file());
    assert!(!folders.rollback.exists());
}

#[tokio::test]
async fn s13_15_an_install_stops_when_the_repair_fails_and_keeps_the_rollback() {
    let dir = Scratch::new("repair-fails");
    // The install folder's parent is missing, so the rename back fails.
    let folders = folders(dir.path(), &dir.join("missing").join("llama.cpp"));
    fs::create_dir(&folders.rollback).unwrap();
    fs::write(folders.rollback.join(RECORD_FILE), RECORD).unwrap();
    let error = install_into(&folders).await.unwrap_err();
    assert!(error.contains("could not be put back"), "{error}");
    assert!(folders.rollback.join(RECORD_FILE).is_file());
}

#[tokio::test]
async fn s13_16_a_failure_before_downloading_leaves_the_working_folders_alone() {
    // OVERNIGHT-DECISIONS.md 182: GitHub out of reach is a failure before
    // this run downloads anything, so another install's download and
    // staging folders are left as they are.
    let dir = Scratch::new("refusal-keeps-folders");
    let folders = folders(dir.path(), &dir.join("llama.cpp"));
    for folder in [&folders.download, &folders.staging] {
        fs::create_dir(folder).unwrap();
        fs::write(folder.join("marker"), "another install's").unwrap();
    }
    let error = install_into(&folders).await.unwrap_err();
    assert!(error.starts_with("cannot reach GitHub"), "{error}");
    assert!(folders.download.join("marker").is_file());
    assert!(folders.staging.join("marker").is_file());
}

#[test]
fn s13_41_progress_texts_and_numbers() {
    assert_eq!(
        downloading_text("b12503", "vulkan", 42),
        "Installing llama.cpp b12503 (vulkan build): 42%"
    );
    assert_eq!(
        phase_text("b12503", "unpacking"),
        "Installing llama.cpp b12503: unpacking"
    );
    assert_eq!(percent(0, 0), 0);
    assert_eq!(percent(1, 3), 33);
    assert_eq!(percent(5, 3), 100);
    assert_eq!(percent(u64::MAX, u64::MAX), 100);
    assert_eq!(megabytes(38_603_975), "38.6");
    assert_eq!(megabytes(0), "0.0");
    assert_eq!(megabytes(999_999), "1.0");
}

/// S-13.9 and OVERNIGHT-DECISIONS.md 187: a rate limit to an install's own
/// lookup starts the running Gateway's hold.
#[tokio::test]
async fn s13_9_a_rate_limit_to_an_install_lookup_starts_the_hold() {
    let answer =
        b"HTTP/1.1 429 Too Many Requests\r\nRetry-After: 120\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            .to_vec();
    let address = crate::llama::scratch::serving(answer).await;
    let environment = crate::llama::Environment {
        github_api: Some(address),
        ..crate::llama::Environment::default()
    };
    let hold = crate::llama::manage::Hold::default();
    let request = Request {
        hold: Some(&hold),
        ..Request::default()
    };
    let github = super::github(&environment, &request).unwrap();
    assert!(github.latest().await.is_err());
    let left = hold.remaining().unwrap();
    assert!(left > Duration::from_secs(100), "{left:?}");
}
