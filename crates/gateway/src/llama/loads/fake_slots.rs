//! A model server on `127.0.0.1` for the tests of saving and restoring
//! conversations: it answers as a handler says and records what it was asked.

use std::fs;
use std::io::Read;
use std::io::Write;
use std::net::TcpListener;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc;
/// What the fake model server was asked.
#[derive(Debug, Clone)]
pub(super) struct Seen {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) headers: String,
    pub(super) body: String,
}

/// How the fake answers.
pub(super) enum Reply {
    Answer(u16, &'static str),
    /// Never answers (until the fake is dropped).
    Hang,
    /// Closes the connection with no answer.
    Close,
}

/// A model server on `127.0.0.1` that answers as `handler` says, after
/// `handler` has had a look at what was asked (it may write files).
pub(super) struct Fake {
    pub(super) port: u16,
    seen: Arc<Mutex<Vec<Seen>>>,
    _stop: mpsc::Sender<()>,
}

/// Reads one request from `stream`.
fn read_request(stream: &mut impl Read) -> Option<Seen> {
    let mut raw = Vec::new();
    let mut chunk = [0u8; 1024];
    let (head, mut body) = loop {
        let count = stream.read(&mut chunk).unwrap_or(0);
        if count == 0 {
            return None;
        }
        raw.extend(&chunk[..count]);
        if let Some(at) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            break (
                String::from_utf8_lossy(&raw[..at]).into_owned(),
                raw[at + 4..].to_vec(),
            );
        }
    };
    let length = head
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .and_then(|n| n.trim().parse::<usize>().ok())
        })
        .unwrap_or(0);
    while body.len() < length {
        let count = stream.read(&mut chunk).unwrap_or(0);
        if count == 0 {
            break;
        }
        body.extend(&chunk[..count]);
    }
    let mut first = head.lines().next().unwrap_or_default().split(' ');
    Some(Seen {
        method: first.next().unwrap_or_default().to_owned(),
        path: first.next().unwrap_or_default().to_owned(),
        headers: head.to_ascii_lowercase(),
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

impl Fake {
    pub(super) fn new(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Vec::new()));
        let (stop, wait) = mpsc::channel::<()>();
        let wait = Arc::new(Mutex::new(wait));
        let handler = Arc::new(handler);
        let log = Arc::clone(&seen);
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { return };
                let handler = Arc::clone(&handler);
                let log = Arc::clone(&log);
                let wait = Arc::clone(&wait);
                std::thread::spawn(move || {
                    let Some(seen) = read_request(&mut stream) else {
                        return;
                    };
                    log.lock().unwrap().push(seen.clone());
                    match handler(&seen) {
                        Reply::Answer(status, text) => {
                            let _ = write!(
                                stream,
                                "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                                text.len()
                            );
                        }
                        Reply::Hang => {
                            let _ = wait.lock().unwrap().recv();
                        }
                        Reply::Close => {}
                    }
                });
            }
        });
        Self {
            port,
            seen,
            _stop: stop,
        }
    }

    pub(super) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    pub(super) fn paths(&self) -> Vec<String> {
        self.seen().into_iter().map(|seen| seen.path).collect()
    }
}

/// The file a save request names, written with `size` bytes in `folder`.
pub(super) fn write_named(folder: &Path, seen: &Seen, size: usize) {
    let body: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
    let name = body["filename"].as_str().unwrap();
    fs::write(folder.join(name), vec![b'x'; size]).unwrap();
}

pub(super) fn slot_id(seen: &Seen) -> u32 {
    seen.path
        .strip_prefix("/slots/")
        .and_then(|rest| rest.split('?').next())
        .and_then(|id| id.parse().ok())
        .unwrap()
}

/// A fake whose `GET /slots` answers `listing` and whose saves answer by
/// `per_slot`, after writing a file of 100 bytes.
pub(super) fn lists(
    folder: PathBuf,
    listing: (u16, &'static str),
    per_slot: impl Fn(u32) -> Reply + Send + Sync + 'static,
) -> Fake {
    Fake::new(move |seen| {
        if seen.method == "GET" {
            return Reply::Answer(listing.0, listing.1);
        }
        write_named(&folder, seen, 100);
        per_slot(slot_id(seen))
    })
}
