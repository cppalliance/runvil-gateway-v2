use super::*;
use crate::llama::manage::Hold;
use crate::llama::scratch::release_list;
use crate::llama::scratch::serving_list;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::time::Duration;
use std::time::Instant;
use tokio::io::AsyncReadExt as _;
use tokio::io::AsyncWriteExt as _;
/// Serves GitHub's release list on a loopback port: `pages[n - 1]` (a
/// whole HTTP answer) for page `n`, a 404 past them. Its address, and how
/// many requests came.
async fn github(pages: Vec<Vec<u8>>) -> (String, Arc<AtomicUsize>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let count = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&count);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            counted.fetch_add(1, Ordering::SeqCst);
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let text = String::from_utf8_lossy(&request);
            let page: usize = text
                .split("&page=")
                .nth(1)
                .map(|rest| {
                    rest.chars()
                        .take_while(char::is_ascii_digit)
                        .collect::<String>()
                })
                .and_then(|digits| digits.parse().ok())
                .unwrap_or(0);
            let answer = page
                .checked_sub(1)
                .and_then(|index| pages.get(index))
                .cloned()
                .unwrap_or_else(|| answer(404, "{}", &[]));
            let _ = socket.write_all(&answer).await;
            let _ = socket.shutdown().await;
        }
    });
    (address, count)
}

/// A whole HTTP answer with `status`, `body` and `headers`.
fn answer(status: u16, body: &str, headers: &[&str]) -> Vec<u8> {
    let mut text = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    text.push_str(body);
    text.into_bytes()
}

/// A list page holding `tags`; `more` adds GitHub's `rel="next"`.
fn page(tags: &[&str], more: bool) -> Vec<u8> {
    let releases: Vec<_> = tags
        .iter()
        .map(|tag| serde_json::json!({"tag_name": tag, "draft": false, "body": format!("change {tag}")}))
        .collect();
    let next = ["Link: <http://127.0.0.1/x?page=2>; rel=\"next\""];
    answer(
        200,
        &serde_json::Value::Array(releases).to_string(),
        if more { &next } else { &[] },
    )
}

fn tags(releases: &[NoteRelease]) -> Vec<&str> {
    releases
        .iter()
        .map(|release| release.tag_name.as_str())
        .collect()
}

#[tokio::test]
async fn s13_29_the_releases_between_are_read_from_the_list_newest_first() {
    let (address, count) = github(vec![
        page(&["b9", "b8", "v1.0", "b7"], true),
        page(&["b6", "b5", "b4"], false),
    ])
    .await;
    let github = GitHub::new(Some(&address), None).unwrap();
    let found = walk(&github, "b5", "b8", READ_LIMIT).await.unwrap();
    assert_eq!(tags(&found), ["b8", "v1.0", "b7", "b6"]);
    assert_eq!(found[0].body.as_deref(), Some("change b8"));
    assert_eq!(count.load(Ordering::SeqCst), 2);
    // Stops at the first page when the installed release is on it.
    let found = walk(&github, "v1.0", "b9", READ_LIMIT).await.unwrap();
    assert_eq!(tags(&found), ["b9", "b8"]);
    assert_eq!(count.load(Ordering::SeqCst), 3);
    // The newest release not listed before the installed one, or the
    // installed one not listed at all: cannot be read.
    assert!(walk(&github, "b7", "b6", READ_LIMIT).await.is_err());
    assert!(walk(&github, "b1", "b8", READ_LIMIT).await.is_err());
}

