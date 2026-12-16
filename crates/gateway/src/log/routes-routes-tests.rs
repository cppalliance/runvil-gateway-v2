//! The monitor routes through the real route table (S-21.2, S-21.21 to
//! S-21.23, S-3.18).

use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::log::monitor::Monitor;
use crate::log::monitor::tests::CHAT;
use crate::log::monitor::tests::body;
use crate::settings::LocalModel;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use gateway_platform::Secrets;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Instant;
const HERE: &str = "127.0.0.1:5000";

/// A gate whose monitor hides the key by value, with the local models
/// `ready`, each started with `parallel`.
fn gate_with(ready: &[(&str, Option<u32>)]) -> Arc<AppState> {
    let secrets = Secrets::default();
    secrets.hide("the-key");
    let names: Vec<String> = ready.iter().map(|(name, _)| (*name).to_owned()).collect();
    let models = Models::new(names, 0);
    for (name, parallel) in ready {
        let entry = LocalModel {
            name: (*name).to_owned(),
            context: Some(8192),
            parallel: *parallel,
            ..LocalModel::default()
        };
        models.launched(name, &entry);
        let listing = Listing {
            context: Some(8192),
            thinking: Thinking::Never,
            own_limit: None,
            fields: Fields::default(),
            file: FileFacts::default(),
        };
        let upstream = Upstream {
            port: 1,
            key: "k".to_owned(),
            template: None,
            words: crate::llama::words::Cell::default(),
        };
        assert!(models.ready(name, listing, upstream));
    }
    Arc::new(AppState {
        models,
        monitor: Arc::new(Monitor::new(true, secrets)),
        ..gate(true)
    })
}

enum Who {
    Cookie,
    Key,
    Nobody,
    CrossSite,
}

fn ask(gate: &AppState, method: &str, path: &str, who: &Who, peer: &str) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "127.0.0.1:8081");
    let cookie = format!("runvil-gateway-session={}", gate.session().value("the-key"));
    builder = match who {
        Who::Cookie => builder
            .header("cookie", cookie)
            .header("sec-fetch-site", "same-origin"),
        Who::Key => builder.header("authorization", "Bearer the-key"),
        Who::Nobody => builder,
        Who::CrossSite => builder
            .header("cookie", cookie)
            .header("origin", "https://elsewhere.example")
            .header("sec-fetch-site", "cross-site"),
    };
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn json_of(response: Response) -> Value {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    serde_json::from_slice(&bytes).unwrap()
}

/// `method path` as the Settings page sends it: status and JSON body.
async fn page(gate: &Arc<AppState>, method: &str, path: &str) -> (StatusCode, Value) {
    let answer = call(gate, ask(gate, method, path, &Who::Cookie, HERE)).await;
    (answer.status(), json_of(answer).await)
}

fn chat(text: &str) -> serde_json::Map<String, Value> {
    body(json!({"model": "m", "messages": [{"role": "user", "content": text}]}))
}

#[tokio::test]
async fn s21_2_monitor_routes_cookie_only() {
    let gate = gate_with(&[]);
    let routes = [
        ("GET", "/admin/requests"),
        (
            "GET",
            "/admin/requests/mon-00000000000000000000000000000000",
        ),
        ("DELETE", "/admin/requests"),
    ];
    for (method, path) in routes {
        let key = call(&gate, ask(&gate, method, path, &Who::Key, HERE)).await;
        assert_eq!(key.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(json_of(key).await["error"]["code"], "sign_in_required");
        let nobody = call(&gate, ask(&gate, method, path, &Who::Nobody, HERE)).await;
        assert_eq!(nobody.status(), StatusCode::UNAUTHORIZED, "{method} {path}");
        let elsewhere = call(
            &gate,
            ask(&gate, method, path, &Who::Cookie, "192.168.1.20:5000"),
        )
        .await;
        assert_eq!(elsewhere.status(), StatusCode::FORBIDDEN, "{method} {path}");
        let foreign = call(&gate, ask(&gate, method, path, &Who::CrossSite, HERE)).await;
        assert_eq!(foreign.status(), StatusCode::FORBIDDEN, "{method} {path}");
        assert_eq!(
            json_of(foreign).await["error"]["code"],
            "origin_not_allowed"
        );
        let page = call(&gate, ask(&gate, method, path, &Who::Cookie, HERE)).await;
        assert!(
            matches!(page.status(), StatusCode::OK | StatusCode::NOT_FOUND),
            "{method} {path}: {}",
            page.status()
        );
    }
}

#[tokio::test]
async fn s21_21_status_generating_ready_idle() {
    let idle = gate_with(&[]);
    let (status, listed) = page(&idle, "GET", "/admin/requests").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed["status"], "idle");
    assert_eq!(listed["active_model"], Value::Null);
    assert_eq!(listed["context_length"], Value::Null);
    assert_eq!(listed["queue"], Value::Null);
    assert_eq!(listed["enabled"], true);
    assert_eq!(listed["active_requests"], 0);
    assert!(listed["server_time"].as_f64().unwrap() > 1.7e9);
    let ready = gate_with(&[("m", None)]);
    assert_eq!(
        page(&ready, "GET", "/admin/requests").await.1["status"],
        "ready"
    );
    let running = ready
        .monitor
        .start(CHAT, &chat("hi"), true, Instant::now())
        .unwrap();
    let (_, listed) = page(&ready, "GET", "/admin/requests").await;
    assert_eq!(listed["status"], "generating");
    assert_eq!(listed["active_requests"], 1);
    drop(running);
    ready.monitor.set_enabled(false);
    assert_eq!(
        page(&ready, "GET", "/admin/requests").await.1["enabled"],
        false
    );
}

