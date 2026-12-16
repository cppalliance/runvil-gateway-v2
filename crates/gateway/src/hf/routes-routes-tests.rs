//! The relay's routes, tested through the route table against a stand-in
//! Hugging Face on this computer: the checks and the request sent. The
//! answers passed back are in `answers-tests.rs`.

use crate::hf::Hf;
use crate::http::AppState;
use crate::http::registry::Credential;
use crate::http::registry::Found;
use crate::http::registry::REFUSED_PATHS;
use crate::http::registry::ROUTES;
use crate::http::registry::Table;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use gateway_hf::OwnToken;
use gateway_hf::test_support::{
    RELAY_KEY_BYTES as KEY_BYTES, relay_for_tests, relay_tag_of as tag_of,
};
use serde_json::Value;
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
pub(super) const KEY: [u8; KEY_BYTES] = [7; KEY_BYTES];

/// What the stand-in sends for one request head.
pub(super) struct Reply {
    pub(super) bytes: Vec<u8>,
    /// Keep the connection open this long after sending.
    pub(super) hold: Duration,
}

pub(super) type Answer = Arc<dyn Fn(&str) -> Reply + Send + Sync>;

/// A stand-in Hugging Face on this computer: it records each request head
/// (as sent) and answers as `answer` says, and records when the Gateway
/// closes a connection it holds open.
pub(super) struct Stand {
    pub(super) address: String,
    heads: Arc<Mutex<Vec<String>>>,
    closed: Arc<Mutex<Vec<Instant>>>,
}

impl Stand {
    pub(super) async fn new(answer: impl Fn(&str) -> Reply + Send + Sync + 'static) -> Self {
        let answer: Answer = Arc::new(answer);
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let heads = Arc::new(Mutex::new(Vec::new()));
        let closed = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&heads);
        let seen_closed = Arc::clone(&closed);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let recorded = Arc::clone(&recorded);
                let answer = Arc::clone(&answer);
                let seen_closed = Arc::clone(&seen_closed);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => break,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let head = String::from_utf8_lossy(&head).into_owned();
                    recorded.lock().unwrap().push(head.clone());
                    let reply = answer(&head);
                    let _ = socket.write_all(&reply.bytes).await;
                    let until_closed = async {
                        let mut buffer = [0; 64];
                        while let Ok(1..) = socket.read(&mut buffer).await {}
                    };
                    tokio::select! {
                        () = tokio::time::sleep(reply.hold) => {}
                        () = until_closed => seen_closed.lock().unwrap().push(Instant::now()),
                    }
                    let _ = socket.shutdown().await;
                });
            }
        });
        Self {
            address,
            heads,
            closed,
        }
    }

    pub(super) fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }

    /// When the Gateway closed each connection held open, waiting at most
    /// `wait` for the first.
    pub(super) async fn closed_within(&self, wait: Duration) -> Vec<Instant> {
        let until = Instant::now() + wait;
        while self.closed.lock().unwrap().is_empty() && Instant::now() < until {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        self.closed.lock().unwrap().clone()
    }
}

pub(super) fn reply(status: &str, headers: &str, body: &str) -> Reply {
    Reply {
        bytes: format!(
            "HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes(),
        hold: Duration::ZERO,
    }
}

pub(super) fn ok() -> Reply {
    reply("200 OK", "Content-Type: application/json\r\n", "{}")
}

/// Hugging Face at `address` with the owner's token, its relay keyed with
/// [`KEY`] and short limits.
pub(super) fn hf_at(address: &str, read: Duration, limit: Duration) -> Hf {
    // Windows refuses a closed port on this computer only after about 2
    // seconds.
    hf_with(address, Duration::from_secs(10), read, limit)
}

/// The same, with `connect` to connect.
pub(super) fn hf_with(address: &str, connect: Duration, read: Duration, limit: Duration) -> Hf {
    let mut hf = Hf::new(
        address.to_owned(),
        OwnToken::new(Some("owner-token".to_owned())),
        std::path::PathBuf::new(),
    )
    .unwrap();
    hf.relay = relay_for_tests(KEY, address, connect, read, limit);
    hf
}

pub(super) fn hf(address: &str) -> Hf {
    hf_at(address, Duration::from_secs(5), Duration::from_secs(10))
}

/// The relay's path for `address` and `rest`.
pub(super) fn relay_path(address: &str, rest: &str) -> String {
    format!("/admin/hf/relay/{}/{rest}", tag_of(&KEY, address))
}

/// The answer to `method path` with `headers`, let in by `credential`, as
/// the route table finds it.
pub(super) async fn call(
    hf: Hf,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    credential: Credential,
) -> Response {
    let gate = Arc::new(AppState {
        hf: Arc::new(hf),
        ..crate::http::tests::gate(false)
    });
    let table = Table::build(ROUTES.iter(), REFUSED_PATHS.iter().copied()).unwrap();
    let bare = path.split('?').next().unwrap();
    let Found::Route(route, params) = table.find(method, bare) else {
        panic!("{method} {bare} is not a route");
    };
    let mut request = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let mut request = request.body(Body::from("the caller's body")).unwrap();
    let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request.extensions_mut().insert(params);
    request.extensions_mut().insert(credential);
    (route.handler)(gate, request).await
}

pub(super) async fn body_of(answer: Response) -> Vec<u8> {
    axum::body::to_bytes(answer.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec()
}

pub(super) async fn error_of(answer: Response) -> Value {
    serde_json::from_slice(&body_of(answer).await).unwrap()
}

pub(super) fn header<'a>(answer: &'a Response, name: &str) -> Option<&'a str> {
    answer
        .headers()
        .get(name)
        .map(|value| value.to_str().unwrap())
}

