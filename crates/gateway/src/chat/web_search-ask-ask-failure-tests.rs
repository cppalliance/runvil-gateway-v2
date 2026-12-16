//! Milestone 16.28: the provider's failures, redirects and a caller going
//! away, against servers on this computer.

use super::ANSWER_LIMIT;
use super::SEARCH_LIMIT;
use super::Search;
use super::ask;
use super::ask_tests::http;
use super::ask_tests::message;
use super::ask_tests::serving;
use super::ask_tests::settings;
use super::request;
use axum::http::StatusCode;
use gateway_providers::PreparedSearch as Prepared;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
use tokio::net::TcpListener;
use tokio::net::TcpStream;
const KEY: &str = "BSA-inside-test-key-0001";

fn prepared() -> Prepared {
    Prepared {
        query: "rust news".to_owned(),
        count: 2,
        freshness: None,
        safesearch: None,
        country: None,
        search_lang: None,
        include_domains: Vec::new(),
        exclude_domains: Vec::new(),
    }
}

fn client() -> reqwest::Client {
    Search::new().unwrap().client.clone()
}

/// The heads a server received.
type Heads = Arc<Mutex<Vec<String>>>;

/// Reads one request head from `socket`.
async fn read_head(socket: &mut TcpStream) -> String {
    let mut head = Vec::new();
    let mut buffer = [0; 1024];
    while !head.windows(4).any(|window| window == b"\r\n\r\n") {
        match socket.read(&mut buffer).await {
            Ok(0) | Err(_) => break,
            Ok(read) => head.extend_from_slice(&buffer[..read]),
        }
    }
    String::from_utf8_lossy(&head).into_owned()
}

