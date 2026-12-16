use super::tests::{LIMIT, http, serving};
use super::{MAX_CARD, UpstreamAnswer, card};
use crate::error::HfError;
use crate::hub::Hub;
use std::time::{Duration, Instant};
use tokio::net::TcpListener;

async fn ask(address: &str, limit: Duration, max: usize) -> Result<UpstreamAnswer, HfError> {
    let hub = Hub::new(address, None).unwrap();
    let url = format!("{address}/a/b/raw/main/README.md");
    card(&hub, &url, limit, max).await
}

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
async fn s17_14_a_card_comes_back_as_markdown() {
    let text = "---\nlicense: mit\n---\n# Card <script>x</script>\n";
    let address = serving(
        http("200 OK", "text/plain; charset=utf-8", text.as_bytes()),
        false,
    )
    .await;
    let answer = ask(&address, LIMIT, MAX_CARD).await.unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, text.as_bytes());
    assert_eq!(answer.content_type.unwrap(), "text/markdown; charset=utf-8");
}

#[tokio::test]
async fn s17_14_a_longer_card_is_cut_there() {
    let long = "abcdefghij".repeat(20);
    let address = serving(http("200 OK", "text/plain", long.as_bytes()), false).await;
    let answer = ask(&address, LIMIT, 64).await.unwrap();
    assert_eq!(answer.status, 200);
    assert_eq!(answer.body, &long.as_bytes()[..64]);
    let address = serving(http("200 OK", "text/plain", &long.as_bytes()[..64]), false).await;
    let exact = ask(&address, LIMIT, 64).await.unwrap();
    assert_eq!(exact.body, &long.as_bytes()[..64]);
}

#[tokio::test]
async fn s17_14_a_repo_without_a_card_answers_404_with_an_empty_body() {
    let missing = raw(
        "404 Not Found",
        "Content-Type: text/plain\r\nX-Error-Code: EntryNotFound\r\n",
        b"Entry not found",
    );
    let address = serving(missing, false).await;
    let answer = ask(&address, LIMIT, MAX_CARD).await.unwrap();
    assert_eq!(answer.status, 404);
    assert!(answer.body.is_empty());
    assert!(answer.content_type.is_none());
}

#[tokio::test]
async fn s17_14_s17_13_refusals_and_silence_are_answered_as_the_search_s() {
    let missing_repo = raw(
        "401 Unauthorized",
        "Content-Type: application/json\r\nX-Error-Code: RepoNotFound\r\n",
        br#"{"error":"Repository not found"}"#,
    );
    let address = serving(missing_repo, false).await;
    let err = ask(&address, LIMIT, MAX_CARD).await.unwrap_err();
    assert!(matches!(
        err,
        HfError::UpstreamClientError { status: 401, .. }
    ));
    assert_eq!(
        err.to_string(),
        r#"Hugging Face answered 401: {"error":"Repository not found"}"#
    );

    let revision = raw(
        "404 Not Found",
        "X-Error-Code: RevisionNotFound\r\n",
        b"Invalid rev id: main",
    );
    let address = serving(revision, false).await;
    let err = ask(&address, LIMIT, MAX_CARD).await.unwrap_err();
    assert!(matches!(
        err,
        HfError::UpstreamClientError { status: 404, .. }
    ));

    let address = serving(http("429 Too Many Requests", "text/plain", b"later"), false).await;
    assert!(matches!(
        ask(&address, LIMIT, MAX_CARD).await.unwrap_err(),
        HfError::UpstreamRateLimited { .. }
    ));

    let address = serving(
        http("503 Service Unavailable", "text/plain", b"later"),
        false,
    )
    .await;
    assert!(matches!(
        ask(&address, LIMIT, MAX_CARD).await.unwrap_err(),
        HfError::UpstreamServerError { .. }
    ));

    let mut stalled = http("200 OK", "text/plain", b"# A card");
    stalled.truncate(stalled.len() - 3);
    for answer in [Vec::new(), stalled] {
        let address = serving(answer, true).await;
        let started = Instant::now();
        let err = ask(&address, Duration::from_secs(1), MAX_CARD)
            .await
            .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(10));
        assert!(matches!(err, HfError::UpstreamTransport { .. }));
        assert_eq!(
            err.to_string(),
            "Hugging Face did not answer within 1 seconds"
        );
    }

    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let err = ask(&gone, LIMIT, MAX_CARD).await.unwrap_err();
    assert!(matches!(err, HfError::UpstreamTransport { .. }));
    assert!(
        err.to_string()
            .starts_with("Hugging Face could not be reached: "),
        "{err}"
    );
}