#[tokio::test]
async fn s17_11_a_tag_that_is_not_current_is_409_and_nothing_is_sent() {
    let stand = Stand::new(|_| ok()).await;
    let tag = tag_of(&KEY, &stand.address);
    // The tag in capitals differs from it only when it holds a letter; a
    // tag of digits alone (about 1 start in 280) has no capital form
    // (KNOWN-PROBLEMS.md, 2026-11-24).
    let upper = tag.to_ascii_uppercase();
    let mut paths = vec![
        ("GET", "/admin/hf/relay/000000000000/api/models".to_owned()),
        ("HEAD", "/admin/hf/relay/000000000000/api/models".to_owned()),
        ("GET", format!("/admin/hf/relay/{tag}0/api/models")),
        // The tag is checked first.
        ("GET", "/admin/hf/relay/000000000000/api/../x".to_owned()),
    ];
    if upper != tag {
        paths.push(("GET", format!("/admin/hf/relay/{upper}/api/models")));
    }
    for (method, path) in paths {
        let answer = call(hf(&stand.address), method, &path, &[], Credential::Key).await;
        assert_eq!(answer.status(), StatusCode::CONFLICT, "{method} {path}");
        assert_eq!(header(&answer, "x-runvil-hf-upstream"), None);
        if method == "GET" {
            assert_eq!(
                error_of(answer).await,
                serde_json::json!({"error": {
                    "message": "The Hugging Face address changed. Reload to browse it.",
                    "type": "invalid_request_error",
                    "code": "hf_address_changed",
                }})
            );
        }
    }
    assert!(stand.heads().is_empty());
}

#[tokio::test]
async fn s17_11_a_bad_path_part_is_400_before_the_token_header_and_nothing_is_sent() {
    let stand = Stand::new(|_| ok()).await;
    let long = "t".repeat(513);
    for rest in ["api/../x", "api/%2e%2e/x", "a%2f..%2fb", "a/%5Cb"] {
        let path = relay_path(&stand.address, rest);
        let answer = call(
            hf(&stand.address),
            "GET",
            &path,
            &[("x-runvil-hf-token", long.as_str())],
            Credential::Key,
        )
        .await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{rest}");
        assert_eq!(
            error_of(answer).await,
            serde_json::json!({"error": {
                "message": "Invalid path.",
                "type": "invalid_request_error",
                "code": "malformed_request",
            }})
        );
    }
    // A good path with a bad token header: S-17.5's 400.
    let path = relay_path(&stand.address, "api/models");
    let answer = call(
        hf(&stand.address),
        "GET",
        &path,
        &[("x-runvil-hf-token", long.as_str())],
        Credential::Key,
    )
    .await;
    assert_eq!(answer.status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        error_of(answer).await["error"]["message"],
        "The X-Runvil-HF-Token header must be text of at most 512 characters."
    );
    assert!(stand.heads().is_empty());
}

