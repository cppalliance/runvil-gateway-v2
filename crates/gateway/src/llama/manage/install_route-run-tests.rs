//! The install route's background run (S-13.42): a failed install, the
//! kept latest release and the progress summary.

use super::Asked;
use super::FAILED;
use crate::llama::find::Source;
use crate::llama::github::Release;
use crate::llama::manage::JobState;
use crate::llama::manage::Manage;
use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use std::fs;
/// A Gateway whose program was found on `PATH`, its llama.cpp folder in
/// `scratch` holding files that are not its own install, GitHub out of
/// reach, and a latest release kept.
fn path_with_other_files(scratch: &Scratch) -> Manage {
    let mut manage = Manage::for_tests();
    manage.folders.install = scratch.join("llama.cpp");
    manage.folders.download = scratch.join("download");
    manage.folders.staging = scratch.join("staging");
    manage.folders.rollback = scratch.join("rollback");
    fs::create_dir_all(&manage.folders.install).unwrap();
    fs::write(manage.folders.install.join("other.txt"), b"not ours").unwrap();
    manage.found(Some(Source::Path));
    let kept: Release = serde_json::from_value(serde_json::json!({"tag_name": "b1"})).unwrap();
    assert!(manage.latest.keep(Ok(kept)).is_ok());
    manage
}

/// Takes the job as the route does.
fn start(manage: &Manage, asked: &Asked) {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(manage.start_install(asked)).unwrap();
}

#[test]
fn s13_42_s13_23_a_failed_install_with_replace_leaves_the_folder_and_drops_the_kept_release() {
    let scratch = Scratch::new("s13_42_a_failed_install_with_replace");
    let manage = path_with_other_files(&scratch);
    let asked = Asked {
        backend: "cpu".to_owned(),
        confirm_large: false,
        replace: true,
    };
    start(&manage, &asked);
    let progress = Progress::new();
    let mut found = None;
    manage.run_install(&asked, &progress, || false, |program| found = Some(program));
    let job = manage.job.view();
    assert_eq!(job.state, JobState::Error, "{job:?}");
    assert_eq!(job.message.as_deref(), Some(FAILED));
    assert!(job.error.as_deref().is_some_and(|error| !error.is_empty()));
    assert!(job.finished_at.is_some());
    // Not looked for again: still the program on `PATH`.
    assert!(found.is_none());
    assert_eq!(manage.source(), Some(Source::Path));
    // The folder as it was.
    let names: Vec<_> = fs::read_dir(&manage.folders.install)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, ["other.txt"]);
    assert_eq!(
        fs::read(manage.folders.install.join("other.txt")).unwrap(),
        b"not ours"
    );
    // The kept latest release was dropped (S-13.23): the next look asks.
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let asked_again = runtime.block_on(manage.latest.get(false, &manage.hold, || async {
        Err("asked GitHub".to_owned())
    }));
    assert_eq!(asked_again.unwrap_err(), "asked GitHub");
}

#[test]
fn s13_42_the_install_clears_only_its_own_progress_text() {
    // OVERNIGHT-DECISIONS.md 195: a model load's text stays.
    let scratch = Scratch::new("s13_42_the_install_clears_only_its_own_progress_text");
    let manage = path_with_other_files(&scratch);
    let asked = Asked {
        backend: "cpu".to_owned(),
        confirm_large: false,
        replace: true,
    };
    start(&manage, &asked);
    let progress = Progress::new();
    let _loading = progress.begin("Loading tiny: 40%");
    let loading = progress.snapshot();
    manage.run_install(&asked, &progress, || false, |_| {});
    assert_eq!(manage.job.view().state, JobState::Error);
    assert_eq!(progress.snapshot(), loading);
}
