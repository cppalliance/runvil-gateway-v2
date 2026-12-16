//! The relay's answers (S-17.12): Hugging Face's status, body and listed
//! headers, the `Link` header, the limits, and S-17.11's 502.

use super::KEY;
use super::Reply;
use super::Stand;
use super::body_of;
use super::call;
use super::error_of;
use super::header;
use super::hf;
use super::hf_at;
use super::hf_with;
use super::relay_path;
use super::reply;
use crate::http::registry::Credential;
use axum::http::HeaderName;
use axum::http::StatusCode;
use axum::response::Response;
use gateway_hf::test_support::relay_tag_of as tag_of;
use std::time::Duration;
use std::time::Instant;
/// An address where nothing listens: the discard port, which no test
/// binds.
const DEAD: &str = "http://127.0.0.1:9";

/// Checks `answer` is S-17.11's 502 for `kind`.
async fn unreached(answer: Response, kind: &str) {
    assert_eq!(answer.status(), StatusCode::BAD_GATEWAY, "{kind}");
    assert_eq!(header(&answer, "x-runvil-hf-upstream"), None);
    assert_eq!(
        error_of(answer).await,
        serde_json::json!({"error": {
            "message": format!("The Hugging Face address could not be reached ({kind})."),
            "type": "server_error",
            "code": "upstream_connect",
        }})
    );
}

#[tokio::test]
async fn s17_11_no_answer_is_502_with_its_kind() {
    // Nothing listens on the discard port; a port freed by this test could
    // be taken by another test's stand-in at once.
    let closed = DEAD.to_owned();
    let path = relay_path(&closed, "api/models");
    unreached(
        call(hf(&closed), "GET", &path, &[], Credential::Key).await,
        "connect error",
    )
    .await;
    // Silent: each read has its limit.
    let silent = Stand::new(|_| Reply {
        bytes: Vec::new(),
        hold: Duration::from_secs(20),
    })
    .await;
    let path = relay_path(&silent.address, "api/models");
    let hf_silent = hf_at(
        &silent.address,
        Duration::from_millis(500),
        Duration::from_secs(10),
    );
    unreached(
        call(hf_silent, "GET", &path, &[], Credential::Key).await,
        "read timeout",
    )
    .await;
    // The whole answer has its limit too (S-17.13's 30 seconds).
    let hf_total = hf_at(
        &silent.address,
        Duration::from_secs(10),
        Duration::from_millis(500),
    );
    let started = std::time::Instant::now();
    unreached(
        call(hf_total, "GET", &path, &[], Credential::Key).await,
        "read timeout",
    )
    .await;
    assert!(started.elapsed() < Duration::from_secs(5));
    // Redirected for ever.
    let looping = Stand::new(|_| reply("302 Found", "Location: /again\r\n", "")).await;
    let path = relay_path(&looping.address, "api/models");
    unreached(
        call(hf(&looping.address), "GET", &path, &[], Credential::Key).await,
        "too many redirects",
    )
    .await;
    assert_eq!(looping.heads().len(), 21);
    // Redirected to an address that cannot be asked.
    let odd = Stand::new(|_| reply("302 Found", "Location: ftp://example.com/x\r\n", "")).await;
    let path = relay_path(&odd.address, "api/models");
    unreached(
        call(hf(&odd.address), "GET", &path, &[], Credential::Key).await,
        "invalid address",
    )
    .await;
}

