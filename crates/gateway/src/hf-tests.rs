use super::Hf;
use super::LIMIT;
use super::upstream::Purpose;
use super::upstream::pass_on;
use super::upstream::refused;
use crate::download::hub;
use crate::download::hub::Hub;
use crate::download::list::ListError;
use crate::download::list::list;
use crate::http::registry::Credential;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::response::Response;
use serde_json::Value;
use serde_json::json;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
fn hf() -> Hf {
    Hf::new(
        "http://127.0.0.1:9".to_owned(),
        super::OwnToken::new(Some("owner-token".to_owned())),
        std::path::PathBuf::new(),
    )
    .unwrap()
}

fn headers(token: &[u8]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert("x-runvil-hf-token", HeaderValue::from_bytes(token).unwrap());
    headers
}

fn message(error: &crate::http::error::ApiError) -> String {
    error.object()["message"].as_str().unwrap().to_owned()
}

#[test]
fn s17_5_s3_8_the_token_is_the_caller_s_then_the_owner_s_for_the_cookie_only() {
    let hf = hf();
    let none = HeaderMap::new();
    let cookie = Some(&Credential::Cookie);
    let key = Some(&Credential::Key);
    assert_eq!(
        hf.token(&none, cookie).unwrap().as_deref(),
        Some("owner-token")
    );
    assert_eq!(hf.token(&none, key).unwrap(), None);
    assert_eq!(hf.token(&none, None).unwrap(), None);
    let own = headers(b"  caller  ");
    assert_eq!(hf.token(&own, key).unwrap().as_deref(), Some("caller"));
    assert_eq!(hf.token(&own, cookie).unwrap().as_deref(), Some("caller"));
    // Empty counts as not sent.
    let empty = headers(b"   ");
    assert_eq!(hf.token(&empty, key).unwrap(), None);
    assert_eq!(
        hf.token(&empty, cookie).unwrap().as_deref(),
        Some("owner-token")
    );
    let longest = "t".repeat(512);
    assert_eq!(
        hf.token(&headers(longest.as_bytes()), key)
            .unwrap()
            .as_deref(),
        Some(longest.as_str())
    );
    for bad in [&b"t".repeat(513)[..], b"\xff\xfe"] {
        let error = hf.token(&headers(bad), cookie).unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_REQUEST);
        assert_eq!(error.object()["code"], json!("malformed_request"));
        assert_eq!(
            message(&error),
            "The X-Runvil-HF-Token header must be text of at most 512 characters."
        );
    }
}

#[test]
fn s10_30_s18_13_whose_token_a_load_s_download_uses() {
    use super::Whose;
    use crate::download::list::Advice;
    let own = super::OwnToken::new(Some("owner-token".to_owned()));
    let none = HeaderMap::new();
    let cookie = Some(&Credential::Cookie);
    let key = Some(&Credential::Key);
    let caller = headers(b"  caller-token  ");
    // The caller's header wins, for the key and the cookie alike.
    for credential in [key, cookie, None] {
        let whose = Whose::of(&caller, credential).unwrap();
        assert_eq!(whose, Whose::Caller("caller-token".to_owned()));
        assert_eq!(whose.token(&own).as_deref(), Some("caller-token"));
        assert_eq!(whose.advice(), Advice::Header);
    }
    // Else the Gateway's own for the cookie, read when used (S-2.25).
    let whose = Whose::of(&none, cookie).unwrap();
    assert_eq!(whose, Whose::Own);
    own.set(Some("applied-token".to_owned()));
    assert_eq!(whose.token(&own).as_deref(), Some("applied-token"));
    assert_eq!(whose.advice(), Advice::Settings);
    // Else none, also with an empty header.
    for credential in [key, None] {
        assert_eq!(Whose::of(&none, credential).unwrap(), Whose::Nobody);
        assert_eq!(
            Whose::of(&headers(b"   "), credential).unwrap(),
            Whose::Nobody
        );
    }
    assert_eq!(Whose::Nobody.token(&own), None);
    let error = Whose::of(&headers(&b"t".repeat(513)), key).unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_REQUEST);
    // Never shown (S-3.15).
    let shown = format!("{:?}", Whose::of(&caller, key).unwrap());
    assert!(!shown.contains("caller-token"), "{shown}");
}

#[test]
fn s17_13_s17_14_calls_to_hugging_face_have_a_30_second_limit() {
    assert_eq!(LIMIT, Duration::from_secs(30));
    assert_eq!(hf().limit, LIMIT);
}

