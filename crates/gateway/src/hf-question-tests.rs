use super::MAX_PAGE;
use super::MODEL_API_LIMIT;
use super::RepoFacts;
use super::ask;
use crate::download::hub;
use crate::download::hub::Hub;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tokio::sync::watch;
/// How the stand answers one request, from its head (first line kept as
/// sent, headers lower-cased).
type Answer = Arc<dyn Fn(&str) -> Vec<u8> + Send + Sync>;

/// A stand-in Hugging Face: it records each request's head and answers it
/// with `answer`; the requests `waits` picks (the model page, unless said
/// otherwise) wait until `open` says so.
struct Stand {
    address: String,
    heads: Arc<Mutex<Vec<String>>>,
    open: watch::Sender<bool>,
}

impl Stand {
    async fn new(answer: Answer, open: bool) -> Self {
        Self::holding(answer, open, is_page).await
    }

    async fn holding(answer: Answer, open: bool, waits: fn(&str) -> bool) -> Self {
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
                let answer = Arc::clone(&answer);
                tokio::spawn(async move {
                    let mut head = Vec::new();
                    let mut buffer = [0; 1024];
                    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut buffer).await {
                            Ok(0) | Err(_) => break,
                            Ok(read) => head.extend_from_slice(&buffer[..read]),
                        }
                    }
                    let text = String::from_utf8_lossy(&head).into_owned();
                    let (first, rest) = text.split_once("\r\n").unwrap_or((&text, ""));
                    let head = format!("{first}\r\n{}", rest.to_ascii_lowercase());
                    recorded.lock().unwrap().push(head.clone());
                    if waits(&head) {
                        let _ = opened.wait_for(|open| *open).await;
                    }
                    let _ = socket.write_all(&answer(&head)).await;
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

    fn hub(&self, token: Option<&str>) -> Hub {
        Hub::with_client(hub::client().unwrap(), &self.address, token)
    }
}

/// Whether `head` asks for a model page (not a file list).
fn is_page(head: &str) -> bool {
    head.starts_with("GET /api/models/") && !head.contains("/tree/")
}

fn http(status: &str, body: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

/// A file list with `paths`.
fn tree(paths: &[&str]) -> String {
    let entries: Vec<serde_json::Value> = paths
        .iter()
        .map(|path| serde_json::json!({"type": "file", "path": path, "size": 1}))
        .collect();
    serde_json::Value::Array(entries).to_string()
}

/// A stand whose file list holds `paths` and whose model page is `page`.
async fn serving(paths: &'static [&'static str], page: &'static str) -> Stand {
    let answer: Answer = Arc::new(move |head: &str| {
        if is_page(head) {
            http("200 OK", page)
        } else {
            http("200 OK", &tree(paths))
        }
    });
    Stand::new(answer, true).await
}

const LIMIT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn s9_18_gguf_and_vision_come_from_the_file_list() {
    let cases: [(&'static [&'static str], bool, bool); 4] = [
        (&["README.md", "m-Q4_K_M.gguf"], true, false),
        (&["m-Q4_K_M.gguf", "sub/MMPROJ-f16.GGUF"], true, true),
        (&["README.md", "mmproj.txt", "config.json"], false, false),
        (&[], false, false),
    ];
    for (paths, gguf, vision) in cases {
        let stand = serving(paths, "{}").await;
        let found = ask(stand.hub(None), "acme", "M-GGUF", LIMIT).await;
        assert_eq!((found.gguf, found.vision), (gguf, vision), "{paths:?}");
        let heads = stand.heads();
        assert!(
            heads
                .iter()
                .any(|head| head
                    .starts_with("GET /api/models/acme/M-GGUF/tree/main?recursive=true ")),
            "{heads:?}"
        );
    }
}

