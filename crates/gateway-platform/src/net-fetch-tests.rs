//! Tests for digest-verified GitHub release asset downloading (S-13.8,
//! S-13.11, S-13.12).

use super::{GitHubAsset, download_github_asset, github_asset_request};
use crate::scratch::Scratch;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

/// Serves `answer` to every TCP connection on an ephemeral loopback port.
async fn serving(answer: Vec<u8>) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut request = Vec::new();
                let mut buffer = [0u8; 1024];
                while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buffer).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => request.extend_from_slice(&buffer[..n]),
                    }
                }
                let _ = socket.write_all(&answer).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    address
}

#[test]
fn s13_8_a_file_download_never_carries_the_token() {
    let client = reqwest::Client::new();
    let asset = GitHubAsset {
        name: "llama-b12503-bin-win-vulkan-x64.zip".to_owned(),
        size: 1,
        digest: None,
        browser_download_url: "https://api.github.com/download/x.zip".to_owned(),
    };
    let request = github_asset_request(&client, &asset).build().unwrap();
    assert!(request.headers().get("authorization").is_none());
    assert_eq!(
        request.url().as_str(),
        "https://api.github.com/download/x.zip"
    );
}

/// OVERNIGHT-DECISIONS.md 185: the second download after a checksum
/// mismatch does not take the progress back to 0.
#[tokio::test]
async fn s13_12_progress_never_goes_backwards_when_downloading_again() {
    let scratch = Scratch::new("fetch_progress_backwards");
    let body = vec![7u8; 4096];
    let mut answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(&body);
    let address = serving(answer).await;
    let asset = GitHubAsset {
        name: "llama-b1-bin-win-cpu-x64.zip".to_owned(),
        size: body.len() as u64,
        digest: None,
        browser_download_url: format!("{address}/x.zip"),
    };
    let mut heard = Vec::new();
    let mut progress = |done: u64, _total: u64| heard.push(done);
    let client = reqwest::Client::new();
    let folder = scratch.join("download");
    let result = download_github_asset(&client, "b1", &asset, "0000", &folder, &mut progress).await;
    assert!(
        result
            .unwrap_err()
            .to_string()
            .contains("checksum mismatch after retry")
    );
    assert_eq!(heard.last(), Some(&4096));
    assert!(heard.windows(2).all(|pair| pair[0] <= pair[1]), "{heard:?}");
}

/// S-13.11: the checksum check is by file content, not by the file's kind:
/// a `.tar.gz` build that does not match its published checksum is refused
/// (and so never reaches the unpacking).
#[tokio::test]
async fn s13_11_a_tar_gz_with_the_wrong_checksum_is_refused() {
    let scratch = Scratch::new("fetch_targz_checksum");
    let body = vec![9u8; 64];
    let mut answer = format!(
        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .into_bytes();
    answer.extend_from_slice(&body);
    let address = serving(answer).await;
    let asset = GitHubAsset {
        name: "llama-b1-bin-ubuntu-x64.tar.gz".to_owned(),
        size: body.len() as u64,
        digest: None,
        browser_download_url: format!("{address}/x.tar.gz"),
    };
    let client = reqwest::Client::new();
    let folder = scratch.join("download");
    let error = download_github_asset(&client, "b1", &asset, "0000", &folder, &mut |_, _| {})
        .await
        .unwrap_err()
        .to_string();
    assert!(
        error.starts_with("llama-b1-bin-ubuntu-x64.tar.gz checksum mismatch after retry"),
        "{error}"
    );
    assert!(!folder.exists());
}
