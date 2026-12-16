//! Helpers for the inside tests of the model server's own routes and the
//! chat token count: a model server on a port of its own that records what
//! it is asked, a gate with local models ready on it, and requests through
//! the real route table.

use crate::http::AppState;
use crate::http::tests::gate;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::Alias;
use crate::settings::online::Online;
use crate::settings::online::OnlineModel;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::response::Response;
use serde_json::Value;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
/// The key the model servers of these tests are started with.
pub(super) const SERVER_KEY: &str = "server-key";

/// One request a test's model server received.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    /// Its path and query, as sent.
    pub(super) target: String,
    pub(super) authorization: Option<String>,
    pub(super) cookie: Option<String>,
    pub(super) body: String,
}

impl Seen {
    pub(super) fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap()
    }
}

/// What a model server received, in order.
pub(super) type Log = Arc<Mutex<Vec<Seen>>>;

/// How a test's model server answers: the request's method, its path and
/// its body (JSON, or `null`).
pub(super) type Answer = Arc<dyn Fn(&str, &str, &Value) -> Response + Send + Sync>;

/// A model server on a port of its own answering with `answer`.
pub(super) async fn model_server(answer: Answer) -> (u16, Log) {
    let log: Log = Arc::default();
    let seen = Arc::clone(&log);
    let app = axum::Router::new().fallback(move |request: Request| {
        let seen = Arc::clone(&seen);
        let answer = Arc::clone(&answer);
        async move {
            let (parts, body) = request.into_parts();
            let bytes = axum::body::to_bytes(body, usize::MAX).await.unwrap();
            let header = |name: &str| {
                parts
                    .headers
                    .get(name)
                    .map(|value| value.to_str().unwrap().to_owned())
            };
            let body = String::from_utf8(bytes.to_vec()).unwrap();
            seen.lock().unwrap().push(Seen {
                method: parts.method.to_string(),
                target: parts.uri.to_string(),
                authorization: header("authorization"),
                cookie: header("cookie"),
                body: body.clone(),
            });
            let json = serde_json::from_str(&body).unwrap_or(Value::Null);
            answer(parts.method.as_str(), parts.uri.path(), &json)
        }
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    (port, log)
}

/// A model server that answers every request only after `delay`.
pub(super) async fn slow_server(delay: std::time::Duration) -> u16 {
    let app = axum::Router::new().fallback(move || async move {
        tokio::time::sleep(delay).await;
        reply(200, "text/plain", "late")
    });
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move { axum::serve(listener, app).await });
    port
}

/// A reply with `status`, `content_type` and `body`.
pub(super) fn reply(status: u16, content_type: &str, body: &str) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", content_type)
        .body(Body::from(body.to_owned()))
        .unwrap()
}

/// A JSON reply.
pub(super) fn json_reply(status: u16, body: &Value) -> Response {
    reply(status, "application/json", &body.to_string())
}

/// A port nothing listens on.
pub(super) fn closed_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// A gate knowing the local models `local` (each ready on its port, or not
/// loaded), the aliases `aliases` and the online model `online`.
pub(super) fn gate_with(
    local: &[(&str, Option<u16>)],
    aliases: &[(&str, &str)],
    online: &[&str],
) -> Arc<AppState> {
    let models = Models::new(local.iter().map(|(name, _)| (*name).to_owned()), 0);
    for (name, port) in local {
        if let Some(port) = port {
            let listing = Listing {
                context: Some(4096),
                thinking: Thinking::Never,
                own_limit: None,
                fields: Fields::default(),
                file: FileFacts::default(),
            };
            let upstream = Upstream {
                port: *port,
                key: SERVER_KEY.to_owned(),
                template: None,
                words: crate::llama::words::Cell::default(),
            };
            assert!(models.ready(name, listing, upstream));
        }
    }
    let gate = AppState {
        models,
        ..gate(true)
    };
    gate.library.set_aliases(
        aliases
            .iter()
            .map(|(name, model)| Alias {
                name: (*name).to_owned(),
                model: (*model).to_owned(),
            })
            .collect(),
    );
    gate.chat.providers.set(Online {
        endpoints: Vec::new(),
        models: online
            .iter()
            .map(|name| OnlineModel {
                name: (*name).to_owned(),
                kind: "chat".to_owned(),
                description: String::new(),
                context: None,
                thinking: "never".to_owned(),
                upstream: (*name).to_owned(),
                endpoint: "e".to_owned(),
                capabilities: serde_json::Map::new(),
            })
            .collect(),
    });
    Arc::new(gate)
}

/// `method uri` from this computer, with the Gateway's key when `key`,
/// and `body` as JSON when given.
pub(super) fn asked(method: &str, uri: &str, body: Option<&str>, key: bool) -> Request {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:8081")
        .header("cookie", "other=crumb");
    if key {
        builder = builder.header("authorization", "Bearer the-key");
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let mut request = builder
        .body(Body::from(body.unwrap_or_default().to_owned()))
        .unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The body of `response` as text.
pub(super) async fn text(response: Response) -> String {
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    String::from_utf8(bytes.to_vec()).unwrap()
}

/// The status, `code` and `message` of an error answer.
pub(super) async fn error(response: Response) -> (u16, String, String) {
    let status = response.status().as_u16();
    let body: Value = serde_json::from_str(&text(response).await).unwrap();
    (
        status,
        body["error"]["code"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
        body["error"]["message"]
            .as_str()
            .unwrap_or_default()
            .to_owned(),
    )
}
