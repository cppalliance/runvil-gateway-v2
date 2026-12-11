use super::Checked;
use super::Checks;
use super::LIMIT;
use super::Status;
use super::WAIT;
use crate::download::hub;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tokio::sync::watch;
/// A stand-in Hugging Face: it records each request's head, then, once
/// `open` says so, sends `answer` and closes the connection.
struct Stand {
    address: String,
    heads: Arc<Mutex<Vec<String>>>,
    open: watch::Sender<bool>,
}

impl Stand {
    async fn new(answer: Vec<u8>, open: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let heads = Arc::new(Mutex::new(Vec::new()));
        let (open, opened) = watch::channel(open);
        let recorded = Arc::clone(&heads);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let recorded = Arc::clone(&recorded);
                let mut opened = opened.clone();
                let answer = answer.clone();
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => break,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    recorded
                        .lock()
                        .unwrap()
                        .push(String::from_utf8_lossy(&head).to_ascii_lowercase());
                    let _ = opened.wait_for(|open| *open).await;
                    let _ = socket.write_all(&answer).await;
                    let _ = socket.shutdown().await;
                });
            }
        });
        Self {
            address,
            heads,
            open,
        }
    }

    fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }
}

fn http(status: &str, extra: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\n{extra}Content-Length: 2\r\nConnection: close\r\n\r\n{{}}")
        .into_bytes()
}

fn said(status: Status, retry: Option<u64>) -> Checked {
    Checked {
        status,
        retry_after_seconds: retry,
    }
}

const HERE: IpAddr = IpAddr::V4(Ipv4Addr::LOCALHOST);

fn client() -> reqwest::Client {
    hub::client().unwrap()
}

#[tokio::test]
async fn s17_9_hugging_face_s_answer_gives_the_status() {
    let cases = [
        (http("200 OK", ""), said(Status::Valid, None)),
        (http("204 No Content", ""), said(Status::Valid, None)),
        (http("401 Unauthorized", ""), said(Status::Invalid, None)),
        (
            http("429 Too Many Requests", "Retry-After: 30\r\n"),
            said(Status::RateLimited, Some(30)),
        ),
        (
            http("429 Too Many Requests", "Retry-After: 0\r\n"),
            said(Status::RateLimited, Some(1)),
        ),
        (
            http("429 Too Many Requests", ""),
            said(Status::RateLimited, None),
        ),
        (
            http(
                "429 Too Many Requests",
                "Retry-After: Wed, 21 Oct 2026 07:28:00 GMT\r\n",
            ),
            said(Status::RateLimited, None),
        ),
        (
            http("503 Service Unavailable", "Retry-After: 30\r\n"),
            said(Status::Unavailable, None),
        ),
        (http("403 Forbidden", ""), said(Status::Unavailable, None)),
        (http("404 Not Found", ""), said(Status::Unavailable, None)),
        (http("302 Found", ""), said(Status::Unavailable, None)),
    ];
    for (answer, expected) in cases {
        let stand = Stand::new(answer, true).await;
        let checks = Checks::default();
        let found = checks
            .check(&client(), &stand.address, Some("tok".to_owned()), HERE)
            .await;
        assert_eq!(found, expected, "{expected:?}");
        let heads = stand.heads();
        assert_eq!(heads.len(), 1);
        assert!(
            heads[0].starts_with("get /api/whoami-v2 http/1.1\r\n"),
            "{}",
            heads[0]
        );
        assert!(
            heads[0].contains("\r\nauthorization: bearer tok\r\n"),
            "{}",
            heads[0]
        );
    }
}

#[tokio::test]
async fn s17_9_without_a_token_it_is_missing_and_asks_nothing() {
    let stand = Stand::new(http("200 OK", ""), true).await;
    let found = Checks::default()
        .check(&client(), &stand.address, None, HERE)
        .await;
    assert_eq!(found, said(Status::Missing, None));
    assert!(stand.heads().is_empty());
}