/// A server answering its requests with the answers `make` gives for its
/// own address, in turn (the last one again after that).
async fn in_turn(make: impl FnOnce(&str) -> Vec<Vec<u8>>) -> (String, Heads) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let answers = make(&address);
    let heads: Heads = Arc::default();
    let kept = Arc::clone(&heads);
    tokio::spawn(async move {
        let mut turn = 0;
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let answer = answers[turn.min(answers.len() - 1)].clone();
            turn += 1;
            let kept = Arc::clone(&kept);
            tokio::spawn(async move {
                let head = read_head(&mut socket).await;
                kept.lock().unwrap().push(head);
                let _ = socket.write_all(&answer).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (address, heads)
}

/// A server that writes `answer` and then holds the connection open,
/// noting when the other side closes it.
async fn holding(answer: Vec<u8>) -> (String, Heads, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let heads: Heads = Arc::default();
    let closed = Arc::new(AtomicBool::new(false));
    let (kept, noted) = (Arc::clone(&heads), Arc::clone(&closed));
    tokio::spawn(async move {
        let Ok((mut socket, _)) = listener.accept().await else {
            return;
        };
        let head = read_head(&mut socket).await;
        kept.lock().unwrap().push(head);
        let _ = socket.write_all(&answer).await;
        let mut buffer = [0; 1024];
        loop {
            match socket.read(&mut buffer).await {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
        }
        noted.store(true, Ordering::SeqCst);
    });
    (address, heads, closed)
}

/// A redirect with `status` to `location`.
fn moved(status: &str, location: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
        .into_bytes()
}

fn carries_key(head: &str) -> bool {
    head.to_ascii_lowercase().contains("x-subscription-token")
}

const RESULTS: &[u8] = br#"{"web": {"results": [{"url": "https://a.example/1"}]}}"#;

async fn asked(
    base_url: &str,
) -> Result<Vec<gateway_providers::RawSearchHit>, crate::http::error::ApiError> {
    ask(
        &client(),
        &settings(base_url),
        KEY,
        &prepared(),
        SEARCH_LIMIT,
    )
    .await
}

#[tokio::test]
async fn s23_9_s16_12_d489_a_redirect_inside_base_url_s_place_is_followed_with_the_key() {
    let (address, heads) = in_turn(|me| {
        vec![
            moved(
                "307 Temporary Redirect",
                &format!("{me}/res/v1/moved/web/search?q=a"),
            ),
            moved("302 Found", "/res/v1/again/web/search?q=b"),
            http("200 OK", RESULTS),
        ]
    })
    .await;
    let found = asked(&format!("{address}/res/v1")).await.unwrap();
    assert_eq!(found.len(), 1);
    let heads = heads.lock().unwrap();
    assert_eq!(heads.len(), 3);
    assert!(
        heads[1].starts_with("GET /res/v1/moved/web/search?q=a "),
        "{}",
        heads[1]
    );
    assert!(
        heads[2].starts_with("GET /res/v1/again/web/search?q=b "),
        "{}",
        heads[2]
    );
    assert!(heads.iter().all(|head| carries_key(head)));
}

#[tokio::test]
async fn s23_9_s16_12_d489_a_redirect_out_of_base_url_s_place_drops_the_key_for_good() {
    let (address, heads) = in_turn(|me| {
        vec![
            moved("301 Moved Permanently", &format!("{me}/other/web/search")),
            // Back inside: the key stays dropped for this request.
            moved("308 Permanent Redirect", &format!("{me}/res/v1/web/search")),
            http("200 OK", RESULTS),
        ]
    })
    .await;
    let found = asked(&format!("{address}/res/v1")).await.unwrap();
    assert_eq!(found.len(), 1);
    let heads = heads.lock().unwrap();
    assert_eq!(heads.len(), 3);
    assert!(carries_key(&heads[0]));
    assert!(
        heads[1].starts_with("GET /other/web/search "),
        "{}",
        heads[1]
    );
    assert!(!carries_key(&heads[1]), "{}", heads[1]);
    assert!(!carries_key(&heads[2]), "{}", heads[2]);
    assert!(heads.iter().skip(1).all(|head| !head.contains(KEY)));
}

#[tokio::test]
async fn s23_9_s16_12_s16_24_a_redirect_to_another_server_or_a_forbidden_address_is_refused() {
    let (second, second_heads) = in_turn(|_| vec![http("200 OK", RESULTS)]).await;
    for location in [
        format!("{second}/res/v1/web/search"),
        "http://169.254.169.254/latest/meta-data".to_owned(),
    ] {
        let to = location.clone();
        let (first, heads) = in_turn(move |_| vec![moved("307 Temporary Redirect", &to)]).await;
        let error = asked(&format!("{first}/res/v1")).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_GATEWAY, "{location}");
        assert_eq!(error.code(), "upstream_transport");
        let said = message(&error);
        assert_eq!(
            said,
            "web_search: the search provider redirected to an address that is not allowed"
        );
        assert_eq!(heads.lock().unwrap().len(), 1);
    }
    assert!(
        second_heads.lock().unwrap().is_empty(),
        "the second server was asked"
    );
}

#[tokio::test]
async fn s23_9_a_redirect_with_no_address_to_follow_is_502_upstream_protocol() {
    for answer in [
        b"HTTP/1.1 302 Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        b"HTTP/1.1 300 Multiple Choices\r\nLocation: /x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec(),
        b"HTTP/1.1 304 Not Modified\r\nConnection: close\r\n\r\n".to_vec(),
    ] {
        let (address, _) = serving(answer, Duration::ZERO).await;
        let error = asked(&address).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(error.code(), "upstream_protocol");
        assert!(message(&error).starts_with("web_search: the search provider answered 30"), "{}", message(&error));
    }
}

#[tokio::test]
async fn s23_9_more_than_20_redirects_is_502_upstream_transport() {
    let (address, heads) = in_turn(|_| vec![moved("302 Found", "/web/search")]).await;
    let error = asked(&address).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.code(), "upstream_transport");
    assert_eq!(message(&error), "web_search: more than 20 redirects");
    assert_eq!(heads.lock().unwrap().len(), 21);
}

#[tokio::test]
async fn s23_9_s4_18_the_provider_s_error_message_reaches_the_caller_without_the_key() {
    let body = format!(r#"{{"error": {{"message": "plan limit for {KEY}"}}}}"#);
    let (address, _) = serving(
        http("429 Too Many Requests", body.as_bytes()),
        Duration::ZERO,
    )
    .await;
    let error = asked(&address).await.unwrap_err();
    assert_eq!(error.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(error.code(), "upstream_rate_limited");
    assert_eq!(message(&error), "web_search: plan limit for <redacted>");
}

#[tokio::test]
async fn s23_9_d490_an_answer_over_8_mib_is_502_upstream_protocol_without_waiting_for_its_end() {
    // No length and no end: only a reader that stops at the cap answers
    // before the time limit.
    let mut answer = b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n".to_vec();
    answer.extend(std::iter::repeat_n(b' ', ANSWER_LIMIT + 1024 * 1024));
    let (address, _, _) = holding(answer).await;
    let started = Instant::now();
    let limit = Duration::from_secs(20);
    let error = ask(&client(), &settings(&address), KEY, &prepared(), limit)
        .await
        .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(error.status(), StatusCode::BAD_GATEWAY);
    assert_eq!(error.code(), "upstream_protocol");
    assert_eq!(
        message(&error),
        "web_search: the answer is larger than 8 MiB"
    );
}

#[tokio::test]
async fn s23_9_an_answer_or_error_broken_off_is_502_upstream_transport() {
    for status in ["200 OK", "500 Internal Server Error"] {
        let answer =
            format!("HTTP/1.1 {status}\r\nContent-Length: 100\r\n\r\n{{\"web\":").into_bytes();
        let (address, _) = serving(answer, Duration::ZERO).await;
        let error = asked(&address).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_GATEWAY, "{status}");
        assert_eq!(error.code(), "upstream_transport", "{status}");
        let said = message(&error);
        assert!(
            said.starts_with("web_search: the search provider's answer broke off"),
            "{said}"
        );
        assert!(!said.contains("127.0.0.1"), "{said}");
    }
}

#[test]
fn s23_9_s3_15_a_key_no_header_can_carry_is_503_upstream_unavailable() {
    // Control characters (line breaks among them) cannot go in a header.
    for key in ["BSA\u{1}key", "BSA\nkey", "BSA\r\nX-Other: 1", "BSA\u{7f}"] {
        let error = request(
            &client(),
            &settings("https://search.example"),
            key,
            &prepared(),
        )
        .unwrap_err();
        assert_eq!(error.status(), StatusCode::SERVICE_UNAVAILABLE, "{key:?}");
        assert_eq!(error.code(), "upstream_unavailable");
        assert_eq!(error.object()["type"], "server_error");
        let said = message(&error);
        assert_eq!(
            said,
            "web_search: the API key for the search provider cannot be sent in a header"
        );
    }
}

#[tokio::test]
async fn s23_9_a_caller_going_away_stops_the_provider_call() {
    let (address, heads, closed) = holding(Vec::new()).await;
    let settings = settings(&address);
    let task = tokio::spawn(async move {
        let _ = ask(&client(), &settings, KEY, &prepared(), SEARCH_LIMIT).await;
    });
    let started = Instant::now();
    while heads.lock().unwrap().is_empty() {
        assert!(started.elapsed() < Duration::from_secs(5), "never asked");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    // The route's future is dropped when its caller goes away.
    task.abort();
    let started = Instant::now();
    while !closed.load(Ordering::SeqCst) {
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "the call went on"
        );
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

#[test]
fn s16_12_d489_d439_a_redirect_carries_the_key_only_inside_base_url_s_place() {
    let base = reqwest::Url::parse("https://api.search.brave.com/res/v1").unwrap();
    let to = |next: &str| super::inside(Some(&base), &reqwest::Url::parse(next).unwrap());
    // Refused: a public provider sending the search to this computer, the
    // home network or a cloud metadata address.
    for next in [
        "http://127.0.0.1/web/search",
        "https://localhost/res/v1/web/search",
        "http://192.168.1.2/res/v1/web/search",
        "http://169.254.169.254/latest/meta-data",
    ] {
        let error = to(next).unwrap_err();
        assert_eq!(error.code(), "upstream_transport", "{next}");
    }
    // Followed with the key: the same place, letter case aside.
    for next in [
        "https://api.search.brave.com/res/v1/web/search?q=a",
        "https://API.Search.Brave.com:443/res/v1/moved/web/search",
        // A user name and password in the address are not part of the place.
        "https://user:pw@api.search.brave.com/res/v1/web/search",
    ] {
        assert!(to(next).unwrap(), "{next}");
    }
    // Followed without the key: another place.
    for next in [
        // From https down to http.
        "http://api.search.brave.com/res/v1/web/search",
        // Another port on the same host.
        "https://api.search.brave.com:8443/res/v1/web/search",
        // Another host, or a path outside base_url's.
        "https://search.brave.com/res/v1/web/search",
        "https://api.search.brave.com/res/v2/web/search",
        "https://api.search.brave.com/res/v1x/web/search",
    ] {
        assert!(!to(next).unwrap(), "{next}");
    }
}

#[tokio::test]
async fn s16_12_s16_24_d439_every_hop_is_checked_even_after_the_key_is_dropped() {
    let (forbidden, forbidden_heads) = in_turn(|_| vec![http("200 OK", RESULTS)]).await;
    for target in [
        format!("{forbidden}/res/v1/web/search"),
        "http://169.254.169.254/latest/meta-data".to_owned(),
    ] {
        let to = target.clone();
        // Out of the place first (the key dropped), then to the target.
        let (first, heads) = in_turn(move |me| {
            vec![
                moved("307 Temporary Redirect", &format!("{me}/other/web/search")),
                moved("307 Temporary Redirect", &to),
            ]
        })
        .await;
        let error = asked(&format!("{first}/res/v1")).await.unwrap_err();
        assert_eq!(error.status(), StatusCode::BAD_GATEWAY, "{target}");
        assert_eq!(error.code(), "upstream_transport", "{target}");
        assert_eq!(
            message(&error),
            "web_search: the search provider redirected to an address that is not allowed"
        );
        assert_eq!(heads.lock().unwrap().len(), 2, "{target}");
    }
    assert!(
        forbidden_heads.lock().unwrap().is_empty(),
        "the other server was asked"
    );
}