#[tokio::test]
async fn s13_28_a_read_over_4_mib_not_a_list_of_objects_or_not_2xx_counts_as_no_release() {
    let huge = format!(
        r#"[{{"tag_name": "b2", "body": "{}"}}, {{"tag_name": "b1"}}]"#,
        "x".repeat(MAX_ANSWER)
    );
    // Without a length, read until the connection closes.
    let mut unsized_huge =
        b"HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\r\n".to_vec();
    unsized_huge.extend_from_slice(huge.as_bytes());
    for (case, served) in [
        ("over 4 MiB", answer(200, &huge, &[])),
        ("over 4 MiB, no length", unsized_huge),
        ("an object", answer(200, r#"{"tag_name": "b2"}"#, &[])),
        ("not JSON", answer(200, "<html>", &[])),
        ("500", answer(500, "[]", &[])),
        ("404", answer(404, "[]", &[])),
    ] {
        let (address, _) = github(vec![served]).await;
        let github = GitHub::new(Some(&address), None).unwrap();
        assert!(
            walk(&github, "b1", "b2", READ_LIMIT).await.is_err(),
            "{case}"
        );
    }
    // Just under the cap is read; an entry that is not a release object
    // is left out.
    let body = format!(
        r#"[1, "b3", {{"tag_name": 5}}, {{"tag_name": "b2", "body": "{}"}}, {{"tag_name": "b1"}}]"#,
        "y".repeat(MAX_ANSWER - 200)
    );
    let (address, _) = github(vec![answer(200, &body, &[])]).await;
    let github = GitHub::new(Some(&address), None).unwrap();
    let found = walk(&github, "b1", "b2", READ_LIMIT).await.unwrap();
    assert_eq!(tags(&found), ["b2"]);
}

#[tokio::test]
async fn s13_28_s13_9_a_rate_limit_answer_starts_the_hold() {
    let (address, _) = github(vec![answer(403, "{}", &["X-RateLimit-Remaining: 0"])]).await;
    let hold = Hold::default();
    let github = GitHub::new(Some(&address), None)
        .unwrap()
        .with_hold(hold.clone());
    assert!(walk(&github, "b1", "b2", READ_LIMIT).await.is_err());
    assert!(hold.remaining().is_some());
}

#[tokio::test]
async fn s13_28_each_read_has_a_6_second_limit() {
    assert_eq!(READ_LIMIT, Duration::from_secs(6));
    // Connections are taken by the system but never answered.
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}", silent.local_addr().unwrap());
    let github = GitHub::new(Some(&address), None).unwrap();
    let started = Instant::now();
    let read = walk(&github, "b1", "b2", Duration::from_millis(300)).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(read.is_err());
    // A page that sends its headers, then stalls in the middle of its body.
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let stalling = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buffer = [0; 1024];
            let _ = socket.read(&mut buffer).await;
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n[{\"tag_name\"")
                .await;
            tokio::time::sleep(Duration::from_secs(30)).await;
        }
    });
    let github = GitHub::new(Some(&stalling), None).unwrap();
    let started = Instant::now();
    let read = walk(&github, "b1", "b2", Duration::from_millis(300)).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(read.is_err());
    drop(silent);
}

/// [`between`]'s releases, when it reached the installed release.
async fn walk(
    github: &GitHub,
    installed: &str,
    latest: &str,
    limit: Duration,
) -> Result<Vec<NoteRelease>, String> {
    let mut found = Vec::new();
    between(github, installed, latest, limit, &mut found)
        .await
        .map(|()| found)
}

#[tokio::test]
async fn s13_28_large_releases_are_read_in_pages_under_4_mib() {
    // As llama.cpp's real releases (about 73 KB each): 100 a page would be
    // over 4 MiB.
    let size = 80_000;
    let big = release_list(160, 100, size);
    assert!(
        big.iter()
            .take(100)
            .map(|release| release.to_string().len())
            .sum::<usize>()
            > MAX_ANSWER
    );
    let (address, asked) = serving_list(big).await;
    let github = GitHub::new(Some(&address), None).unwrap();
    let found = walk(&github, "b105", "b160", READ_LIMIT).await.unwrap();
    assert_eq!(found.len(), 55);
    assert_eq!(found[0].tag_name, "b160");
    let asked = asked.lock().unwrap().clone();
    assert_eq!(
        asked,
        [
            "per_page=25&page=1",
            "per_page=25&page=2",
            "per_page=25&page=3"
        ]
    );
    assert_eq!((PER_PAGE, MAX_PAGES), (25, 10));
}

#[tokio::test]
async fn s13_28_s13_29_an_installed_release_not_reached_gives_what_was_read() {
    // 300 releases above the installed one: 10 pages of 25 do not reach it.
    let (address, asked) = serving_list(release_list(400, 99, 10)).await;
    let github = GitHub::new(Some(&address), None).unwrap();
    let mut found = Vec::new();
    let read = between(&github, "b99", "b400", READ_LIMIT, &mut found).await;
    assert!(read.is_err());
    assert_eq!(found.len(), 250);
    assert_eq!(found[0].tag_name, "b400");
    assert_eq!(asked.lock().unwrap().len(), 10);
}