#[tokio::test]
async fn s17_9_no_answer_in_time_or_no_connection_is_unavailable() {
    // Silent: the limit (here 1 second) ends the call.
    let stand = Stand::new(http("200 OK", ""), false).await;
    let checks = Checks::with_limits(Duration::from_secs(1), WAIT);
    let started = Instant::now();
    let found = checks
        .check(&client(), &stand.address, Some("tok".to_owned()), HERE)
        .await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(found, said(Status::Unavailable, None));
    // Nobody there.
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let found = Checks::default()
        .check(&client(), &gone, Some("tok".to_owned()), HERE)
        .await;
    assert_eq!(found, said(Status::Unavailable, None));
}

#[tokio::test]
async fn s17_10_answers_are_kept_by_token_and_address() {
    let stand = Stand::new(http("200 OK", ""), true).await;
    let other = Stand::new(http("401 Unauthorized", ""), true).await;
    let checks = Checks::default();
    let client = client();
    let ask = async |base: &str, token: &str, caller: &str| {
        let token = Some(token.to_owned());
        checks
            .check(&client, base, token, caller.parse().unwrap())
            .await
    };
    let elsewhere = "10.0.0.2";
    assert_eq!(
        ask(&stand.address, "a", "127.0.0.1").await.status,
        Status::Valid
    );
    // Kept: another caller gets it without a check.
    assert_eq!(
        ask(&stand.address, "a", elsewhere).await.status,
        Status::Valid
    );
    assert_eq!(stand.heads().len(), 1);
    // Every loopback address is the same caller (the route is for this
    // computer only), so none of them gets three more.
    assert_eq!(
        ask(&stand.address, "b", "127.0.0.2").await.status,
        Status::Valid
    );
    assert_eq!(stand.heads().len(), 2);
    // The same token at another address is asked there.
    assert_eq!(
        ask(&other.address, "a", "::1").await.status,
        Status::Invalid
    );
    assert_eq!(other.heads().len(), 1);
    // This computer has used its three: a fourth token is not sent, from
    // any loopback address.
    for caller in ["127.0.0.1", "127.0.0.3", "::1", "::ffff:127.0.0.4"] {
        let fourth = ask(&stand.address, "c", caller).await;
        assert_eq!(fourth.status, Status::RateLimited, "{caller}");
        let retry = fourth.retry_after_seconds.unwrap();
        assert!((3600..=3601).contains(&retry), "{retry}");
    }
    assert_eq!(stand.heads().len(), 2);
    // A kept answer still comes, and another caller may still ask.
    assert_eq!(
        ask(&stand.address, "b", "127.0.0.9").await.status,
        Status::Valid
    );
    assert_eq!(
        ask(&stand.address, "c", elsewhere).await.status,
        Status::Valid
    );
    assert_eq!(stand.heads().len(), 3);
}

#[tokio::test]
async fn s17_10_a_check_hugging_face_never_answers_uses_none_of_the_three() {
    let gone = {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        format!("http://{}", listener.local_addr().unwrap())
    };
    let silent = Stand::new(http("200 OK", ""), false).await;
    let stand = Stand::new(http("200 OK", ""), true).await;
    let checks = Checks::with_limits(Duration::from_secs(1), WAIT);
    let client = client();
    let ask = async |base: &str, token: &str| {
        checks
            .check(&client, base, Some(token.to_owned()), HERE)
            .await
    };
    // No connection, and no answer in time: neither counts.
    for n in 0..4 {
        assert_eq!(
            ask(&gone, &format!("gone-{n}")).await,
            said(Status::Unavailable, None)
        );
        assert_eq!(
            ask(&silent.address, &format!("silent-{n}")).await,
            said(Status::Unavailable, None)
        );
    }
    // Three answers do.
    for n in 0..3 {
        assert_eq!(
            ask(&stand.address, &format!("t{n}")).await.status,
            Status::Valid
        );
    }
    assert_eq!(ask(&stand.address, "t3").await.status, Status::RateLimited);
    assert_eq!(stand.heads().len(), 3);
}

