use super::LIMIT;
use super::MAX_CARD;
use super::card;
use super::tests::http;
use super::tests::serving;
use crate::download::hub::Hub;
use axum::http::HeaderMap;
use axum::http::StatusCode;
use serde_json::Value;
use std::time::Duration;
use std::time::Instant;
use tokio::net::TcpListener;
/// The answer to the card at `<address>/a/b/raw/main/README.md` within
/// `limit`, cut at `max` bytes.
async fn ask(address: &str, limit: Duration, max: usize) -> (StatusCode, HeaderMap, Vec<u8>) {
    let hub = Hub::new(address, None).unwrap();
    let url = format!("{address}/a/b/raw/main/README.md");
    let response = card(&hub, &url, limit, max).await;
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

/// A raw answer with `status` and the extra header lines `extra`.
fn raw(status: &str, extra: &str, body: &[u8]) -> Vec<u8> {
    let mut answer = format!(
        "HTTP/1.1 {status}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(body);
    answer
}

#[test]
fn s17_14_a_card_is_cut_at_1_mib() {
    assert_eq!(MAX_CARD, 1_048_576);
}

#[tokio::test]
async fn s17_14_s3_13_a_card_comes_back_as_markdown_never_sniffed() {
    let text = "---\nlicense: mit\n---\n# Card <script>x</script>\n";
    let address = serving(
        http("200 OK", "text/plain; charset=utf-8", text.as_bytes()),
        false,
    )
    .await;
    let (status, headers, body) = ask(&address, LIMIT, MAX_CARD).await;
    assert_eq!(status, StatusCode::OK);
    // Passed on as it is: the page cleans it (S-3.14).
    assert_eq!(body, text.as_bytes());
    assert_eq!(
        headers.get("content-type").unwrap(),
        "text/markdown; charset=utf-8"
    );
    assert_eq!(
        headers.get("content-length").unwrap(),
        &text.len().to_string()
    );
    assert_eq!(headers.get("x-content-type-options").unwrap(), "nosniff");
    assert_eq!(
        headers.get("content-security-policy").unwrap(),
        crate::web::CONTENT_SECURITY_POLICY
    );
    assert_eq!(headers.get("cache-control").unwrap(), "no-store");
}

#[tokio::test]
async fn s17_14_a_longer_card_is_cut_there() {
    let long = "abcdefghij".repeat(20);
    let address = serving(http("200 OK", "text/plain", long.as_bytes()), false).await;
    let (status, headers, body) = ask(&address, LIMIT, 64).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, &long.as_bytes()[..64]);
    assert_eq!(headers.get("content-length").unwrap(), "64");
    // Exactly the limit is not cut.
    let address = serving(http("200 OK", "text/plain", &long.as_bytes()[..64]), false).await;
    let (_, _, body) = ask(&address, LIMIT, 64).await;
    assert_eq!(body, &long.as_bytes()[..64]);
}

#[tokio::test]
async fn s17_14_a_repo_without_a_card_answers_404_with_an_empty_body() {
    let missing = raw(
        "404 Not Found",
        "Content-Type: text/plain\r\nX-Error-Code: EntryNotFound\r\n",
        b"Entry not found",
    );
    let address = serving(missing, false).await;
    let (status, headers, body) = ask(&address, LIMIT, MAX_CARD).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.is_empty());
    assert_eq!(headers.get("content-length").unwrap(), "0");
    assert_eq!(headers.get("content-type"), None);
}

#[tokio::test]
async fn s17_14_s17_13_refusals_and_silence_are_answered_as_the_search_s() {
    // A missing repo: Hugging Face's own 401, kept as a 4xx.
    let missing_repo = raw(
        "401 Unauthorized",
        "Content-Type: application/json\r\nX-Error-Code: RepoNotFound\r\n",
        br#"{"error":"Repository not found"}"#,
    );
    let address = serving(missing_repo, false).await;
    let (status, _, body) = ask(&address, LIMIT, MAX_CARD).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(
        error_of(&body),
        (
            "upstream_client_error".to_owned(),
            r#"Hugging Face answered 401: {"error":"Repository not found"}"#.to_owned()
        )
    );
    // A missing revision is a refusal too, not "no card".
    let revision = raw(
        "404 Not Found",
        "X-Error-Code: RevisionNotFound\r\n",
        b"Invalid rev id: main",
    );
    let address = serving(revision, false).await;
    let (status, _, body) = ask(&address, LIMIT, MAX_CARD).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert_eq!(error_of(&body).0, "upstream_client_error");
    for (answer, status, code) in [
        ("429 Too Many Requests", 429, "upstream_rate_limited"),
        ("503 Service Unavailable", 502, "upstream_error"),
    ] {
        let address = serving(http(answer, "text/plain", b"later"), false).await;
        let (got, _, body) = ask(&address, LIMIT, MAX_CARD).await;
        assert_eq!(got.as_u16(), status, "{answer}");
        assert_eq!(error_of(&body).0, code, "{answer}");
    }
    // Silent, or stalled part-way: the limit ends the call.
    let mut stalled = http("200 OK", "text/plain", b"# A card");
    stalled.truncate(stalled.len() - 3);
    for answer in [Vec::new(), stalled] {
        let address = serving(answer, true).await;
        let started = Instant::now();
        let (status, _, body) = ask(&address, Duration::from_secs(1), MAX_CARD).await;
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
    // Nobody there.
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let (status, _, body) = ask(&gone, LIMIT, MAX_CARD).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let (code, text) = error_of(&body);
    assert_eq!(code, "upstream_transport");
    assert!(
        text.starts_with("Hugging Face could not be reached: "),
        "{text}"
    );
}
