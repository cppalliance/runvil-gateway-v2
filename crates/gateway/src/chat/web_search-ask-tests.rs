use super::ANSWER_LIMIT;
use super::CONNECT_LIMIT;
use super::PROVIDER_MOST;
use super::SEARCH_LIMIT;
use super::Search;
use super::ask;
use super::provider_count;
use super::request;
use crate::settings::Provider;
use crate::settings::WebSearch;
use axum::http::StatusCode;
use gateway_providers::PreparedSearch as Prepared;
use std::sync::Arc;
use std::sync::Mutex;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
const KEY: &str = "BSA-inside-test-key-0001";

pub(crate) fn settings(base_url: &str) -> WebSearch {
    WebSearch {
        provider: Provider::Brave,
        base_url: base_url.to_owned(),
        api_key: Some(KEY.to_owned()),
        default_count: 10,
        max_count: 20,
        max_per_host: 2,
        default_freshness: String::new(),
        default_safesearch: String::new(),
        strip_tracking: true,
    }
}

fn prepared(count: u32) -> Prepared {
    Prepared {
        query: "rust news".to_owned(),
        count,
        freshness: None,
        safesearch: None,
        country: None,
        search_lang: None,
        include_domains: Vec::new(),
        exclude_domains: Vec::new(),
    }
}

/// A server on this computer answering every request with `answer` (after
/// `delay`), the heads it received kept in the list it gives back.
pub(crate) async fn serving(answer: Vec<u8>, delay: Duration) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heads = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&heads);
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let answer = answer.clone();
            let kept = Arc::clone(&kept);
            tokio::spawn(async move {
                let mut head = Vec::new();
                let mut buffer = [0; 1024];
                while !head.windows(4).any(|window| window == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => break,
                        Ok(read) => head.extend_from_slice(&buffer[..read]),
                    }
                }
                kept.lock()
                    .unwrap()
                    .push(String::from_utf8_lossy(&head).into_owned());
                tokio::time::sleep(delay).await;
                let _ = socket.write_all(&answer).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (address, heads)
}