#[tokio::test]
async fn s9_18_embedding_comes_from_the_model_api_tags_or_pipeline_tag() {
    let cases: [(&'static str, bool); 8] = [
        (r#"{"tags": ["gguf", "sentence-transformers"]}"#, true),
        (r#"{"tags": ["feature-extraction"]}"#, true),
        (r#"{"pipeline_tag": "sentence-similarity"}"#, true),
        (
            r#"{"pipeline_tag": "feature-extraction", "tags": []}"#,
            true,
        ),
        (
            r#"{"pipeline_tag": "text-generation", "tags": ["gguf"]}"#,
            false,
        ),
        (
            r#"{"pipeline_tag": null, "tags": ["Sentence-Transformers"]}"#,
            false,
        ),
        (r#"{"tags": "sentence-transformers"}"#, false),
        ("not json", false),
    ];
    for (page, embedding) in cases {
        let stand = serving(&["a.gguf"], page).await;
        let found = ask(stand.hub(None), "acme", "Embed", LIMIT).await;
        assert_eq!(found.embedding, embedding, "{page}");
        assert!(found.gguf, "{page}");
        assert!(
            stand
                .heads()
                .iter()
                .any(|head| head.starts_with("GET /api/models/acme/Embed HTTP/1.1")),
            "{page}"
        );
    }
}

#[tokio::test]
async fn s9_18_any_failure_reads_as_false() {
    for status in [
        "401 Unauthorized",
        "404 Not Found",
        "500 Internal Server Error",
    ] {
        let answer: Answer = Arc::new(move |_: &str| http(status, "{}"));
        let stand = Stand::new(answer, true).await;
        let found = ask(stand.hub(None), "acme", "Gone", LIMIT).await;
        assert_eq!(found, RepoFacts::default(), "{status}");
    }
    // Nothing answers there.
    let nobody = Hub::with_client(hub::client().unwrap(), "http://127.0.0.1:9", None);
    assert_eq!(
        ask(nobody, "acme", "Gone", LIMIT).await,
        RepoFacts::default()
    );
    // A file list that is not a list.
    let answer: Answer = Arc::new(|head: &str| {
        if is_page(head) {
            http("200 OK", r#"{"tags": ["sentence-transformers"]}"#)
        } else {
            http("200 OK", "{\"x\": 1}")
        }
    });
    let stand = Stand::new(answer, true).await;
    let found = ask(stand.hub(None), "acme", "Odd", LIMIT).await;
    assert_eq!(
        (found.gguf, found.vision, found.embedding),
        (false, false, true)
    );
}

#[tokio::test]
async fn s9_18_the_model_api_has_15_seconds_beside_the_file_list() {
    assert_eq!(MODEL_API_LIMIT, Duration::from_secs(15));
    let answer: Answer = Arc::new(|head: &str| {
        if is_page(head) {
            http("200 OK", r#"{"tags": ["sentence-transformers"]}"#)
        } else {
            http("200 OK", &tree(&["a.gguf", "mmproj-a.gguf"]))
        }
    });
    let stand = Stand::new(answer, false).await;
    let started = Instant::now();
    let found = ask(stand.hub(None), "acme", "Slow", Duration::from_millis(500)).await;
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(450), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    // The model page never answered in time; the file list did.
    assert_eq!(
        (found.gguf, found.vision, found.embedding),
        (true, true, false)
    );
    let heads = stand.heads();
    assert_eq!(heads.len(), 2, "both asked side by side: {heads:?}");
    // Once it answers in time, it counts.
    stand.open.send(true).unwrap();
    let found = ask(stand.hub(None), "acme", "Slow", LIMIT).await;
    assert!(found.embedding);
}

#[tokio::test]
async fn s9_18_s17_5_the_token_goes_with_both_lookups_or_with_neither() {
    let stand = serving(&["a.gguf"], "{}").await;
    ask(stand.hub(Some("hf_caller_secret")), "acme", "M", LIMIT).await;
    let heads = stand.heads();
    assert_eq!(heads.len(), 2, "{heads:?}");
    assert!(
        heads
            .iter()
            .all(|head| head.contains("authorization: bearer hf_caller_secret\r\n")),
        "{heads:?}"
    );
    let stand = serving(&["a.gguf"], "{}").await;
    ask(stand.hub(None), "acme", "M", LIMIT).await;
    let heads = stand.heads();
    assert_eq!(heads.len(), 2, "{heads:?}");
    assert!(
        heads.iter().all(|head| !head.contains("authorization")),
        "{heads:?}"
    );
}

#[tokio::test]
async fn s17_6_s9_18_a_refused_token_is_read_again_without_it() {
    let answer: Answer = Arc::new(|head: &str| {
        if head.contains("authorization:") {
            http(
                "401 Unauthorized",
                r#"{"error": "Invalid credentials in Authorization header"}"#,
            )
        } else if is_page(head) {
            http("200 OK", r#"{"pipeline_tag": "feature-extraction"}"#)
        } else {
            http("200 OK", &tree(&["a.gguf", "mmproj.gguf"]))
        }
    });
    let stand = Stand::new(answer, true).await;
    let found = ask(stand.hub(Some("hf_expired")), "acme", "M", LIMIT).await;
    assert_eq!(
        (found.gguf, found.vision, found.embedding),
        (true, true, true)
    );
    let heads = stand.heads();
    assert!(
        heads
            .iter()
            .any(|head| is_page(head) && !head.contains("authorization")),
        "{heads:?}"
    );
    assert!(
        heads
            .iter()
            .any(|head| !is_page(head) && !head.contains("authorization")),
        "{heads:?}"
    );
}

#[tokio::test]
async fn s9_18_a_model_page_over_8_mib_reads_as_false() {
    assert_eq!(MAX_PAGE, 8 * 1024 * 1024);
    let padding = " ".repeat(MAX_PAGE);
    let big: &'static str =
        Box::leak(format!(r#"{{"tags": ["sentence-transformers"]}}{padding}"#).into_boxed_str());
    let stand = serving(&["a.gguf"], big).await;
    let found = ask(stand.hub(None), "acme", "Big", LIMIT).await;
    assert!(!found.embedding);
    assert!(found.gguf);
}

#[tokio::test]
async fn s9_18_the_file_list_has_the_same_15_seconds_in_all() {
    let answer: Answer = Arc::new(|head: &str| {
        if is_page(head) {
            http("200 OK", r#"{"tags": ["sentence-transformers"]}"#)
        } else {
            http("200 OK", &tree(&["a.gguf", "mmproj-a.gguf"]))
        }
    });
    // A file list that never answers.
    let stand = Stand::holding(answer, false, |head| !is_page(head)).await;
    let started = Instant::now();
    let found = ask(stand.hub(None), "acme", "Held", Duration::from_millis(500)).await;
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(450), "{took:?}");
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert_eq!(
        (found.gguf, found.vision, found.embedding),
        (false, false, true)
    );

    // A file list whose pages never end.
    let endless: Answer = Arc::new(|head: &str| {
        if is_page(head) {
            return http("200 OK", "{}");
        }
        let host = head
            .lines()
            .find_map(|line| line.strip_prefix("host: "))
            .unwrap_or_default()
            .trim()
            .to_owned();
        let body = tree(&["a.gguf"]);
        format!(
            "HTTP/1.1 200 OK
Content-Type: application/json
Link: <http://{host}/api/models/acme/Loop/tree/main?recursive=true&cursor=x>; rel=\"next\"
Content-Length: {}
Connection: close

{body}",
            body.len()
        )
        .into_bytes()
    });
    let stand = Stand::new(endless, true).await;
    let started = Instant::now();
    let found = ask(stand.hub(None), "acme", "Loop", Duration::from_millis(500)).await;
    let took = started.elapsed();
    assert!(took < Duration::from_secs(5), "{took:?}");
    assert!(!found.gguf, "a list cut off by the limit reads as false");
    assert!(stand.heads().len() > 2, "pages were followed");
}
