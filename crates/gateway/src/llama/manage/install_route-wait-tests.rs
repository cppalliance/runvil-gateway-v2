//! The install route waits for the start-up look (OVERNIGHT-DECISIONS.md
//! 191): before start-up has looked for the program, "not looked yet" is
//! not "none".

use super::Asked;
use crate::llama::find::Source;
use crate::llama::manage::Manage;
use crate::llama::manage::Operation;
use crate::llama::manage::Start;
use axum::http::StatusCode;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
fn auto() -> Asked {
    Asked {
        backend: "auto".to_owned(),
        confirm_large: false,
        replace: false,
    }
}

/// A Gateway whose start-up has not looked for the program yet.
fn not_looked() -> Arc<Manage> {
    let manage = Manage::for_tests();
    manage.look_pending();
    Arc::new(manage)
}

#[tokio::test]
async fn s13_42_waits_for_the_start_up_look_then_refuses_a_configured_program() {
    let manage = not_looked();
    let start_up = Arc::clone(&manage);
    let looked = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        start_up.found(Some(Source::ConfigFile));
        start_up.look_ended();
    });
    let error = manage.start_install(&auto()).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);
    assert_eq!(error.code(), "llama_update_unsupported");
    looked.join().unwrap();
}

#[tokio::test]
async fn s13_42_never_races_the_automatic_install_after_a_slow_start_up() {
    let manage = not_looked();
    let start_up = Arc::clone(&manage);
    // Nothing found after a slow start (a leftover-stop wait): the
    // automatic install takes the job before the look counts as ended.
    let looked = thread::spawn(move || {
        thread::sleep(Duration::from_millis(300));
        start_up.found(None);
        assert!(start_up.job.begin(Start {
            operation: Operation::Install,
            requested_backend: Some("auto"),
            from_tag: None,
            automatic: true,
        }));
        start_up.look_ended();
    });
    let error = manage.start_install(&auto()).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);
    assert_eq!(error.code(), "llama_update_running");
    looked.join().unwrap();
    assert!(manage.job.view().automatic);
}

#[tokio::test]
async fn s13_42_a_look_that_never_ends_is_waited_for_only_so_long() {
    let manage = Manage::for_tests().with_update_limit(Duration::from_millis(200));
    manage.look_pending();
    let error = manage.start_install(&auto()).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::CONFLICT);
    assert_eq!(error.code(), "llama_update_running");
    assert_eq!(error.object()["message"], super::STILL_LOOKING);
}
