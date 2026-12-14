//! GitHub host-allowlist, token-confinement, and redirect-limit tests
//! (S-13.3, S-13.8, decision 620).

use super::{
    github_redirect_policy, github_token_allowed, outside_client, trusted_github_file_url,
};
use crate::error::causes;
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

#[test]
fn s13_8_token_is_allowed_only_on_official_github_api_https_443_without_credentials() {
    assert!(github_token_allowed("https://api.github.com"));
    assert!(github_token_allowed("https://api.github.com:443/"));
    assert!(!github_token_allowed("http://api.github.com"));
    assert!(!github_token_allowed("https://api.github.com:8443"));
    assert!(!github_token_allowed("https://user@api.github.com"));
    assert!(!github_token_allowed("https://:secret@api.github.com"));
    assert!(!github_token_allowed("http://127.0.0.1:5000"));
}

#[test]
fn s13_3_d620_only_github_s_own_hosts_are_trusted_for_the_file() {
    for (url, local_api, trusted) in [
        (
            "https://github.com/ggml-org/llama.cpp/releases/download/b1/x.zip",
            false,
            true,
        ),
        (
            "https://objects.githubusercontent.com/github-production-release-asset/x",
            false,
            true,
        ),
        (
            "https://release-assets.githubusercontent.com/github-production-release-asset/x",
            false,
            true,
        ),
        ("https://GitHub.com/x", false, true),
        ("https://github.com:443/x", false, true),
        ("http://github.com/x", false, false),
        ("https://github.com:8443/x", false, false),
        ("https://api.github.com/x", false, false),
        ("https://evil.example/x", false, false),
        ("https://github.com.evil.example/x", false, false),
        ("https://evil.example@github.com/x", false, false),
        ("https://:secret@github.com/x", false, false),
        // Loopback is trusted only when the API is a test stand-in on this computer.
        ("http://127.0.0.1:5000/x", false, false),
        ("http://127.0.0.1:5000/x", true, true),
        ("http://localhost:5000/x", true, true),
        ("http://[::1]:5000/x", true, true),
        ("http://evil.example/x", true, false),
        ("not an address", true, false),
    ] {
        assert_eq!(
            trusted_github_file_url(url, local_api),
            trusted,
            "{url} {local_api}"
        );
    }
}

/// A loopback server redirecting `/hop/<n>` down to `/hop/0` and `/away` off
/// GitHub.
async fn redirecting() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let base = address.clone();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let base = base.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buffer[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&request);
                let path = text.split_whitespace().nth(1).unwrap_or("/");
                let reply = match path.strip_prefix("/hop/") {
                    Some("0") => {
                        "HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\narrived"
                            .to_owned()
                    }
                    Some(left) => {
                        let left: u32 = left.parse().unwrap();
                        format!(
                            "HTTP/1.1 302 Found\r\nLocation: {base}/hop/{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                            left - 1
                        )
                    }
                    None => {
                        "HTTP/1.1 302 Found\r\nLocation: http://example.invalid/x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_owned()
                    }
                };
                let _ = socket.write_all(reply.as_bytes()).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    address
}

fn test_client(local_api: bool) -> reqwest::Client {
    outside_client()
        .connect_timeout(Duration::from_secs(5))
        .read_timeout(Duration::from_secs(5))
        .redirect(github_redirect_policy(local_api))
        .build()
        .unwrap()
}

#[tokio::test]
async fn s13_3_d620_redirects_go_only_to_github_and_at_most_five() {
    let address = redirecting().await;
    let client = test_client(true);
    let answer = client.get(format!("{address}/hop/5")).send().await.unwrap();
    assert_eq!(answer.status(), 200);
    assert_eq!(answer.text().await.unwrap(), "arrived");
    let why = causes(
        &client
            .get(format!("{address}/hop/6"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(why.contains("too many redirects"), "{why}");
    let why = causes(
        &client
            .get(format!("{address}/away"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(
        why.contains(
            "a redirect to http://example.invalid/x, which is not one of GitHub's addresses"
        ),
        "{why}"
    );
    let strict = test_client(false);
    let why = causes(
        &strict
            .get(format!("{address}/hop/1"))
            .send()
            .await
            .unwrap_err(),
    );
    assert!(
        why.contains("which is not one of GitHub's addresses"),
        "{why}"
    );
}