#[tokio::test]
async fn s17_11_the_request_keeps_method_path_and_query_with_only_accept_and_user_agent() {
    let stand = Stand::new(|_| ok()).await;
    let mirror = format!("{}/mirror", stand.address);
    let rest = "api/models/Qwen%2FQwen3/tree/main?recursive=true&cursor=a%2Cb";
    let path = relay_path(&mirror, rest);
    let answer = call(
        hf(&mirror),
        "GET",
        &path,
        &[
            ("accept", "application/json"),
            ("cookie", "runvil-gateway-session=abc"),
            ("authorization", "Bearer the-key"),
            ("range", "bytes=0-"),
            ("x-other", "z"),
            ("content-type", "text/plain"),
        ],
        Credential::Key,
    )
    .await;
    assert_eq!(answer.status(), StatusCode::OK);
    let path = relay_path(&mirror, "api/models");
    let answer = call(hf(&mirror), "HEAD", &path, &[], Credential::Key).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let heads = stand.heads();
    assert_eq!(heads.len(), 2);
    let first: Vec<&str> = heads[0].split("\r\n").collect();
    assert_eq!(
        first[0],
        "GET /mirror/api/models/Qwen%2FQwen3/tree/main?recursive=true&cursor=a%2Cb HTTP/1.1"
    );
    let mut names: Vec<String> = first[1..]
        .iter()
        .filter(|line| !line.is_empty())
        .map(|line| line.split(':').next().unwrap().to_ascii_lowercase())
        .collect();
    names.sort();
    // The key is not Hugging Face's: a program with the key sends no token.
    assert_eq!(names, ["accept", "host", "user-agent"]);
    let lower = heads[0].to_ascii_lowercase();
    assert!(lower.contains("\r\naccept: application/json\r\n"));
    assert!(lower.contains(&format!(
        "\r\nuser-agent: runvil-gateway/{}\r\n",
        env!("CARGO_PKG_VERSION")
    )));
    // HEAD stays HEAD; without Accept, */*.
    assert!(heads[1].starts_with("HEAD /mirror/api/models HTTP/1.1\r\n"));
    assert!(
        heads[1]
            .to_ascii_lowercase()
            .contains("\r\naccept: */*\r\n")
    );
}

#[tokio::test]
async fn s17_11_s17_4_s17_5_the_token_is_the_request_s_and_goes_only_to_the_address() {
    let elsewhere = Stand::new(|_| ok()).await;
    let away = format!("{}/files/x", elsewhere.address);
    let stand = Stand::new(move |head| {
        if head.starts_with("GET /away ") {
            reply("302 Found", &format!("Location: {away}\r\n"), "")
        } else if head.starts_with("GET /inside ") {
            reply("307 Temporary Redirect", "Location: /api/models\r\n", "")
        } else {
            ok()
        }
    })
    .await;
    let address = stand.address.clone();
    let path = relay_path(&address, "api/models");
    // The owner's page: the Gateway's own token.
    call(hf(&address), "GET", &path, &[], Credential::Cookie).await;
    // A program with the key: none, unless it sends its own.
    call(hf(&address), "GET", &path, &[], Credential::Key).await;
    call(
        hf(&address),
        "GET",
        &path,
        &[("x-runvil-hf-token", "  caller-token ")],
        Credential::Key,
    )
    .await;
    // A redirect inside the address keeps it; one away from it drops it.
    let inside = relay_path(&address, "inside");
    call(hf(&address), "GET", &inside, &[], Credential::Cookie).await;
    let away = relay_path(&address, "away");
    let answer = call(hf(&address), "GET", &away, &[], Credential::Cookie).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let authorization = |head: &str| {
        head.split("\r\n")
            .find(|line| line.to_ascii_lowercase().starts_with("authorization:"))
            .map(|line| line["authorization:".len()..].trim().to_owned())
    };
    let heads = stand.heads();
    let found: Vec<Option<String>> = heads.iter().map(|head| authorization(head)).collect();
    let bearer = |token: &str| Some(format!("Bearer {token}"));
    assert_eq!(
        found,
        [
            bearer("owner-token"),
            None,
            bearer("caller-token"),
            bearer("owner-token"),
            bearer("owner-token"),
            bearer("owner-token"),
        ]
    );
    let off = elsewhere.heads();
    assert_eq!(off.len(), 1);
    assert!(off[0].starts_with("GET /files/x HTTP/1.1\r\n"));
    assert_eq!(authorization(&off[0]), None);
}

#[test]
fn s17_12_the_document_says_the_answer_may_be_any_content_type() {
    let route = ROUTES
        .iter()
        .find(|route| route.method == "GET" && route.pattern.starts_with("/admin/hf/relay/"))
        .unwrap();
    assert!(matches!(
        route.doc.answers,
        [crate::http::registry::operation::Answer {
            status: 200,
            content: crate::http::registry::operation::Content::Text { media: "*/*", .. },
            ..
        }]
    ));
}

#[path = "routes-answers-tests.rs"]
mod answers;
