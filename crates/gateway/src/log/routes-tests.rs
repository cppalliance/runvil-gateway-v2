//! The log routes through the real route table: who may call them
//! (S-21.2, S-3.18), `lines` and unknown sources (S-21.6, S-21.9), the
//! time limits, and the export's answer and one-at-a-time rule (S-21.10).

use crate::http::AppState;
use crate::http::tests::call;
use crate::http::tests::gate;
use crate::llama::scratch::Scratch;
use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use gateway_platform::{Logs, Secrets};
use std::fs;
use std::io::Read as _;
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
const HERE: &str = "127.0.0.1:5000";
const ELSEWHERE: &str = "192.168.1.20:5000";

/// The three log routes.
const PATHS: [&str; 3] = ["/admin/logs/sources", "/admin/logs", "/admin/logs/export"];

#[derive(Clone, Copy)]
struct TestLimits {
    read: Duration,
    export: Duration,
    delay: Duration,
}

impl TestLimits {
    const SPEC: Self = Self {
        read: Duration::from_secs(10),
        export: Duration::from_secs(60),
        delay: Duration::ZERO,
    };
}

/// A gate whose logs are in `dir`, with the Gateway's key hidden by value,
/// within `limits`.
fn gate_with(dir: &Path, limits: TestLimits) -> Arc<AppState> {
    let secrets = Secrets::default();
    secrets.hide("the-key");
    let delay = limits.delay;
    let logs = Logs::new(
        dir.to_path_buf(),
        secrets,
        Arc::new(move || {
            if !delay.is_zero() {
                std::thread::sleep(delay);
            }
            Vec::new()
        }),
    )
    .with_timeouts(limits.read, limits.export);
    Arc::new(AppState {
        logs: Arc::new(logs),
        ..gate(true)
    })
}

/// The sign-in cookie and the page's own `Sec-Fetch-Site`.
fn cookie(gate: &AppState) -> [(String, String); 2] {
    [
        (
            "cookie".to_owned(),
            format!("runvil-gateway-session={}", gate.session().value("the-key")),
        ),
        ("sec-fetch-site".to_owned(), "same-origin".to_owned()),
    ]
}

/// `GET path` from `peer` with `headers`.
fn get(path: &str, peer: &str, headers: &[(String, String)]) -> Request {
    let mut builder = Request::get(path).header("host", "127.0.0.1:8081");
    for (name, value) in headers {
        builder = builder.header(name.as_str(), value.as_str());
    }
    let mut request = builder.body(Body::empty()).unwrap();
    let peer: SocketAddr = peer.parse().unwrap();
    request.extensions_mut().insert(ConnectInfo(peer));
    request
}