/// A server on this computer that sends every request `answer`, then
/// closes the connection, or holds it open (sending nothing more) when
/// `hold`; its address.
pub(super) async fn serving(answer: Vec<u8>, hold: bool) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut kept = Vec::new();
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let _ = socket.write_all(&answer).await;
            if hold {
                kept.push(socket);
            } else {
                let _ = socket.shutdown().await;
            }
        }
    });
    address
}

pub(super) fn http(status: &str, content_type: &str, body: &[u8]) -> Vec<u8> {
    let mut answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(body);
    answer
}

/// The answer to `GET <address>/api/models` within `limit` and `max_body`.
async fn ask(address: &str, limit: Duration, max_body: usize) -> (StatusCode, HeaderMap, Vec<u8>) {
    let hub = Hub::new(address, None).unwrap();
    let url = format!("{address}/api/models");
    let response: Response = pass_on(&hub, &url, limit, max_body, Purpose::Search).await;
    let status = response.status();
    let headers = response.headers().clone();
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap()
        .to_vec();
    (status, headers, body)
}

fn error_of(body: &[u8]) -> (String, String) {
    let value: Value = serde_json::from_slice(body).unwrap();
    (
        value["error"]["code"].as_str().unwrap().to_owned(),
        value["error"]["message"].as_str().unwrap().to_owned(),
    )
}

#[tokio::test]
async fn s17_13_s3_13_hugging_face_s_answer_keeps_its_content_type_and_is_never_sniffed() {
    let body = br#"[{"id":"a/b","gated":"manual","private":false}]"#;
    // Its own `Content-Type` comes back (S-17.13); `nosniff` keeps a
    // browser from reading it as anything else.
    let address = serving(
        http("200 OK", "application/json; charset=utf-8; x=1", body),
        false,
    )
    .await;
    let (status, headers, passed) = ask(&address, LIMIT, 1024).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(passed, body);
    assert_eq!(
        headers.get("content-type").unwrap(),
        "application/json; charset=utf-8; x=1"
    );
    assert_eq!(
        headers.get("content-length").unwrap(),
        &body.len().to_string()
    );
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(
        headers.get("content-security-policy").unwrap(),
        crate::web::CONTENT_SECURITY_POLICY
    );
    assert_eq!(headers.get("x-frame-options").unwrap(), "DENY");
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
}

#[tokio::test]
async fn s17_13_a_body_that_stalls_hits_the_30_second_limit() {
    // The headers come, then the body stops part-way.
    let mut stalled = http("200 OK", "application/json", b"[1,2,3]");
    stalled.truncate(stalled.len() - 3);
    let address = serving(stalled, true).await;
    let started = Instant::now();
    let (status, _, body) = ask(&address, Duration::from_secs(1), 1024).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        error_of(&body),
        (
            "upstream_transport".to_owned(),
            "Hugging Face did not answer within 1 seconds".to_owned()
        )
    );
}

