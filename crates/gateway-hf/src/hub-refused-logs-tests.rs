//! S-17.6's log lines, the record kept after a read again with the token,
//! and a download that never sends a refused token again (14.10 review).

use super::Hub;
use super::Noted;
use super::Retry;
use super::client_with;
use super::refused_tests::Stand;
use super::refused_tests::TOKEN;
use super::refused_tests::carries;
use super::refused_tests::http;
use super::refused_tests::hub;
use super::refused_tests::refusing_stand;
use super::refused_tests::sent_without;
use super::refused_tests::status;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tracing::subscriber::DefaultGuard;
const WARNING: &str = "Hugging Face refused the credential (401); read anonymously instead. Update or clear the Hugging Face token.";
const FAILED_TOO: &str =
    "Hugging Face refused the credential (401); the anonymous retry failed too: ";

/// What the log got on this thread while its guard lives.
#[derive(Clone, Default)]
struct Logs(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Logs {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Logs {
    fn start() -> (Self, DefaultGuard) {
        let logs = Self::default();
        let writer = logs.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::TRACE)
            .with_writer(move || writer.clone())
            .finish();
        (logs, tracing::subscriber::set_default(subscriber))
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.0.lock().unwrap()).into_owned()
    }

    /// The lines holding S-17.6's info line, each from its `<kind>` on.
    fn kinds(&self) -> Vec<String> {
        self.text()
            .lines()
            .filter_map(|line| line.split_once(FAILED_TOO).map(|(_, kind)| kind.to_owned()))
            .collect()
    }
}

/// The token refused; the read without it answers `without`.
async fn failing_again(without: &'static str) -> Stand {
    Stand::new(move |head| {
        Some(if carries(head) {
            http("401 Unauthorized", "X-First: 1\r\n")
        } else {
            without.to_owned()
        })
    })
    .await
}

#[tokio::test]
async fn s17_6_the_info_line_names_the_status_of_the_read_again() {
    let (logs, _guard) = Logs::start();
    let stand =
        failing_again("HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/a").await, (401, true));
    assert_eq!(logs.kinds(), ["HTTP 403"]);
    assert!(!logs.text().contains(WARNING));
}

#[tokio::test]
async fn s17_6_the_info_line_names_a_request_error() {
    let (logs, _guard) = Logs::start();
    // Not an HTTP answer at all.
    let stand = failing_again("not an answer\r\n\r\n").await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/a").await, (401, true));
    assert_eq!(logs.kinds(), ["request error"]);
}

#[tokio::test]
async fn s17_6_the_info_line_names_a_timeout() {
    let (logs, _guard) = Logs::start();
    // The read without the token is held past the read limit.
    let stand =
        Stand::new(|head| carries(head).then(|| http("401 Unauthorized", "X-First: 1\r\n"))).await;
    let client = client_with(Duration::from_secs(5), Duration::from_secs(1)).unwrap();
    let hub = Hub::with_client(client, &stand.address, Some(TOKEN)).retrying(Retry::Load);
    assert_eq!(status(&hub, &stand, "/a").await, (401, true));
    assert_eq!(logs.kinds(), ["timeout"]);
}

#[tokio::test]
async fn s17_6_the_info_line_names_a_connection_error() {
    let (logs, _guard) = Logs::start();
    // Hugging Face answers the first read, then stops listening, so the
    // read again finds nothing to connect to.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        drop(listener);
        let mut head = Vec::new();
        let mut buffer = [0; 1024];
        while !head.windows(4).any(|window| window == b"\r\n\r\n") {
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => return,
                Ok(read) => head.extend_from_slice(&buffer[..read]),
            }
        }
        let _ = socket
            .write_all(http("401 Unauthorized", "").as_bytes())
            .await;
        let _ = socket.shutdown().await;
    });
    let hub = Hub::new(&address, Some(TOKEN))
        .unwrap()
        .retrying(Retry::Load);
    let answer = hub.get(&format!("{address}/a"), None).await.unwrap();
    assert_eq!(answer.status(), 401);
    assert_eq!(logs.kinds(), ["connection error"]);
    assert_eq!(hub.noted(), Noted::FailedToo);
}

#[tokio::test]
async fn s17_6_a_file_that_is_not_there_logs_no_warning() {
    let (logs, _guard) = Logs::start();
    let stand = refusing_stand().await;
    let missing = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&missing, &stand, "/missing").await, (404, false));
    assert_eq!(missing.noted(), Noted::ReadWithout);
    let text = logs.text();
    assert!(!text.contains(WARNING), "{text}");
    assert!(logs.kinds().is_empty(), "{text}");
    // A public file whose read again comes below 400 does log it.
    let other = refusing_stand().await;
    let open = hub(&other, Some(Retry::Load));
    assert_eq!(status(&open, &other, "/open").await.0, 200);
    assert_eq!(logs.text().matches(WARNING).count(), 1);
}

#[tokio::test]
async fn s17_6_a_401_then_200_with_the_token_keeps_read_without() {
    // Public files open only without the token; `/token-only` only with it.
    let stand = Stand::new(|head| {
        let token_only = head.starts_with("get /token-only");
        Some(match (carries(head), token_only) {
            (true, true) | (false, false) => http("200 OK", ""),
            (true, false) | (false, true) => http("401 Unauthorized", ""),
        })
    })
    .await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/open").await.0, 200);
    assert_eq!(hub.noted(), Noted::ReadWithout);
    assert_eq!(status(&hub, &stand, "/token-only").await.0, 200);
    let asked = stand.asked("/token-only");
    assert_eq!(asked.len(), 2);
    assert!(sent_without(&asked[0]));
    assert!(carries(&asked[1]));
    assert_eq!(hub.noted(), Noted::ReadWithout);
    // And the next read still goes without the token first.
    assert_eq!(status(&hub, &stand, "/open-2").await.0, 200);
    assert_eq!(stand.asked("/open-2").len(), 1);
}

#[tokio::test]
async fn s18_14_a_download_never_sends_the_token_again_after_failing_too() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Download));
    assert_eq!(status(&hub, &stand, "/gated").await, (401, true));
    assert_eq!(hub.noted(), Noted::FailedToo);
    for path in ["/open-1", "/gated-2"] {
        status(&hub, &stand, path).await;
        let asked = stand.asked(path);
        assert_eq!(asked.len(), 1, "{path}");
        assert!(sent_without(&asked[0]), "{path}");
    }
}

#[tokio::test]
async fn s17_6_s3_15_a_refused_read_never_logs_or_shows_the_token() {
    let (logs, _guard) = Logs::start();
    for mode in [Retry::Load, Retry::Download] {
        let stand = refusing_stand().await;
        let hub = hub(&stand, Some(mode));
        status(&hub, &stand, "/open").await;
        status(&hub, &stand, "/gated").await;
        assert!(!format!("{hub:?}").contains(TOKEN));
    }
    let text = logs.text();
    assert!(text.contains(WARNING), "{text}");
    assert!(!text.contains(TOKEN), "{text}");
}
