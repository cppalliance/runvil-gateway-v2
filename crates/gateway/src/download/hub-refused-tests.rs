use super::Hub;
use super::Noted;
use super::Retry;
use super::client_with;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
pub(super) const TOKEN: &str = "hf_refused_token_0001";

/// A stand-in Hugging Face: it records each request's head (in lower
/// case), then sends what `answer` gives for it and closes the connection;
/// for `None` it holds the request, answering nothing.
pub(super) struct Stand {
    pub(super) address: String,
    heads: Arc<Mutex<Vec<String>>>,
}

impl Stand {
    pub(super) async fn new(
        answer: impl Fn(&str) -> Option<String> + Send + Sync + 'static,
    ) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let heads = Arc::new(Mutex::new(Vec::new()));
        let recorded = Arc::clone(&heads);
        let answer = Arc::new(answer);
        tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    return;
                };
                let recorded = Arc::clone(&recorded);
                let answer = Arc::clone(&answer);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let head = String::from_utf8_lossy(&head).to_ascii_lowercase();
                    recorded.lock().unwrap().push(head.clone());
                    match answer(&head) {
                        Some(text) => {
                            let _ = socket.write_all(text.as_bytes()).await;
                            let _ = socket.shutdown().await;
                        }
                        None => std::future::pending::<()>().await,
                    }
                });
            }
        });
        Self { address, heads }
    }

    pub(super) fn heads(&self) -> Vec<String> {
        self.heads.lock().unwrap().clone()
    }

    /// The heads of requests whose path starts with `path`.
    pub(super) fn asked(&self, path: &str) -> Vec<String> {
        let start = format!("get {path}");
        self.heads()
            .into_iter()
            .filter(|head| head.starts_with(&start))
            .collect()
    }
}

/// An answer with `status` and `extra` header lines.
pub(super) fn http(status: &str, extra: &str) -> String {
    format!("HTTP/1.1 {status}\r\n{extra}Content-Length: 2\r\nConnection: close\r\n\r\nok")
}

pub(super) fn carries(head: &str) -> bool {
    head.contains(&format!(
        "authorization: bearer {}",
        TOKEN.to_ascii_lowercase()
    ))
}

pub(super) fn sent_without(head: &str) -> bool {
    !head.contains("authorization:")
}

/// The token is refused everywhere; without it a public file is read
/// (`/open...`), a gated one needs the token (`/gated`, which the token
/// itself does not open either: 401 both ways), and `/answer/<status>`
/// answers that status to every read.
pub(super) async fn refusing_stand() -> Stand {
    Stand::new(|head| {
        let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
        Some(if let Some(status) = path.strip_prefix("/answer/") {
            http(&format!("{status} X"), "")
        } else if carries(head) {
            http("401 Unauthorized", "X-First: 1\r\n")
        } else if path.starts_with("/gated") {
            http("401 Unauthorized", "X-Error-Code: GatedRepo\r\n")
        } else if path.starts_with("/missing") {
            http("404 Not Found", "X-Error-Code: EntryNotFound\r\n")
        } else if path.starts_with("/forbidden") {
            http("403 Forbidden", "")
        } else if path.starts_with("/broken") {
            http("500 Internal Server Error", "")
        } else {
            http("200 OK", "")
        })
    })
    .await
}

pub(super) fn hub(stand: &Stand, mode: Option<Retry>) -> Hub {
    let hub = Hub::new(&stand.address, Some(TOKEN)).unwrap();
    match mode {
        Some(mode) => hub.retrying(mode),
        None => hub,
    }
}

pub(super) async fn status(hub: &Hub, stand: &Stand, path: &str) -> (u16, bool) {
    let answer = hub
        .get(&format!("{}{path}", stand.address), None)
        .await
        .unwrap();
    (
        answer.status().as_u16(),
        answer.headers().contains_key("x-first"),
    )
}

#[tokio::test]
async fn s17_6_a_refused_token_is_read_again_once_without_it() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/open").await, (200, false));
    let asked = stand.asked("/open");
    assert_eq!(asked.len(), 2, "{asked:?}");
    assert!(carries(&asked[0]));
    assert!(sent_without(&asked[1]));
    assert_eq!(hub.noted(), Noted::ReadWithout);
}

#[tokio::test]
async fn s17_6_the_read_again_keeps_the_range() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Download));
    let url = format!("{}/open", stand.address);
    assert_eq!(hub.get(&url, Some(5)).await.unwrap().status(), 200);
    let asked = stand.asked("/open");
    assert_eq!(asked.len(), 2);
    assert!(asked.iter().all(|head| head.contains("range: bytes=5-")));
}

#[tokio::test]
async fn s17_6_a_file_that_is_not_there_counts_as_read_without_the_token() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/missing").await, (404, false));
    assert_eq!(stand.asked("/missing").len(), 2);
    assert_eq!(hub.noted(), Noted::ReadWithout);
}

