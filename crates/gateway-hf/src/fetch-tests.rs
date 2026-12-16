use super::{Job, Origin, fetch_job_with_limits, jittered_wait_from_sample, part_path};
use crate::error::HfError;
use crate::hub::{Hub, Redirects};
use crate::scratch::Scratch;
use gateway_platform::{hex_encode, sha256};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

fn no_wait(_: usize) -> Duration {
    Duration::ZERO
}

async fn spawn_chunked_range_server(
    payload: Vec<u8>,
    chunk_bytes: usize,
) -> (String, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            count.fetch_add(1, Ordering::SeqCst);
            let data = payload.clone();
            tokio::spawn(async move {
                let mut req = Vec::new();
                let mut buf = [0u8; 1024];
                while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                    match socket.read(&mut buf).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => req.extend_from_slice(&buf[..n]),
                    }
                }
                let text = String::from_utf8_lossy(&req);
                let start = text
                    .lines()
                    .find_map(|line| {
                        line.to_ascii_lowercase()
                            .strip_prefix("range: bytes=")
                            .and_then(|rest| rest.trim().strip_suffix('-'))
                            .and_then(|n| n.parse::<usize>().ok())
                    })
                    .unwrap_or(0);
                let total = data.len();
                if start >= total {
                    let head = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    let _ = socket.write_all(head.as_bytes()).await;
                    let _ = socket.shutdown().await;
                    return;
                }
                let chunk_end = (start + chunk_bytes).min(total);
                let header = if start > 0 {
                    format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {start}-{}/{total}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        total - 1,
                        total - start
                    )
                } else {
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {total}\r\nConnection: close\r\n\r\n"
                    )
                };
                let _ = socket.write_all(header.as_bytes()).await;
                let _ = socket.write_all(&data[start..chunk_end]).await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (addr, requests)
}

#[tokio::test]
async fn forward_byte_progress_resets_stalled_counter_beyond_sixty_four_attempts() {
    let dir = Scratch::new("fetch-70-chunks");
    // 70 chunks (> 64!) of 100 bytes = 7,000 bytes total: proves multi-chunk
    // progressing downloads are never killed by an arbitrary 64-attempt ceiling.
    let payload: Vec<u8> = (0..7_000u32).map(|i| (i % 251) as u8).collect();
    let expected_sha = hex_encode(&sha256(&payload));
    let (addr, requests) = spawn_chunked_range_server(payload.clone(), 100).await;

    let hub = Hub::new(&addr, None).unwrap();
    let target = dir.join("model.gguf");
    let url = format!("{addr}/org/repo/resolve/main/model.gguf");
    let job = Job {
        url: &url,
        target: &target,
        shown: "model.gguf",
        size: Some(payload.len() as u64),
        sha256: Some(&expected_sha),
        origin: Origin::Hub { repo: "org/repo" },
        redirects: Redirects::Any,
    };
    fetch_job_with_limits(&hub, job, &mut |_, _| {}, &|| true, 4, 64, no_wait)
        .await
        .unwrap();
    assert_eq!(requests.load(Ordering::SeqCst), 70);
    assert_eq!(std::fs::read(&target).unwrap(), payload);
}

#[tokio::test]
async fn stale_part_reset_rebases_high_water_so_resumed_retries_succeed() {
    let dir = Scratch::new("fetch-stale-part-rebase");
    let payload: Vec<u8> = (0..4_000u32).map(|i| (i % 251) as u8).collect();
    let expected_sha = hex_encode(&sha256(&payload));
    let (addr, requests) = spawn_chunked_range_server(payload.clone(), 1_000).await;

    let hub = Hub::new(&addr, None).unwrap();
    let target = dir.join("linked.gguf");
    // Pre-seed a stale 5,000-byte `.part` for a pinned link (`size: None`) whose
    // real file is 4,000 bytes: Try 1 gets 416 and deletes `.part`, rebasing
    // `high_water` to 0 so Tries 2..=5 (1,000 bytes each) succeed cleanly!
    std::fs::write(part_path(&target), vec![b'z'; 5_000]).unwrap();
    let url = format!("{addr}/linked.gguf");
    let job = Job {
        url: &url,
        target: &target,
        shown: "linked.gguf",
        size: None,
        sha256: Some(&expected_sha),
        origin: Origin::Link { host: "127.0.0.1" },
        redirects: Redirects::Any,
    };
    fetch_job_with_limits(&hub, job, &mut |_, _| {}, &|| true, 4, 512, no_wait)
        .await
        .unwrap();
    assert_eq!(requests.load(Ordering::SeqCst), 5);
    assert_eq!(std::fs::read(&target).unwrap(), payload);
}

