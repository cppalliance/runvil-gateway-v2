use super::{UpstreamAnswer, fetch_json, refused};
use crate::error::HfError;
use crate::hub::{self, Hub};
use crate::list::list;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

pub(super) const LIMIT: Duration = Duration::from_secs(30);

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

async fn ask(address: &str, limit: Duration, max_body: usize) -> Result<UpstreamAnswer, HfError> {
    let hub = Hub::new(address, None).unwrap();
    let url = format!("{address}/api/models");
    fetch_json(&hub, &url, limit, max_body).await
}

#[tokio::test]
async fn s17_13_hugging_face_s_answer_keeps_its_content_type_and_body() {
    let body = br#"[{"id":"a/b","gated":"manual","private":false}]"#;
    let address = serving(
        http("200 OK", "application/json; charset=utf-8; x=1", body),
        false,
    )
    .await;
    let answer = ask(&address, LIMIT, 1024).await.unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, body);
    assert_eq!(
        answer.content_type.unwrap(),
        "application/json; charset=utf-8; x=1"
    );
}

#[tokio::test]
async fn s17_13_a_body_that_stalls_hits_the_30_second_limit() {
    let mut stalled = http("200 OK", "application/json", b"[1,2,3]");
    stalled.truncate(stalled.len() - 3);
    let address = serving(stalled, true).await;
    let started = Instant::now();
    let err = ask(&address, Duration::from_secs(1), 1024)
        .await
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(matches!(err, HfError::UpstreamTransport { .. }), "{err:?}");
    assert_eq!(
        err.to_string(),
        "Hugging Face did not answer within 1 seconds"
    );
}

#[tokio::test]
async fn s17_3_s17_17_the_file_list_has_15_seconds_to_connect_and_60_for_each_read() {
    assert_eq!(hub::CONNECT_TIMEOUT, Duration::from_secs(15));
    assert_eq!(hub::READ_TIMEOUT, Duration::from_secs(60));
    let mut stalled = http("200 OK", "application/json", br#"[{"type":"file"}]"#);
    stalled.truncate(stalled.len() - 4);
    let address = serving(stalled, true).await;
    let client = hub::client_with(Duration::from_secs(1), Duration::from_secs(1)).unwrap();
    let hub = Hub::with_client(client, &address, None);
    let started = Instant::now();
    let error = list(&hub, "a", "b").await.unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(matches!(error, HfError::ListNoAnswer { .. }), "{error:?}");
    assert!(
        error.to_string().starts_with("contacting Hugging Face: "),
        "{error}"
    );
}

#[test]
fn s3_15_a_hub_never_shows_its_token() {
    let hub = Hub::new("http://127.0.0.1:9", Some("secret-token")).unwrap();
    let shown = format!("{hub:?}");
    assert!(!shown.contains("secret-token"), "{shown}");
    assert!(shown.contains("<hidden>"), "{shown}");
}

#[tokio::test]
async fn s17_13_a_silent_huge_or_broken_answer_is_an_error_answer() {
    let silent = serving(Vec::new(), true).await;
    let started = Instant::now();
    let err = ask(&silent, Duration::from_secs(1), 1024)
        .await
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(10));
    assert!(matches!(err, HfError::UpstreamTransport { .. }));
    assert_eq!(
        err.to_string(),
        "Hugging Face did not answer within 1 seconds"
    );

    let huge = format!("[{}]", "1,".repeat(5000) + "1");
    let address = serving(http("200 OK", "application/json", huge.as_bytes()), false).await;
    let err = ask(&address, LIMIT, 1024).await.unwrap_err();
    assert!(matches!(err, HfError::UpstreamProtocol { .. }));
    assert_eq!(
        err.to_string(),
        "Hugging Face's answer is larger than 1024 bytes"
    );

    for broken in [&b"<html>"[..], b"[1,", b""] {
        let address = serving(http("200 OK", "application/json", broken), false).await;
        let err = ask(&address, LIMIT, 1024).await.unwrap_err();
        assert!(matches!(err, HfError::UpstreamProtocol { .. }));
        assert_eq!(err.to_string(), "Hugging Face's answer is not JSON");
    }

    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let err = ask(&gone, LIMIT, 1024).await.unwrap_err();
    assert!(matches!(err, HfError::UpstreamTransport { .. }));
    assert!(
        err.to_string()
            .starts_with("Hugging Face could not be reached: "),
        "{err}"
    );
}

#[test]
fn s17_13_refusals_become_the_contract_s_upstream_errors() {
    let long = "x".repeat(5000);
    let error = refused(404, long.as_bytes());
    assert!(matches!(
        error,
        HfError::UpstreamClientError { status: 404, .. }
    ));
    assert_eq!(
        error.to_string(),
        format!("Hugging Face answered 404: {}", "x".repeat(2000))
    );
    let error = refused(429, b"slow down");
    assert!(matches!(error, HfError::UpstreamRateLimited { .. }));
    assert_eq!(error.to_string(), "Hugging Face answered 429: slow down");
    let error = refused(503, b"");
    assert!(matches!(error, HfError::UpstreamServerError { .. }));
    assert_eq!(error.to_string(), "Hugging Face answered 503");
    let error = refused(304, b"");
    assert!(matches!(error, HfError::UpstreamProtocol { .. }));
    let error = refused(400, "é".repeat(3000).as_bytes());
    assert_eq!(
        error.to_string().chars().filter(|c| *c == 'é').count(),
        2000
    );
}