#[tokio::test]
async fn s17_6_a_read_again_that_fails_too_gives_the_first_401() {
    for path in ["/gated", "/forbidden", "/broken"] {
        let stand = refusing_stand().await;
        let hub = hub(&stand, Some(Retry::Load));
        assert_eq!(status(&hub, &stand, path).await, (401, true), "{path}");
        assert_eq!(stand.asked(path).len(), 2, "{path}");
        assert_eq!(hub.noted(), Noted::FailedToo, "{path}");
    }
}

#[tokio::test]
async fn s17_6_only_a_401_to_the_token_is_read_again() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Load));
    for code in [403, 404, 429, 500, 503] {
        let path = format!("/answer/{code}");
        assert_eq!(status(&hub, &stand, &path).await, (code, false));
        let asked = stand.asked(&path);
        assert_eq!(asked.len(), 1, "{code}");
        assert!(carries(&asked[0]));
    }
    assert_eq!(hub.noted(), Noted::Nothing);
}

#[tokio::test]
async fn s17_6_a_read_without_a_token_or_elsewhere_is_sent_once() {
    let stand = refusing_stand().await;
    // No token: a refusal is not a refused token.
    let anonymous = Hub::new(&stand.address, None)
        .unwrap()
        .retrying(Retry::Load);
    assert_eq!(status(&anonymous, &stand, "/gated-a").await, (401, false));
    assert_eq!(stand.asked("/gated-a").len(), 1);
    // Outside a load, a download or a version list (the relay, the search,
    // a pinned link): sent once.
    let plain = hub(&stand, None);
    assert_eq!(status(&plain, &stand, "/open-b").await, (401, true));
    assert_eq!(stand.asked("/open-b").len(), 1);
    assert_eq!(plain.noted(), Noted::Nothing);
}

#[tokio::test]
async fn s17_6_a_load_then_reads_without_the_token_first() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Load));
    assert_eq!(status(&hub, &stand, "/open-1").await.0, 200);
    // Later reads go without the token first: one request when it works.
    assert_eq!(status(&hub, &stand, "/open-2").await.0, 200);
    let asked = stand.asked("/open-2");
    assert_eq!(asked.len(), 1);
    assert!(sent_without(&asked[0]));
    // Only a 401 sends one again with the token; a 401 then notes "failed
    // too".
    assert_eq!(status(&hub, &stand, "/gated").await, (401, true));
    let asked = stand.asked("/gated");
    assert_eq!(asked.len(), 2);
    assert!(sent_without(&asked[0]));
    assert!(carries(&asked[1]));
    assert_eq!(hub.noted(), Noted::FailedToo);
    // Other refusals without the token are used as they are.
    assert_eq!(status(&hub, &stand, "/answer/403").await, (403, false));
}

#[tokio::test]
async fn s18_14_a_download_never_sends_the_token_again() {
    let stand = refusing_stand().await;
    let hub = hub(&stand, Some(Retry::Download));
    assert_eq!(status(&hub, &stand, "/open-1").await.0, 200);
    assert_eq!(hub.noted(), Noted::ReadWithout);
    for path in ["/open-2", "/gated"] {
        status(&hub, &stand, path).await;
        let asked = stand.asked(path);
        assert_eq!(asked.len(), 1, "{path}");
        assert!(sent_without(&asked[0]), "{path}");
    }
    assert_eq!(hub.noted(), Noted::ReadWithout);
}

#[tokio::test]
async fn s17_6_s17_4_a_401_from_past_a_redirect_off_the_address_is_not_read_again() {
    // The file host refuses everything; it never saw the token.
    let host = Stand::new(|_| Some(http("401 Unauthorized", ""))).await;
    let to = format!("{}/file", host.address);
    let hub_stand =
        Stand::new(move |_| Some(http("302 Found", &format!("Location: {to}\r\n")))).await;
    let hub = hub(&hub_stand, Some(Retry::Download));
    let url = format!("{}/a/b/resolve/main/x.gguf", hub_stand.address);
    assert_eq!(hub.get(&url, None).await.unwrap().status(), 401);
    let (first, second) = (hub_stand.heads(), host.heads());
    assert_eq!((first.len(), second.len()), (1, 1));
    assert!(carries(&first[0]));
    assert!(sent_without(&second[0]));
    assert_eq!(hub.noted(), Noted::Nothing);
}

#[tokio::test]
async fn s17_6_the_read_again_has_its_own_read_limit() {
    // The read without the token is held: it ends at the read limit, and
    // the first 401 is used.
    let stand =
        Stand::new(|head| carries(head).then(|| http("401 Unauthorized", "X-First: 1\r\n"))).await;
    let client = client_with(Duration::from_secs(5), Duration::from_secs(1)).unwrap();
    let hub = Hub::with_client(client, &stand.address, Some(TOKEN)).retrying(Retry::Load);
    let started = Instant::now();
    assert_eq!(status(&hub, &stand, "/open").await, (401, true));
    let took = started.elapsed();
    assert!(took >= Duration::from_secs(1), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert_eq!(stand.heads().len(), 2);
    assert_eq!(hub.noted(), Noted::FailedToo);
}