#[tokio::test]
async fn one_byte_drip_server_fails_to_clear_progress_step_and_aborts_in_four_tries() {
    let dir = Scratch::new("fetch-1byte-drip");
    let payload = vec![b'a'; 1_000_000];
    let (addr, requests) = spawn_chunked_range_server(payload.clone(), 1).await;

    let hub = Hub::new(&addr, None).unwrap();
    let target = dir.join("model.gguf");
    let url = format!("{addr}/org/repo/resolve/main/model.gguf");
    let job = Job {
        url: &url,
        target: &target,
        shown: "model.gguf",
        size: Some(payload.len() as u64),
        sha256: None,
        origin: Origin::Hub { repo: "org/repo" },
        redirects: Redirects::Any,
    };
    let err = fetch_job_with_limits(&hub, job, &mut |_, _| {}, &|| true, 4, 65_536, no_wait)
        .await
        .unwrap_err();
    assert!(
        matches!(err, HfError::DownloadGaveUp { tries: 4, .. }),
        "{err:?}"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 4);
}

#[tokio::test]
async fn zero_progress_503_gives_up_after_four_tries() {
    let dir = Scratch::new("fetch-stalled-503");
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            count.fetch_add(1, Ordering::SeqCst);
            let mut req = Vec::new();
            let mut buf = [0u8; 1024];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req.extend_from_slice(&buf[..n]),
                }
            }
            let _ = socket
                .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 4\r\nConnection: close\r\n\r\nbusy")
                .await;
            let _ = socket.shutdown().await;
        }
    });

    let hub = Hub::new(&addr, None).unwrap();
    let target = dir.join("model.gguf");
    let url = format!("{addr}/org/repo/resolve/main/model.gguf");
    let job = Job {
        url: &url,
        target: &target,
        shown: "model.gguf",
        size: Some(100),
        sha256: None,
        origin: Origin::Hub { repo: "org/repo" },
        redirects: Redirects::Any,
    };
    let err = fetch_job_with_limits(&hub, job, &mut |_, _| {}, &|| true, 4, 64, no_wait)
        .await
        .unwrap_err();
    assert_eq!(requests.load(Ordering::SeqCst), 4);
    assert_eq!(
        err.to_string(),
        "downloading model.gguf gave up after 4 tries: Hugging Face answered 503 for org/repo"
    );
}

#[tokio::test]
async fn ignored_range_without_advancing_high_water_does_not_reset_stalled_tries() {
    let dir = Scratch::new("fetch-ignored-range-cap");
    let requests = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&requests);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            count.fetch_add(1, Ordering::SeqCst);
            let mut req = Vec::new();
            let mut buf = [0u8; 1024];
            while !req.windows(4).any(|w| w == b"\r\n\r\n") {
                match socket.read(&mut buf).await {
                    Ok(0) | Err(_) => break,
                    Ok(n) => req.extend_from_slice(&buf[..n]),
                }
            }
            let _ = socket
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 200\r\nConnection: close\r\n\r\n")
                .await;
            let _ = socket.write_all(&[b'x'; 50]).await;
            let _ = socket.shutdown().await;
        }
    });

    let hub = Hub::new(&addr, None).unwrap();
    let target = dir.join("model.gguf");
    let url = format!("{addr}/org/repo/resolve/main/model.gguf");
    let job = Job {
        url: &url,
        target: &target,
        shown: "model.gguf",
        size: Some(200),
        sha256: None,
        origin: Origin::Hub { repo: "org/repo" },
        redirects: Redirects::Any,
    };
    let err = fetch_job_with_limits(&hub, job, &mut |_, _| {}, &|| true, 4, 25, no_wait)
        .await
        .unwrap_err();
    assert!(
        matches!(err, HfError::DownloadGaveUp { tries: 5, .. }),
        "{err:?}"
    );
    assert_eq!(requests.load(Ordering::SeqCst), 5);
}

#[test]
fn jittered_wait_stays_within_twenty_percent_bounds() {
    for (streak, min_ms, base_ms, max_ms) in [
        (1, 400, 500, 600),
        (2, 800, 1000, 1200),
        (3, 1200, 1500, 1800),
        (9, 1200, 1500, 1800),
    ] {
        assert_eq!(
            jittered_wait_from_sample(streak, Some(0)),
            Duration::from_millis(min_ms)
        );
        assert_eq!(
            jittered_wait_from_sample(streak, None),
            Duration::from_millis(base_ms)
        );
        for raw in 0..=512u64 {
            let wait = jittered_wait_from_sample(streak, Some(raw));
            assert!(
                wait >= Duration::from_millis(min_ms) && wait <= Duration::from_millis(max_ms),
                "streak {streak}, sample {raw} produced {wait:?}"
            );
        }
    }
}