pub(crate) fn http(status: &str, body: &[u8]) -> Vec<u8> {
    let mut answer = format!(
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(body);
    answer
}

/// The error's message.
pub(crate) fn message(error: &crate::http::error::ApiError) -> String {
    error.object()["message"].as_str().unwrap().to_owned()
}

fn client() -> reqwest::Client {
    Search::new().unwrap().client.clone()
}

#[test]
fn s23_9_d489_the_limits_are_25_seconds_with_10_to_connect_and_8_mib_read() {
    assert_eq!(SEARCH_LIMIT, Duration::from_secs(25));
    assert_eq!(CONNECT_LIMIT, Duration::from_secs(10));
    assert_eq!(ANSWER_LIMIT, 8 * 1024 * 1024);
}

#[test]
fn s23_9_the_provider_is_asked_for_three_times_the_count_held_to_max_count_and_20() {
    // Question 1 of PLAN-31.md, answered as recommended for now: never more
    // than 20.
    assert_eq!(PROVIDER_MOST, 20);
    assert_eq!(provider_count(1, 20), 3);
    assert_eq!(provider_count(5, 20), 15);
    assert_eq!(provider_count(10, 20), 20);
    assert_eq!(provider_count(4, 10), 10);
    assert_eq!(provider_count(100, 255), 20);
    assert_eq!(provider_count(255, 255), 20);
    assert_eq!(provider_count(1, 1), 1);
}

#[test]
fn s23_9_s3_15_the_key_goes_only_in_x_subscription_token_with_brave_s_parameters() {
    let search = settings("https://search.example/res/v1");
    let built = request(&client(), &search, KEY, &prepared(4)).unwrap();
    assert_eq!(built.method(), "GET");
    assert_eq!(
        built.url().as_str(),
        "https://search.example/res/v1/web/search?q=rust+news&count=12&extra_snippets=true"
    );
    let token = built.headers().get("x-subscription-token").unwrap();
    assert_eq!(token, KEY);
    assert!(token.is_sensitive());
    let elsewhere = built
        .headers()
        .iter()
        .filter(|(name, _)| name.as_str() != "x-subscription-token")
        .any(|(_, value)| {
            value
                .as_bytes()
                .windows(KEY.len())
                .any(|w| w == KEY.as_bytes())
        });
    assert!(!elsewhere);
    assert!(!built.url().as_str().contains(KEY));
    let mut every = prepared(10);
    every.freshness = Some("pw".to_owned());
    every.safesearch = Some("strict".to_owned());
    every.country = Some("DE".to_owned());
    every.search_lang = Some("de".to_owned());
    every.include_domains = vec!["a.example".to_owned()];
    let built = request(&client(), &search, KEY, &every).unwrap();
    assert_eq!(
        built.url().query(),
        Some(
            "q=rust+news&count=20&freshness=pw&safesearch=strict&country=DE&search_lang=de&extra_snippets=true"
        )
    );
}

#[tokio::test]
async fn s23_9_one_call_to_the_provider_gives_its_results() {
    let body = br#"{"web": {"results": [{"url": "https://a.example/1"}, {"url": "https://b.example/2"}]}}"#;
    let (address, heads) = serving(http("200 OK", body), Duration::ZERO).await;
    let found = ask(
        &client(),
        &settings(&address),
        KEY,
        &prepared(2),
        SEARCH_LIMIT,
    )
    .await
    .unwrap();
    let urls: Vec<&str> = found.iter().map(|found| found.url.as_str()).collect();
    assert_eq!(urls, ["https://a.example/1", "https://b.example/2"]);
    let heads = heads.lock().unwrap();
    assert_eq!(heads.len(), 1, "asked once");
    assert!(
        heads[0]
            .starts_with("GET /web/search?q=rust+news&count=6&extra_snippets=true HTTP/1.1\r\n"),
        "{}",
        heads[0]
    );
    assert!(heads[0].to_ascii_lowercase().contains(&format!(
        "x-subscription-token: {}",
        KEY.to_ascii_lowercase()
    )));
}

#[tokio::test]
async fn s23_9_a_provider_that_has_not_answered_in_time_is_given_up() {
    let (address, _) = serving(http("200 OK", b"{}"), Duration::from_secs(30)).await;
    let started = Instant::now();
    let limit = Duration::from_millis(300);
    let error = ask(&client(), &settings(&address), KEY, &prepared(2), limit)
        .await
        .unwrap_err();
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.code(), "upstream_transport");
    assert!(
        message(&error).starts_with("web_search: "),
        "{}",
        message(&error)
    );
    assert!(!message(&error).contains(KEY));
}

#[tokio::test]
async fn s23_9_a_provider_that_cannot_be_reached_is_502_upstream_transport() {
    // Nothing listens on port 9 here.
    let error = ask(
        &client(),
        &settings("http://127.0.0.1:9"),
        KEY,
        &prepared(2),
        SEARCH_LIMIT,
    )
    .await
    .unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.code(), "upstream_transport");
    assert!(
        message(&error).starts_with("web_search: "),
        "{}",
        message(&error)
    );
    assert!(!message(&error).contains("rust"), "{}", message(&error));
}

#[tokio::test]
async fn s23_9_s4_18_the_provider_s_error_status_keeps_its_code() {
    for (status, code) in [
        ("429 Too Many Requests", "upstream_rate_limited"),
        ("422 Unprocessable Entity", "upstream_client_error"),
        ("500 Internal Server Error", "upstream_error"),
    ] {
        let (address, _) = serving(http(status, b"{}"), Duration::ZERO).await;
        let error = ask(
            &client(),
            &settings(&address),
            KEY,
            &prepared(2),
            SEARCH_LIMIT,
        )
        .await
        .unwrap_err();
        assert_eq!(error.code(), code, "{status}");
        assert!(
            message(&error).starts_with("web_search: "),
            "{}",
            message(&error)
        );
    }
}

#[tokio::test]
async fn s23_9_d493_an_answer_that_is_not_json_is_502_upstream_protocol() {
    let (address, _) = serving(http("200 OK", b"<html>"), Duration::ZERO).await;
    let error = ask(
        &client(),
        &settings(&address),
        KEY,
        &prepared(2),
        SEARCH_LIMIT,
    )
    .await
    .unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.code(), "upstream_protocol");
}