#[tokio::test]
async fn s17_12_s17_15_hugging_face_s_answer_passes_with_only_the_listed_headers() {
    let body = r#"{"id":"org/gated","gated":"manual","private":true}"#;
    let stand = Stand::new(move |_| {
        reply(
            "403 Forbidden",
            "Content-Type: application/json; charset=utf-8\r\n\
             ETag: \"e1\"\r\n\
             Last-Modified: Tue, 01 Jan 2030 00:00:00 GMT\r\n\
             Cache-Control: private, max-age=10\r\n\
             X-Repo-Commit: abc\r\n\
             X-Linked-Etag: \"l1\"\r\n\
             X-Linked-Size: 12\r\n\
             X-Error-Code: GatedRepo\r\n\
             X-Error-Message: Access to this repo is restricted.\r\n\
             X-Total-Count: 3\r\n\
             Set-Cookie: hf=1; Path=/\r\n\
             Access-Control-Allow-Origin: *\r\n\
             Content-Disposition: attachment\r\n\
             Strict-Transport-Security: max-age=1\r\n\
             Content-Security-Policy: default-src *\r\n\
             X-Other: 1\r\n",
            body,
        )
    })
    .await;
    let path = relay_path(&stand.address, "api/models/org/gated");
    let answer = call(hf(&stand.address), "GET", &path, &[], Credential::Cookie).await;
    // Hugging Face's own refusal, not the Gateway's.
    assert_eq!(answer.status(), StatusCode::FORBIDDEN);
    let mut names: Vec<&str> = answer.headers().keys().map(HeaderName::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "cache-control",
            "content-security-policy",
            "content-type",
            "etag",
            "last-modified",
            "referrer-policy",
            "x-content-type-options",
            "x-error-code",
            "x-error-message",
            "x-frame-options",
            "x-linked-etag",
            "x-linked-size",
            "x-repo-commit",
            "x-runvil-hf-upstream",
            "x-total-count",
        ]
    );
    assert_eq!(header(&answer, "x-runvil-hf-upstream"), Some("1"));
    assert_eq!(
        header(&answer, "content-type"),
        Some("application/json; charset=utf-8")
    );
    assert_eq!(
        header(&answer, "cache-control"),
        Some("private, max-age=10")
    );
    assert_eq!(header(&answer, "x-error-code"), Some("GatedRepo"));
    // The Gateway's own protections: nothing relayed runs on its address.
    assert_eq!(header(&answer, "x-content-type-options"), Some("nosniff"));
    assert_eq!(
        header(&answer, "content-security-policy"),
        Some("sandbox; default-src 'none'")
    );
    assert_eq!(header(&answer, "x-frame-options"), Some("DENY"));
    assert_eq!(header(&answer, "referrer-policy"), Some("no-referrer"));
    assert_eq!(body_of(answer).await, body.as_bytes());
}

#[tokio::test]
async fn s17_12_the_link_header_uses_the_request_s_host() {
    let stand = Stand::new(|head| {
        let base = head
            .split("\r\n")
            .find(|line| line.to_ascii_lowercase().starts_with("host:"))
            .unwrap()["host:".len()..]
            .trim()
            .to_owned();
        reply(
            "200 OK",
            &format!(
                "Link: <http://{base}/api/models?cursor=2>; rel=\"next\"\r\nLink: </api/models?cursor=0>; rel=\"first\"\r\n"
            ),
            "[]",
        )
    })
    .await;
    let path = relay_path(&stand.address, "api/models");
    let answer = call(
        hf(&stand.address),
        "GET",
        &path,
        &[("host", "127.0.0.1:8081")],
        Credential::Key,
    )
    .await;
    let relay = format!(
        "http://127.0.0.1:8081/admin/hf/relay/{}",
        tag_of(&KEY, &stand.address)
    );
    assert_eq!(
        header(&answer, "link"),
        Some(
            format!(
                "<{relay}/api/models?cursor=2>; rel=\"next\", <{relay}/api/models?cursor=0>; rel=\"first\""
            )
            .as_str()
        )
    );
    // No Host: no Link.
    let answer = call(hf(&stand.address), "GET", &path, &[], Credential::Key).await;
    assert_eq!(answer.status(), StatusCode::OK);
    assert_eq!(header(&answer, "link"), None);
}

#[tokio::test]
async fn s17_12_the_answer_streams_and_is_cut_when_it_stalls_or_runs_out_of_time() {
    let stand = Stand::new(|_| Reply {
        bytes: b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nhello".to_vec(),
        hold: Duration::from_secs(20),
    })
    .await;
    let path = relay_path(&stand.address, "resolve/main/big.gguf");
    for hf in [
        hf_at(
            &stand.address,
            Duration::from_millis(500),
            Duration::from_secs(10),
        ),
        hf_at(
            &stand.address,
            Duration::from_secs(10),
            Duration::from_millis(700),
        ),
    ] {
        let started = std::time::Instant::now();
        let answer = call(hf, "GET", &path, &[], Credential::Key).await;
        assert_eq!(answer.status(), StatusCode::OK);
        assert_eq!(header(&answer, "x-runvil-hf-upstream"), Some("1"));
        let read = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
        assert!(read.is_err());
        assert!(started.elapsed() < Duration::from_secs(5));
    }
}

