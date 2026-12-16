//! Running `cloudflared` as a quick tunnel to the public address's own
//! listener, and reading the address it reports.
//!
//! It is started with no console window in a job object of its own
//! (`gateway_platform::spawn_tree`), whose handle only this Gateway
//! holds: ending the job ends it, and Windows ends it with the Gateway
//! however the Gateway ends, so it never outlives it. Its standard output
//! and error are read line by line on threads of their own, for the
//! address (`super::address`) and then for the log, so it never blocks
//! on a full pipe.

use gateway_platform::Tree;
use gateway_platform::spawn_tree;
use std::io::BufRead as _;
use std::io::BufReader;
use std::io::Read;
use std::path::Path;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;
use tokio::sync::Notify;
use tokio::sync::mpsc;
/// How long `cloudflared` gets to report its address (S-3.21's plan: 30 s).
pub(crate) const ADDRESS_LIMIT: Duration = Duration::from_secs(30);

/// How long, after it is ended, a thread looks for it to be gone.
const END_WAIT: Duration = Duration::from_secs(2);

/// The arguments for a quick tunnel to `http://127.0.0.1:<port>`.
pub(crate) fn args(port: u16) -> Vec<String> {
    vec![
        "tunnel".to_owned(),
        "--no-autoupdate".to_owned(),
        "--url".to_owned(),
        format!("http://127.0.0.1:{port}"),
    ]
}

/// A running `cloudflared`; ended by [`Process::end`], or by dropping it.
#[derive(Debug)]
pub(crate) struct Process {
    child: Arc<Mutex<Child>>,
    tree: Tree,
}

impl Process {
    /// Ends it at once, by its job and its handle, never waiting: a thread
    /// of its own looks for it to be gone, for up to [`END_WAIT`], so it
    /// leaves nothing behind.
    pub(crate) fn end(&self) {
        self.tree.end();
        let _ = self
            .child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kill();
        let child = Arc::clone(&self.child);
        drop(std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + END_WAIT;
            while std::time::Instant::now() < deadline {
                let gone = !matches!(
                    child
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .try_wait(),
                    Ok(None)
                );
                if gone {
                    return;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
        }));
    }

    /// How it ended, once it has; `None` while it runs.
    pub(crate) fn ended(&self) -> Option<String> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        match child.try_wait() {
            Ok(Some(status)) => Some(format!("cloudflared exited ({status})")),
            Ok(None) => None,
            Err(error) => Some(format!("cloudflared cannot be watched ({error})")),
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.end();
    }
}

/// Bounded line backlog for `cloudflared` stdout/stderr.
pub(crate) const LINE_BACKLOG: usize = 256;

/// Output stream from a spawned `cloudflared` process.
pub(crate) struct Lines {
    rx: mpsc::Receiver<String>,
    found: Arc<OnceLock<String>>,
    notify: Arc<Notify>,
}

impl Lines {
    fn channel(capacity: usize) -> (LineSink, Self) {
        let (tx, rx) = mpsc::channel(capacity);
        let found = Arc::new(OnceLock::new());
        let notify = Arc::new(Notify::new());
        let sink = LineSink {
            tx,
            found: Arc::clone(&found),
            notify: Arc::clone(&notify),
        };
        (sink, Self { rx, found, notify })
    }
}

#[derive(Clone)]
pub(crate) struct LineSink {
    tx: mpsc::Sender<String>,
    found: Arc<OnceLock<String>>,
    notify: Arc<Notify>,
}

/// Starts `program` as a quick tunnel to `port`, and waits up to `limit`
/// for the address it reports: the process and the address, or why not
/// (it is then ended).
#[cfg(test)]
pub(crate) async fn start(
    program: &Path,
    port: u16,
    limit: Duration,
) -> Result<(Process, String), String> {
    let (process, lines) = spawn(program, port)?;
    match address(lines, limit).await {
        Ok(address) => Ok((process, address)),
        Err(why) => {
            process.end();
            Err(why)
        }
    }
}

/// Starts `program` as a quick tunnel to `port`: the process and its
/// output, or why not.
pub(in crate::tunnel) fn spawn(program: &Path, port: u16) -> Result<(Process, Lines), String> {
    let mut command = Command::new(program);
    command
        .args(args(port))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let (mut child, tree) = spawn_tree(&mut command)
        .map_err(|error| format!("cloudflared cannot be started: {error}"))?;
    let (sink, heard) = Lines::channel(LINE_BACKLOG);
    read_lines(child.stdout.take(), sink.clone());
    read_lines(child.stderr.take(), sink);
    let process = Process {
        child: Arc::new(Mutex::new(child)),
        tree,
    };
    Ok((process, heard))
}

/// The address `cloudflared` reports in `heard`, within `limit`, or why
/// not (it ended first, or took too long). The rest of its output then
/// goes to the log, so its pipes never fill.
pub(in crate::tunnel) async fn address(heard: Lines, limit: Duration) -> Result<String, String> {
    let Lines {
        mut rx,
        found,
        notify,
    } = heard;
    let outcome = tokio::time::timeout(limit, async {
        loop {
            if let Some(address) = found.get() {
                return Ok(address.clone());
            }
            tokio::select! {
                () = notify.notified() => {
                    if let Some(address) = found.get() {
                        return Ok(address.clone());
                    }
                }
                line = rx.recv() => {
                    let Some(line) = line else {
                        if let Some(address) = found.get() {
                            return Ok(address.clone());
                        }
                        return Err("cloudflared ended without reporting the public address".to_owned());
                    };
                    tracing::debug!("cloudflared: {line}");
                    if let Some(address) = crate::tunnel::find(&line) {
                        return Ok(address);
                    }
                }
            }
        }
    })
    .await
    .unwrap_or_else(|_| {
        found.get().cloned().ok_or_else(|| {
            format!(
                "cloudflared did not report the public address within {} seconds",
                limit.as_secs_f32()
            )
        })
    });
    if outcome.is_ok() {
        drop(tokio::spawn(async move {
            while let Some(line) = rx.recv().await {
                tracing::debug!("cloudflared: {line}");
            }
        }));
    }
    outcome
}

/// Sends each line of `stream` to `sink`, on a thread of its own, until
/// it ends. When `sink` is full, excess lines are dropped (with a one-shot
/// warning) while draining the pipe so `cloudflared` never blocks, after
/// recording any quick-tunnel URL in `sink.found`.
fn read_lines(stream: Option<impl Read + Send + 'static>, sink: LineSink) {
    let Some(stream) = stream else {
        return;
    };
    drop(std::thread::spawn(move || {
        let mut warned = false;
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else {
                break;
            };
            if !push_line(&sink, line, &mut warned) {
                break;
            }
        }
    }));
}

pub(in crate::tunnel) fn push_line(sink: &LineSink, line: String, warned: &mut bool) -> bool {
    if sink.found.get().is_none()
        && let Some(address) = crate::tunnel::find(&line)
        && sink.found.set(address).is_ok()
    {
        sink.notify.notify_one();
    }
    match sink.tx.try_send(line) {
        Ok(()) => true,
        Err(mpsc::error::TrySendError::Full(_)) => {
            if !*warned {
                *warned = true;
                tracing::warn!(
                    "cloudflared output queue is full ({LINE_BACKLOG} lines); dropping excess lines"
                );
            }
            true
        }
        Err(mpsc::error::TrySendError::Closed(_)) => false,
    }
}

#[cfg(test)]
#[path = "run-tests.rs"]
mod tests;
