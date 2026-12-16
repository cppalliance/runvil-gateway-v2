use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::progress::Kind;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
/// `POST path` with `body`, with the key, from this computer.
async fn post(gate: &Arc<AppState>, path: &str, body: &str) -> Value {
    let mut request = Request::post(path)
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .header("content-type", "application/json")
        .body(Body::from(body.to_owned()))
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let answer = call(gate, request).await;
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn s18_36_cancelling_the_active_apply_leaves_a_waiting_one_alone() {
    let gate = Arc::new(gate(true));
    let queue = gate.progress.queue();
    let waiting = queue.add("applying settings", Kind::Apply, false);
    let running = queue.add("applying settings", Kind::Apply, true);
    assert_eq!(
        post(&gate, "/admin/queue/cancel", "").await,
        json!({"cancelled": true})
    );
    assert!(!running.commit(), "the active apply was cancelled");
    assert!(waiting.commit(), "the waiting apply was not");
}

#[tokio::test]
async fn s18_36_cancelling_a_waiting_apply_by_its_place_leaves_the_running_one_alone() {
    let gate = Arc::new(gate(true));
    let queue = gate.progress.queue();
    let waiting = queue.add("applying settings", Kind::Apply, false);
    let running = queue.add("applying settings", Kind::Apply, true);
    let answer = post(&gate, "/admin/queue/cancel-pending", r#"{"index": 0}"#).await;
    assert_eq!(answer, json!({"cancelled": true}));
    assert!(!waiting.commit());
    assert!(running.commit());
    let answer = post(&gate, "/admin/queue/cancel-pending", r#"{"index": 1}"#).await;
    assert_eq!(answer, json!({"cancelled": false}));
}

#[tokio::test]
async fn s18_36_a_cancel_after_the_apply_passed_its_last_check_answers_false() {
    let gate = Arc::new(gate(true));
    let apply = gate
        .progress
        .queue()
        .add("applying settings", Kind::Apply, true);
    assert!(apply.commit());
    assert_eq!(
        post(&gate, "/admin/queue/cancel", "").await,
        json!({"cancelled": false})
    );
    assert!(apply.commit(), "the apply still goes on");
}

#[tokio::test]
async fn s18_36_the_speech_load_is_in_the_queue_but_cannot_be_cancelled() {
    let gate = Arc::new(gate(true));
    let _load = gate
        .progress
        .queue()
        .add("Getting the speech runtime", Kind::SpeechLoad, true);
    let listed = gate.progress.queue().listing();
    assert_eq!(listed.active.unwrap().0, "Getting the speech runtime");
    assert_eq!(
        post(&gate, "/admin/queue/cancel", "").await,
        json!({"cancelled": false})
    );
    assert!(gate.progress.queue().listing().active.is_some());
}

/// `GET path`, with the key, from this computer.
async fn get(gate: &Arc<AppState>, path: &str) -> Value {
    let mut request = Request::get(path)
        .header("host", "127.0.0.1:8081")
        .header("authorization", "Bearer the-key")
        .body(Body::empty())
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    let answer = call(gate, request).await;
    let bytes = axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

#[tokio::test]
async fn s18_36_s2_9_a_waiting_apply_shows_in_the_queue_and_a_cancel_writes_nothing() {
    use crate::settings::apply::test_home::{BASE, Home, base};
    use crate::settings::live::Live;
    use crate::settings::view::{Staging, View};

    let home = Home::new("queue-cancel-apply", BASE);
    home.stage(&base(2));
    let settings = crate::settings::parse(&home.settings_file, BASE).unwrap();
    let mut gate = gate(true);
    gate.view = Arc::new(View::new(&home.settings_file).with_staging(Staging {
        store: home.store.clone(),
        state_file: home.settings_file.with_file_name("gateway.state.toml"),
        places: home.places.clone(),
        live: Arc::new(Live::new(settings)),
        secrets: home.secrets.clone(),
        change_log: Arc::new(crate::settings::change_log::ChangeLog::new(
            home.places.config_log(),
        )),
    }));
    let gate = Arc::new(gate);
    let before = home.files();
    // Another edit holds the lock, so the apply waits for its turn.
    let held = gate.view.edits().try_hold().unwrap();
    let path = format!("/admin/config-apply?revision={}", gate.view.revision());
    let applying = tokio::spawn({
        let gate = Arc::clone(&gate);
        async move { post(&gate, &path, "").await }
    });
    while gate.progress.queue().listing().pending.is_empty() {
        assert!(!applying.is_finished(), "{:?}", applying.await.unwrap());
        tokio::task::yield_now().await;
    }
    let status = get(&gate, "/admin/status").await;
    assert_eq!(status["queue"]["active"], Value::Null, "{status}");
    assert_eq!(
        status["queue"]["pending"][0]["name"], "applying settings",
        "{status}"
    );
    let answer = post(&gate, "/admin/queue/cancel-pending", r#"{"index": 0}"#).await;
    assert_eq!(answer, json!({"cancelled": true}));
    drop(held);
    let refused = applying.await.unwrap();
    assert_eq!(refused["error"]["code"], "apply_cancelled", "{refused}");
    // Nothing was written, the staged edit is still there, and the queue is empty.
    assert_eq!(home.files(), before);
    assert_eq!(
        gate.progress.queue().listing(),
        crate::progress::queue::Listing::default()
    );
    drop(home.scratch);
}