#[tokio::test]
async fn s17_11_s17_12_a_caller_that_reads_nothing_is_cut_off_at_the_whole_limit() {
    let stand = Stand::new(|_| Reply {
        bytes: b"HTTP/1.1 200 OK\r\nContent-Length: 1000000\r\n\r\nhello".to_vec(),
        hold: Duration::from_secs(20),
    })
    .await;
    let path = relay_path(&stand.address, "resolve/main/big.gguf");
    let started = Instant::now();
    let limit = Duration::from_millis(700);
    let answer = call(
        hf_at(&stand.address, Duration::from_secs(10), limit),
        "GET",
        &path,
        &[],
        Credential::Key,
    )
    .await;
    assert_eq!(answer.status(), StatusCode::OK);
    // The caller reads nothing, yet the Gateway closes Hugging Face's
    // connection at the limit.
    let closed = stand.closed_within(Duration::from_secs(5)).await;
    assert_eq!(closed.len(), 1, "Hugging Face's connection was left open");
    let after = closed[0] - started;
    assert!(
        after >= limit && after < Duration::from_secs(3),
        "{after:?}"
    );
    // What the caller reads then ends in an error, never as a whole answer.
    let read = axum::body::to_bytes(answer.into_body(), usize::MAX).await;
    assert!(read.is_err());
}

#[tokio::test]
async fn s17_11_the_connect_limit_ends_a_connection_that_does_not_come() {
    // Windows answers a closed port on this computer only after about 2
    // seconds, so a shorter connect limit runs out first; elsewhere the
    // refusal comes at once.
    let closed = DEAD.to_owned();
    let path = relay_path(&closed, "api/models");
    let hf = hf_with(
        &closed,
        Duration::from_millis(200),
        Duration::from_secs(10),
        Duration::from_secs(10),
    );
    let kind = if cfg!(windows) {
        "connect timeout"
    } else {
        "connect error"
    };
    unreached(call(hf, "GET", &path, &[], Credential::Key).await, kind).await;
}

#[tokio::test]
async fn s17_12_a_head_answer_passes_only_the_listed_headers() {
    let stand = Stand::new(|_| {
        reply(
            "200 OK",
            "Content-Type: application/octet-stream\r\n\
             ETag: \"e1\"\r\n\
             X-Linked-Size: 5000\r\n\
             X-Repo-Commit: abc\r\n\
             Set-Cookie: hf=1; Path=/\r\n\
             Accept-Ranges: bytes\r\n\
             Location: https://elsewhere.example/\r\n",
            "",
        )
    })
    .await;
    let path = relay_path(&stand.address, "org/repo/resolve/main/model.gguf");
    let answer = call(hf(&stand.address), "HEAD", &path, &[], Credential::Key).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let mut names: Vec<&str> = answer.headers().keys().map(HeaderName::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "content-security-policy",
            "content-type",
            "etag",
            "referrer-policy",
            "x-content-type-options",
            "x-frame-options",
            "x-linked-size",
            "x-repo-commit",
            "x-runvil-hf-upstream",
        ]
    );
    assert!(stand.heads()[0].starts_with("HEAD /org/repo/resolve/main/model.gguf "));
}

#[tokio::test]
async fn s17_12_a_host_that_is_not_a_plain_host_gives_no_link() {
    let stand = Stand::new(|_| {
        reply(
            "200 OK",
            "Link: </api/models?cursor=2>; rel=\"next\"\r\n",
            "[]",
        )
    })
    .await;
    let path = relay_path(&stand.address, "api/models");
    for host in [
        "evil.example>; rel=\"x\", <http://evil.example",
        "a b",
        "a,b",
        "a\"b",
        "127.0.0.1:8081/x",
        "user@127.0.0.1:8081",
        "127.0.0.1:port",
    ] {
        let answer = call(
            hf(&stand.address),
            "GET",
            &path,
            &[("host", host)],
            Credential::Key,
        )
        .await;
        assert_eq!(answer.status(), StatusCode::OK, "{host}");
        assert_eq!(header(&answer, "link"), None, "{host}");
    }
    let answer = call(
        hf(&stand.address),
        "GET",
        &path,
        &[("host", "[::1]:8081")],
        Credential::Key,
    )
    .await;
    assert_eq!(
        header(&answer, "link"),
        Some(
            format!(
                "<http://[::1]:8081/admin/hf/relay/{}/api/models?cursor=2>; rel=\"next\"",
                tag_of(&KEY, &stand.address)
            )
            .as_str()
        )
    );
}