#[tokio::test]
async fn s17_3_s17_17_the_file_list_has_15_seconds_to_connect_and_60_for_each_read() {
    assert_eq!(hub::CONNECT_TIMEOUT, Duration::from_secs(15));
    assert_eq!(hub::READ_TIMEOUT, Duration::from_secs(60));
    // A page whose body stalls is ended by the read limit (here 1 second).
    let mut stalled = http("200 OK", "application/json", br#"[{"type":"file"}]"#);
    stalled.truncate(stalled.len() - 4);
    let address = serving(stalled, true).await;
    let client = hub::client_with(Duration::from_secs(1), Duration::from_secs(1)).unwrap();
    let hub = Hub::with_client(client, &address, None);
    let started = Instant::now();
    let error = list(&hub, "a", "b").await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    let ListError::NoAnswer(text) = &error else {
        panic!("{error:?}");
    };
    assert!(text.starts_with("contacting Hugging Face: "), "{text}");
    let answer = super::routes::list_refused("a/b", &error);
    assert_eq!(answer.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(answer.object()["code"], json!("model_lookup_failed"));
}

#[test]
fn s3_15_a_hub_never_shows_its_token() {
    let hub = Hub::new("http://127.0.0.1:9", Some("secret-token")).unwrap();
    let shown = format!("{hub:?}");
    assert!(!shown.contains("secret-token"), "{shown}");
    assert!(shown.contains("<hidden>"), "{shown}");
    let shown = format!("{:?}", hf());
    assert!(!shown.contains("owner-token"), "{shown}");
}

#[tokio::test]
async fn s17_13_a_silent_huge_or_broken_answer_is_an_error_answer() {
    // Silent: the limit ends the call.
    let silent = serving(Vec::new(), true).await;
    let started = Instant::now();
    let (status, _, body) = ask(&silent, Duration::from_secs(1), 1024).await;
    assert!(started.elapsed() < Duration::from_secs(10));
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(
        error_of(&body),
        (
            "upstream_transport".to_owned(),
            "Hugging Face did not answer within 1 seconds".to_owned()
        )
    );
    // Larger than the limit: never read whole.
    let huge = format!("[{}]", "1,".repeat(5000) + "1");
    let address = serving(http("200 OK", "application/json", huge.as_bytes()), false).await;
    let (status, _, body) = ask(&address, LIMIT, 1024).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert_eq!(error_of(&body).0, "upstream_protocol");
    assert_eq!(
        error_of(&body).1,
        "Hugging Face's answer is larger than 1024 bytes"
    );
    // Not JSON.
    for broken in [&b"<html>"[..], b"[1,", b""] {
        let address = serving(http("200 OK", "application/json", broken), false).await;
        let (status, _, body) = ask(&address, LIMIT, 1024).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
        assert_eq!(
            error_of(&body),
            (
                "upstream_protocol".to_owned(),
                "Hugging Face's answer is not JSON".to_owned()
            )
        );
    }
    // Nobody there.
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let (status, _, body) = ask(&gone, LIMIT, 1024).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let (code, text) = error_of(&body);
    assert_eq!(code, "upstream_transport");
    assert!(
        text.starts_with("Hugging Face could not be reached: "),
        "{text}"
    );
}

#[test]
fn s17_13_refusals_become_the_contract_s_upstream_errors() {
    let long = "x".repeat(5000);
    let error = refused(404, long.as_bytes());
    assert_eq!(error.status(), StatusCode::NOT_FOUND);
    assert_eq!(error.object()["code"], json!("upstream_client_error"));
    assert_eq!(error.object()["type"], json!("invalid_request_error"));
    assert_eq!(
        message(&error),
        format!("Hugging Face answered 404: {}", "x".repeat(2000))
    );
    let error = refused(429, b"slow down");
    assert_eq!(error.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error.object()["code"], json!("upstream_rate_limited"));
    assert_eq!(message(&error), "Hugging Face answered 429: slow down");
    let error = refused(503, b"");
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.object()["code"], json!("upstream_error"));
    assert_eq!(message(&error), "Hugging Face answered 503");
    let error = refused(304, b"");
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.object()["code"], json!("upstream_protocol"));
    // Characters, not bytes, and never a broken one.
    let error = refused(400, "é".repeat(3000).as_bytes());
    assert_eq!(message(&error).chars().filter(|c| *c == 'é').count(), 2000);
}

#[test]
fn s17_17_hugging_face_s_refusals_are_read_as_its_own_client_reads_them() {
    let refusal = |status: u16, code: Option<&str>, message: Option<&str>| ListError::Refused {
        status: reqwest::StatusCode::from_u16(status).unwrap(),
        error_code: code.map(str::to_owned),
        error_message: message.map(str::to_owned),
    };
    let answer = |error: &ListError| {
        let error = super::routes::list_refused("a/b", error);
        (error.status().as_u16(), error.object()["code"].clone())
    };
    let not_found = (404, json!("model_not_found"));
    let denied = (403, json!("model_access_denied"));
    assert_eq!(answer(&refusal(401, Some("RepoNotFound"), None)), not_found);
    assert_eq!(
        answer(&refusal(404, Some("RevisionNotFound"), None)),
        not_found
    );
    assert_eq!(
        answer(&refusal(404, Some("EntryNotFound"), None)),
        not_found
    );
    assert_eq!(
        answer(&refusal(401, None, Some("Repository not found"))),
        not_found
    );
    assert_eq!(
        answer(&refusal(401, Some("GatedRepo"), Some("restricted"))),
        denied
    );
    assert_eq!(answer(&refusal(403, None, None)), denied);
    assert_eq!(
        answer(&refusal(
            401,
            None,
            Some("Invalid credentials in Authorization header")
        )),
        (401, json!("upstream_client_error"))
    );
    assert_eq!(
        answer(&refusal(400, None, None)),
        (400, json!("upstream_client_error"))
    );
    assert_eq!(
        answer(&refusal(500, None, None)),
        (502, json!("model_lookup_failed"))
    );
    let error = super::routes::list_refused("a/b", &refusal(410, None, None));
    assert_eq!(message(&error), "Hugging Face answered 410 for a/b");
    let error = super::routes::list_refused(
        "a/b",
        &ListError::NoAnswer("contacting Hugging Face: gone".to_owned()),
    );
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(
        message(&error),
        "Could not list the versions of a/b: contacting Hugging Face: gone"
    );
}