/// The body of `response` as bytes.
async fn bytes(response: Response) -> Vec<u8> {
    axum::body::to_bytes(response.into_body(), 64 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec()
}

/// The body of `response` as JSON.
async fn body(response: Response) -> serde_json::Value {
    serde_json::from_slice(&bytes(response).await).unwrap()
}

fn header(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

fn logs_dir(scratch: &Scratch) -> std::path::PathBuf {
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    fs::write(
        dir.join("llama-m-8001.log"),
        "# llama-server --api-key the-key\nready\n",
    )
    .unwrap();
    fs::write(dir.join("gateway.log"), "serving\n").unwrap();
    dir
}

#[tokio::test]
async fn s21_2_key_alone_is_refused_sign_in_required() {
    let scratch = Scratch::new("s21_2_key_alone");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    for path in PATHS {
        for key in [
            header("authorization", "Bearer the-key"),
            header("x-api-key", "the-key"),
        ] {
            let answer = call(&gate, get(path, HERE, &[key])).await;
            assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{path}");
            let found = body(answer).await;
            assert_eq!(found["error"]["type"], "authentication_error");
            assert_eq!(found["error"]["code"], "sign_in_required");
            assert_eq!(
                found["error"]["message"],
                "Only the Settings page can read this: open it in a browser from the tray."
            );
        }
        // The cookie from the page itself is let in.
        let answer = call(&gate, get(path, HERE, &cookie(&gate))).await;
        assert_eq!(answer.status(), StatusCode::OK, "{path}");
        // From another computer: a bare 403 whatever is sent.
        let elsewhere = call(&gate, get(path, ELSEWHERE, &cookie(&gate))).await;
        assert_eq!(elsewhere.status(), StatusCode::FORBIDDEN);
        assert!(bytes(elsewhere).await.is_empty());
        // From another website: refused before the cookie is looked at.
        let mut cross = cookie(&gate).to_vec();
        cross.push(header("origin", "http://evil.example"));
        let refused = call(&gate, get(path, HERE, &cross)).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN);
        assert_eq!(body(refused).await["error"]["code"], "origin_not_allowed");
        // The cookie on a request the browser marks cross-site counts for
        // nothing: no credential then.
        let marked = [
            cookie(&gate)[0].clone(),
            header("sec-fetch-site", "cross-site"),
        ];
        let marked = call(&gate, get(path, HERE, &marked)).await;
        assert_eq!(marked.status(), StatusCode::UNAUTHORIZED, "{path}");
    }
}

#[tokio::test]
async fn s21_2_no_credential_401() {
    let scratch = Scratch::new("s21_2_no_credential");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    for path in PATHS {
        let answer = call(&gate, get(path, HERE, &[])).await;
        assert_eq!(answer.status(), StatusCode::UNAUTHORIZED, "{path}");
        assert_eq!(answer.headers()["www-authenticate"], "Bearer");
        let found = body(answer).await;
        assert_eq!(found["error"]["type"], "authentication_error");
        assert_eq!(found["error"]["code"], "unauthorized");
        assert_eq!(
            found["error"]["message"],
            "This route needs the Gateway's API key: send Authorization: Bearer <key>, or open the Settings page from the tray."
        );
        // A wrong key is judged by itself.
        let wrong = call(
            &gate,
            get(path, HERE, &[header("authorization", "Bearer nope")]),
        )
        .await;
        assert_eq!(wrong.status(), StatusCode::UNAUTHORIZED);
        assert_eq!(
            body(wrong).await["error"]["message"],
            "Incorrect API key provided."
        );
    }
}

#[tokio::test]
async fn s21_2_loopback_trust_never_admits() {
    let scratch = Scratch::new("s21_2_loopback_trust");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    assert!(gate.policy.trust_loopback);
    for path in PATHS {
        for headers in [
            vec![],
            vec![header("sec-fetch-site", "none")],
            vec![header("sec-fetch-site", "same-origin")],
            vec![header("origin", "http://127.0.0.1:8081")],
        ] {
            let answer = call(&gate, get(path, HERE, &headers)).await;
            assert_eq!(
                answer.status(),
                StatusCode::UNAUTHORIZED,
                "{path} {headers:?}"
            );
        }
    }
}

#[tokio::test]
async fn s21_5_s21_6_the_routes_list_and_read_with_keys_hidden() {
    let scratch = Scratch::new("s21_5_routes_read");
    let dir = logs_dir(&scratch);
    let gate = gate_with(&dir, TestLimits::SPEC);
    let listed = body(call(&gate, get("/admin/logs/sources", HERE, &cookie(&gate))).await).await;
    assert_eq!(listed["log_dir"], dir.display().to_string());
    let sources = listed["sources"].as_array().unwrap();
    assert_eq!(sources.len(), 2);
    assert_eq!(sources[0]["family"], "llama-server");
    assert_eq!(sources[1]["family"], "gateway");
    assert_eq!(listed["default_source_id"], sources[0]["id"]);
    let read = body(call(&gate, get("/admin/logs", HERE, &cookie(&gate))).await).await;
    assert_eq!(read["status"], "ok");
    assert_eq!(read["source_id"], sources[0]["id"]);
    assert_eq!(
        read["lines"],
        serde_json::json!(["# llama-server --api-key <redacted>", "ready"])
    );
    let id = sources[1]["id"].as_str().unwrap();
    let path = format!("/admin/logs?source={id}&lines=1");
    let gateway = body(call(&gate, get(&path, HERE, &cookie(&gate))).await).await;
    assert_eq!(gateway["lines"], serde_json::json!(["serving"]));
}

#[tokio::test]
async fn s21_6_lines_out_of_range_400() {
    let scratch = Scratch::new("s21_6_lines_range");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    // Whole numbers in digits only: a sign or a space is refused.
    for lines in [
        "0", "2001", "-1", "1.5", "many", "", "%2B5", "+5", "%205", "5%20",
    ] {
        let path = format!("/admin/logs?lines={lines}");
        let answer = call(&gate, get(&path, HERE, &cookie(&gate))).await;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{lines}");
        let found = body(answer).await;
        assert_eq!(found["error"]["type"], "invalid_request_error");
        assert_eq!(found["error"]["code"], "malformed_request");
    }
    for lines in ["1", "2000"] {
        let path = format!("/admin/logs?lines={lines}");
        let answer = call(&gate, get(&path, HERE, &cookie(&gate))).await;
        assert_eq!(answer.status(), StatusCode::OK, "{lines}");
    }
}

#[tokio::test]
async fn s21_9_unknown_source_404_and_no_logs_yet() {
    let scratch = Scratch::new("s21_9_unknown_source");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    let path = "/admin/logs?source=llama-server:0000000000000000";
    let answer = call(&gate, get(path, HERE, &cookie(&gate))).await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);
    let found = body(answer).await;
    assert_eq!(found["error"]["type"], "invalid_request_error");
    assert_eq!(found["error"]["code"], "log_source_not_found");
    assert_eq!(found["error"]["message"], "Unknown log source.");
    // A path is never taken for an id.
    let by_path = format!(
        "/admin/logs?source={}",
        scratch.path().join("logs").join("gateway.log").display()
    );
    let answer = call(&gate, get(&by_path, HERE, &cookie(&gate))).await;
    assert_eq!(answer.status(), StatusCode::NOT_FOUND);
    let empty = gate_with(&scratch.path().join("none"), TestLimits::SPEC);
    let answer = call(&empty, get("/admin/logs", HERE, &cookie(&empty))).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let found = body(answer).await;
    assert_eq!(found["status"], "empty");
    assert_eq!(found["reason"], "No log files have been written yet.");
    assert_eq!(found["lines"], serde_json::json!([]));
}

