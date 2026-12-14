//! A folder per unit test inside the temporary folder, removed at the end
//! and checked to be gone (R-40).

use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
/// One test's folder.
pub(crate) struct Scratch(PathBuf);

impl Scratch {
    /// A fresh folder for the test `test`.
    pub(crate) fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-llama-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    /// The folder.
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// `relative` inside the folder.
    pub(crate) fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.0.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

/// Answers every request on a loopback port with `answer` (a whole HTTP
/// answer) and closes; its address, `http://127.0.0.1:<port>`.
pub(crate) async fn serving(answer: Vec<u8>) -> String {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let _ = socket.write_all(&answer).await;
            let _ = socket.shutdown().await;
        }
    });
    address
}

/// Serves `releases` on a loopback port as GitHub's release list does, by
/// `per_page` and `page`, with `rel="next"` while more follow. Its address,
/// and the queries asked.
pub(crate) async fn serving_list(
    releases: Vec<serde_json::Value>,
) -> (String, std::sync::Arc<std::sync::Mutex<Vec<String>>>) {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    let asked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let noted = std::sync::Arc::clone(&asked);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut request = Vec::new();
            let mut buffer = [0; 1024];
            while !request.windows(4).any(|window| window == b"\r\n\r\n") {
                match socket.read(&mut buffer).await {
                    Ok(0) | Err(_) => break,
                    Ok(read) => request.extend_from_slice(&buffer[..read]),
                }
            }
            let text = String::from_utf8_lossy(&request).into_owned();
            let query = text
                .split_whitespace()
                .nth(1)
                .and_then(|path| path.split_once('?'))
                .map_or_else(String::new, |(_, query)| query.to_owned());
            noted.lock().unwrap().push(query.clone());
            let number = |name: &str| {
                query
                    .split('&')
                    .find_map(|field| field.strip_prefix(&format!("{name}=")))
                    .and_then(|value| value.parse::<usize>().ok())
                    .unwrap_or(1)
            };
            let (per_page, page) = (number("per_page"), number("page"));
            let start = (per_page * (page - 1)).min(releases.len());
            let end = (start + per_page).min(releases.len());
            let body = serde_json::Value::Array(releases[start..end].to_vec()).to_string();
            let next = if end < releases.len() {
                "Link: <http://127.0.0.1/x>; rel=\"next\"\r\n"
            } else {
                ""
            };
            let served = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{next}Connection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(served.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    (address, asked)
}

/// Releases `b<from>` down to `b<to>`, newest first, each with notes
/// `change <number>` and a second line of `size` bytes.
pub(crate) fn release_list(from: u32, to: u32, size: usize) -> Vec<serde_json::Value> {
    (to..=from)
        .rev()
        .map(|number| {
            serde_json::json!({
                "tag_name": format!("b{number}"),
                "body": format!("change {number}\n{}", "x".repeat(size)),
            })
        })
        .collect()
}

/// A value that is not valid Unicode, for testing non-UTF-8 environment variables.
pub(crate) fn not_text() -> std::ffi::OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        std::ffi::OsString::from_wide(&[0x0064, 0xD800])
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt as _;
        std::ffi::OsString::from_vec(vec![b'd', 0xFF])
    }
}