#[tokio::test]
async fn s21_21_entries_newest_first_without_full_text() {
    let gate = gate_with(&[]);
    let older = gate
        .monitor
        .start(CHAT, &chat("first the-key"), true, Instant::now())
        .unwrap();
    let newer = gate
        .monitor
        .start(CHAT, &chat("second"), true, Instant::now())
        .unwrap();
    let (older_id, newer_id) = (older.id(), newer.id());
    let (_, listed) = page(&gate, "GET", "/admin/requests").await;
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["id"], newer_id.as_str());
    assert_eq!(entries[1]["id"], older_id.as_str());
    // Previews only, the key hidden by value.
    assert_eq!(entries[1]["prompt_preview"], "user: first <redacted>");
    for entry in entries {
        assert!(entry.get("prompt").is_none());
        assert!(entry.get("reply").is_none());
    }
    drop((older, newer));
}

#[tokio::test]
async fn s21_21_queue_and_active_model() {
    let gate = gate_with(&[("m", Some(2)), ("n", None)]);
    let running = gate
        .monitor
        .start(CHAT, &chat("hi"), true, Instant::now())
        .unwrap();
    running.chose_local("m");
    // Online or not yet chosen: not in the queue.
    let other = gate
        .monitor
        .start(CHAT, &chat("hi"), true, Instant::now())
        .unwrap();
    let (_, listed) = page(&gate, "GET", "/admin/requests").await;
    assert_eq!(listed["active_model"], "m");
    assert_eq!(listed["context_length"], 8192);
    assert_eq!(listed["active_requests"], 2);
    assert_eq!(
        listed["queue"],
        json!({"capacity": 3, "active": 1, "queued": 0, "free": 2})
    );
    drop((running, other));
}

#[tokio::test]
async fn s21_22_one_row_with_prompt_and_reply_include_prompt_false() {
    let gate = gate_with(&[]);
    let recording = gate
        .monitor
        .start(CHAT, &chat("tell me the-key"), true, Instant::now())
        .unwrap();
    let id = recording.id();
    let path = format!("/admin/requests/{id}");
    let (status, full) = page(&gate, "GET", &path).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(full["id"], id.as_str());
    assert_eq!(full["status"], "running");
    assert_eq!(full["prompt"], "user: tell me <redacted>");
    assert_eq!(full["reply"], "");
    assert_eq!(full["prompt_preview"], "user: tell me <redacted>");
    let (_, without) = page(&gate, "GET", &format!("{path}?include_prompt=false")).await;
    assert_eq!(without["prompt"], Value::Null);
    assert_eq!(
        page(&gate, "GET", &format!("{path}?include_prompt=true"))
            .await
            .0,
        StatusCode::OK
    );
    let (status, refused) = page(&gate, "GET", &format!("{path}?include_prompt=maybe")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(refused["error"]["param"], "include_prompt");
    drop(recording);
}

#[tokio::test]
async fn s21_22_unknown_id_404() {
    let gate = gate_with(&[]);
    let (status, refused) = page(
        &gate,
        "GET",
        "/admin/requests/mon-ffffffffffffffffffffffffffffffff",
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(
        refused["error"],
        json!({"message": "Monitor entry not found", "type": "invalid_request_error", "code": "request_not_found"})
    );
}

#[tokio::test]
async fn s21_23_clear_keeps_running_rows() {
    let gate = gate_with(&[]);
    let running = gate
        .monitor
        .start(CHAT, &chat("on"), true, Instant::now())
        .unwrap();
    drop(
        gate.monitor
            .start(CHAT, &chat("done"), true, Instant::now())
            .unwrap(),
    );
    let (status, cleared) = page(&gate, "DELETE", "/admin/requests").await;
    assert_eq!(
        (status, cleared),
        (StatusCode::OK, json!({"cleared": true}))
    );
    let (_, listed) = page(&gate, "GET", "/admin/requests").await;
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["id"], running.id().as_str());
    drop(running);
}