#[tokio::test]
async fn s21_6_s21_9_reading_past_the_time_limit_is_unreadable() {
    let scratch = Scratch::new("s21_6_time_limit");
    let slow = TestLimits {
        read: Duration::from_millis(50),
        delay: Duration::from_millis(500),
        ..TestLimits::SPEC
    };
    let gate = gate_with(&logs_dir(&scratch), slow);
    let answer = call(&gate, get("/admin/logs", HERE, &cookie(&gate))).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let found = body(answer).await;
    assert_eq!(found["status"], "unreadable");
    assert_eq!(found["reason"], "Reading the log took too long.");
    let answer = call(&gate, get("/admin/logs/sources", HERE, &cookie(&gate))).await;
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    assert_eq!(body(answer).await["error"]["type"], "server_error");
}

#[tokio::test]
async fn s21_10_headers_and_utc_file_name() {
    let scratch = Scratch::new("s21_10_headers");
    let gate = gate_with(&logs_dir(&scratch), TestLimits::SPEC);
    let before = time::OffsetDateTime::now_utc();
    let answer = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
    let after = time::OffsetDateTime::now_utc();
    assert_eq!(answer.status(), StatusCode::OK);
    let headers = answer.headers().clone();
    assert_eq!(headers["content-type"], "application/zip");
    assert_eq!(
        headers["cache-control"],
        "no-store, no-cache, must-revalidate, private"
    );
    assert_eq!(headers["pragma"], "no-cache");
    let disposition = headers["content-disposition"].to_str().unwrap().to_owned();
    let named = [before, after].map(|at| {
        format!(
            "attachment; filename=\"{}\"",
            gateway_platform::log_export_file_name(at)
        )
    });
    assert!(named.contains(&disposition), "{disposition}");
    assert_eq!(
        gateway_platform::log_export_file_name(
            time::OffsetDateTime::from_unix_timestamp(1_795_000_000).unwrap()
        ),
        "runvil-gateway-logs-20261118-110640.zip"
    );
    let zip = bytes(answer).await;
    assert_eq!(headers["content-length"], zip.len().to_string().as_str());
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let mut text = String::new();
    archive
        .by_name("llama-server/llama-m-8001.log")
        .unwrap()
        .read_to_string(&mut text)
        .unwrap();
    assert_eq!(text, "# llama-server --api-key <redacted>\nready\n");
}

#[tokio::test]
async fn s21_10_second_export_429() {
    let scratch = Scratch::new("s21_10_second_export");
    let slow = TestLimits {
        delay: Duration::from_millis(400),
        ..TestLimits::SPEC
    };
    let gate = gate_with(&logs_dir(&scratch), slow);
    let first = tokio::spawn({
        let gate = Arc::clone(&gate);
        async move { call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    let second = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
    assert_eq!(second.status(), StatusCode::TOO_MANY_REQUESTS);
    let found = body(second).await;
    assert_eq!(found["error"]["type"], "rate_limit_error");
    assert_eq!(found["error"]["code"], "log_export_running");
    assert_eq!(
        found["error"]["message"],
        "A log export is already running. Wait for it to finish and try again."
    );
    assert_eq!(first.await.unwrap().status(), StatusCode::OK);
    // Once it is done, another may start.
    let third = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
    assert_eq!(third.status(), StatusCode::OK);
}

#[tokio::test]
async fn s21_10_an_export_past_its_time_limit_fails_and_its_work_still_blocks_another() {
    let scratch = Scratch::new("s21_10_export_time_limit");
    let slow = TestLimits {
        export: Duration::from_millis(50),
        delay: Duration::from_millis(300),
        ..TestLimits::SPEC
    };
    let gate = gate_with(&logs_dir(&scratch), slow);
    let answer = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
    assert_eq!(answer.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let found = body(answer).await;
    assert_eq!(found["error"]["type"], "server_error");
    assert_eq!(found["error"]["code"], "log_export_failed");
    // Its work goes on off the request threads, so another export waits.
    let again = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
    assert_eq!(again.status(), StatusCode::TOO_MANY_REQUESTS);
    // Once that work has ended, an export may start again.
    let started = std::time::Instant::now();
    loop {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let next = call(&gate, get("/admin/logs/export", HERE, &cookie(&gate))).await;
        if next.status() != StatusCode::TOO_MANY_REQUESTS {
            assert_eq!(next.status(), StatusCode::INTERNAL_SERVER_ERROR);
            break;
        }
        assert!(started.elapsed() < Duration::from_secs(10));
    }
    // Let the last abandoned work end before the folder goes.
    tokio::time::sleep(Duration::from_millis(700)).await;
}
