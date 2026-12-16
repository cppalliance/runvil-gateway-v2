//! The chat route records its requests in the monitor (S-21.14, S-21.24,
//! S-2.21), through the real route table.

use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::log::monitor::Status;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
use serde_json::json;
use std::net::SocketAddr;
use std::sync::Arc;
const HEADER: &str = "x-runvil-monitor-id";

fn chat(body: &str, key: bool) -> Request {
    let mut builder = Request::post("/v1/chat/completions")
        .header("host", "127.0.0.1:8081")
        .header("content-type", "application/json");
    if key {
        builder = builder.header("authorization", "Bearer the-key");
    }
    let mut request = builder.body(Body::from(body.to_owned())).unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

async fn text(response: Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// A model server on a port of its own answering every chat with `reply`
/// as an event stream.
async fn model_server(reply: &'static str) -> u16 {
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        axum::routing::post(move || async move {
            Response::builder()
                .header("content-type", "text/event-stream")
                .body(Body::from(reply))
                .unwrap()
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

/// A gate with the local model `m` ready at `port`.
fn gate_with_model(port: u16) -> Arc<AppState> {
    let models = Models::new(["m".to_owned()], 0);
    let listing = Listing {
        context: Some(4096),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: FileFacts::default(),
    };
    let upstream = Upstream {
        port,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    };
    assert!(models.ready("m", listing, upstream));
    Arc::new(AppState {
        models,
        ..gate(true)
    })
}

#[tokio::test]
async fn s21_24_header_on_every_recorded_reply() {
    const STREAM: &str = "data: {\"choices\":[{\"delta\":{\"content\":\"Hi there\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n";
    let gate = gate_with_model(model_server(STREAM).await);
    let asked =
        json!({"model": "m", "stream": true, "messages": [{"role": "user", "content": "Hello"}]});
    let answer = call(&gate, chat(&asked.to_string(), false)).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let id = answer.headers()[HEADER].to_str().unwrap().to_owned();
    // The caller gets the stream unchanged.
    assert_eq!(text(answer).await, STREAM);
    let (entry, reply, prompt) = gate.monitor.one(&id).unwrap();
    assert_eq!(entry.status, Status::Completed);
    assert_eq!(reply, "Hi there");
    assert_eq!(prompt.as_deref().map(String::as_str), Some("user: Hello"));
    assert_eq!(entry.model.as_deref(), Some("m"));
    assert!(!entry.with_key);
    assert!(entry.first_token_ms.is_some());
    // The local model it went to, for the queue.
    assert_eq!(gate.monitor.entries()[0].1.as_deref(), Some("m"));
}

#[tokio::test]
async fn s21_14_refused_after_arrival_recorded_with_error() {
    let gate = Arc::new(gate(true));
    let asked = json!({"model": "no-such-model", "messages": [{"role": "user", "content": "Hi"}]});
    let answer = call(&gate, chat(&asked.to_string(), true)).await;
    assert!(!answer.status().is_success());
    let id = answer.headers()[HEADER].to_str().unwrap().to_owned();
    let body: Value = serde_json::from_str(&text(answer).await).unwrap();
    let (entry, _, _) = gate.monitor.one(&id).unwrap();
    assert_eq!(entry.status, Status::Error);
    assert!(entry.with_key);
    assert_eq!(entry.error.as_deref(), body["error"]["message"].as_str());
    assert_eq!(entry.route, "/v1/chat/completions");
}

#[tokio::test]
async fn s21_14_not_json_object_not_recorded() {
    let gate = Arc::new(gate(true));
    for body in ["[1, 2]", "not json", "\"text\""] {
        let answer = call(&gate, chat(body, true)).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{body}");
        assert!(answer.headers().get(HEADER).is_none(), "{body}");
    }
    assert!(gate.monitor.entries().is_empty());
}

#[tokio::test]
async fn s2_21_request_monitor_change_applies_next_request() {
    use crate::settings::apply::take_effect;
    use crate::settings::live::Live;
    let gate = Arc::new(gate(true));
    let read = |text: &str| crate::settings::parse(std::path::Path::new("g.toml"), text).unwrap();
    let on = read("config-version = 0\n[server]\napi_key = \"the-key\"\n");
    assert!(on.request_monitor);
    let live = Live::new(on);
    let off =
        read("config-version = 0\n[server]\napi_key = \"the-key\"\nrequest_monitor = false\n");
    assert!(!off.request_monitor);
    let asked = json!({"model": "none", "messages": []}).to_string();
    take_effect(&gate, &live, off, &gateway_platform::Secrets::default());
    let answer = call(&gate, chat(&asked, true)).await;
    assert!(answer.headers().get(HEADER).is_none());
    assert!(gate.monitor.entries().is_empty());
    let back =
        read("config-version = 0\n[server]\napi_key = \"the-key\"\nrequest_monitor = true\n");
    take_effect(&gate, &live, back, &gateway_platform::Secrets::default());
    let answer = call(&gate, chat(&asked, true)).await;
    assert!(answer.headers().get(HEADER).is_some());
    assert_eq!(gate.monitor.entries().len(), 1);
}