#[tokio::test]
async fn s17_10_a_longer_retry_after_is_remembered_and_counts_down() {
    let stand = Stand::new(
        http(
            "429 Too Many Requests",
            "Retry-After: 60
",
        ),
        true,
    )
    .await;
    let base = Instant::now();
    let offset = Arc::new(Mutex::new(Duration::ZERO));
    let clock = {
        let offset = Arc::clone(&offset);
        Arc::new(move || base + *offset.lock().unwrap())
    };
    let checks = Checks::default().with_clock(clock);
    let client = client();
    let ask = async || {
        checks
            .check(&client, &stand.address, Some("tok".to_owned()), HERE)
            .await
    };
    let at = |millis: u64| *offset.lock().unwrap() = Duration::from_millis(millis);
    assert_eq!(ask().await, said(Status::RateLimited, Some(60)));
    // Past the 15 seconds the other answers are kept, Hugging Face's wait
    // is still remembered, counting down.
    at(20_000);
    assert_eq!(ask().await, said(Status::RateLimited, Some(40)));
    at(59_500);
    assert_eq!(ask().await, said(Status::RateLimited, Some(1)));
    assert_eq!(stand.heads().len(), 1);
    // Once it is over, Hugging Face is asked again.
    at(60_000);
    assert_eq!(ask().await, said(Status::RateLimited, Some(60)));
    assert_eq!(stand.heads().len(), 2);
}

#[tokio::test]
async fn s17_10_the_same_token_is_checked_once_at_a_time() {
    let stand = Stand::new(http("200 OK", ""), false).await;
    let checks = Arc::new(Checks::default());
    let client = client();
    let start = |caller: u8| {
        let (checks, client) = (Arc::clone(&checks), client.clone());
        let base = stand.address.clone();
        let caller = IpAddr::V4(Ipv4Addr::new(127, 0, 0, caller));
        tokio::spawn(async move {
            checks
                .check(&client, &base, Some("tok".to_owned()), caller)
                .await
        })
    };
    let first = start(1);
    let started = Instant::now();
    while stand.heads().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(5), "never asked");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let second = start(2);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!second.is_finished());
    stand.open.send(true).unwrap();
    assert_eq!(first.await.unwrap(), said(Status::Valid, None));
    assert_eq!(second.await.unwrap(), said(Status::Valid, None));
    assert_eq!(stand.heads().len(), 1);
}

#[tokio::test]
async fn s17_10_a_wait_for_another_check_ends_unavailable() {
    let stand = Stand::new(http("200 OK", ""), false).await;
    let checks = Checks::with_limits(LIMIT, Duration::from_millis(300));
    let client = client();
    let started = Instant::now();
    let (first, second) = tokio::join!(
        checks.check(&client, &stand.address, Some("tok".to_owned()), HERE),
        checks.check(&client, &stand.address, Some("tok".to_owned()), HERE),
    );
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(first, said(Status::Unavailable, None));
    assert_eq!(second, said(Status::Unavailable, None));
    assert_eq!(stand.heads().len(), 1);
}

#[tokio::test]
async fn s3_15_the_checks_never_show_a_token() {
    use sha2::{Digest as _, Sha256};
    let stand = Stand::new(http("200 OK", ""), true).await;
    let token = "hf_secret_token_for_debug";
    let checks = Checks::default();
    let found = checks
        .check(&client(), &stand.address, Some(token.to_owned()), HERE)
        .await;
    assert_eq!(found.status, Status::Valid);
    let hash = Sha256::digest(token.as_bytes());
    let hex = crate::settings::store::hex_encode(&hash);
    let bytes = format!("{:?}", hash.as_slice());
    let inner = bytes.trim_start_matches('[').trim_end_matches(']');
    let shown = format!("{checks:?} {:?}", super::locked(&checks.state).kept);
    for hidden in [token, hex.as_str(), &hex.to_uppercase(), inner] {
        assert!(!shown.contains(hidden), "{shown}");
    }
    let key = super::key_of(token, &stand.address);
    assert_eq!(key.0[..], hash[..]);
}
