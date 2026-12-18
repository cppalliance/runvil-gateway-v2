//! Starting a fake as a separate process and stopping only that process, by
//! its handle.

use std::io::{BufRead as _, BufReader, Read};
use std::path::Path;
use std::process::{Child, ChildStdin, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::{Duration, Instant};

use crate::FakeError;

/// How long a fake may take to print its first line: generous, for a cold
/// start while a virus scanner looks at a new program.
pub const START_TIMEOUT: Duration = Duration::from_secs(60);

/// How long stopping waits for the process to be gone.
const STOP_DEADLINE: Duration = Duration::from_secs(10);

/// How often a running process is looked at while waiting for it.
const POLL: Duration = Duration::from_millis(20);

/// A process a test started. Its standard input is a pipe the test holds
/// (the web fakes stop when it closes), and its output is collected on
/// threads of its own. Dropping it stops the process by its handle if it is
/// still running.
#[derive(Debug)]
pub struct FakeProcess {
    child: Child,
    stdin: Option<ChildStdin>,
    stdout: Arc<Mutex<String>>,
    stderr: Arc<Mutex<String>>,
    first_line: Receiver<String>,
    readers: Vec<thread::JoinHandle<()>>,
}

/// Collects `stream` into `text` line by line, sending the first line on
/// `first`.
fn collect(
    stream: Option<impl Read + Send + 'static>,
    text: Arc<Mutex<String>>,
    first: Option<Sender<String>>,
) -> Option<thread::JoinHandle<()>> {
    let stream = stream?;
    Some(thread::spawn(move || {
        let mut first = first;
        for line in BufReader::new(stream).lines() {
            let Ok(line) = line else {
                break;
            };
            if let Some(sender) = first.take() {
                let _ = sender.send(line.clone());
            }
            let mut text = text.lock().unwrap_or_else(PoisonError::into_inner);
            text.push_str(&line);
            text.push('\n');
        }
    }))
}

impl FakeProcess {
    /// Starts `command` with piped standard streams.
    ///
    /// # Errors
    ///
    /// When it cannot be started.
    pub fn spawn(mut command: Command) -> Result<Self, FakeError> {
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|source| FakeError::Io {
                action: "start",
                path: command.get_program().into(),
                source,
            })?;
        let stdout = Arc::new(Mutex::new(String::new()));
        let stderr = Arc::new(Mutex::new(String::new()));
        let (sender, first_line) = mpsc::channel();
        let readers = [
            collect(child.stdout.take(), Arc::clone(&stdout), Some(sender)),
            collect(child.stderr.take(), Arc::clone(&stderr), None),
        ]
        .into_iter()
        .flatten()
        .collect();
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            stdout,
            stderr,
            first_line,
            readers,
        })
    }

    /// The process id.
    #[must_use]
    pub fn id(&self) -> u32 {
        self.child.id()
    }

    /// Closes its standard input (a web fake then stops by itself).
    pub fn close_stdin(&mut self) {
        self.stdin = None;
    }

    /// The first line of standard output, waiting `timeout` at most.
    ///
    /// # Errors
    ///
    /// When none came in time (the process is left running).
    pub fn first_line(&self, timeout: Duration) -> Result<String, FakeError> {
        self.first_line.recv_timeout(timeout).map_err(|_| {
            FakeError::Process(format!(
                "process {} printed no line within {timeout:?}; its standard error: {}",
                self.child.id(),
                self.stderr()
            ))
        })
    }

    /// What it has written to standard output so far.
    #[must_use]
    pub fn stdout(&self) -> String {
        self.stdout
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// What it has written to standard error so far.
    #[must_use]
    pub fn stderr(&self) -> String {
        self.stderr
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// How it exited, if it has.
    ///
    /// # Errors
    ///
    /// When the process cannot be looked at.
    pub fn try_status(&mut self) -> Result<Option<ExitStatus>, FakeError> {
        let status = self.child.try_wait().map_err(|source| FakeError::Io {
            action: "look at",
            path: format!("process {}", self.child.id()).into(),
            source,
        })?;
        if status.is_some() {
            self.join_readers();
        }
        Ok(status)
    }

    /// Joins the output reader threads, if not joined yet.
    fn join_readers(&mut self) {
        for reader in self.readers.drain(..) {
            let _ = reader.join();
        }
    }

    /// Waits for it to exit, `timeout` at most; it is left running if it
    /// does not.
    ///
    /// # Errors
    ///
    /// When it is still running after `timeout`.
    pub fn wait(&mut self, timeout: Duration) -> Result<ExitStatus, FakeError> {
        let deadline = Instant::now() + timeout;
        loop {
            if let Some(status) = self.try_status()? {
                return Ok(status);
            }
            if Instant::now() >= deadline {
                return Err(FakeError::Process(format!(
                    "process {} still running after {timeout:?}",
                    self.child.id()
                )));
            }
            thread::sleep(POLL);
        }
    }

    /// Stops it by its handle at once and checks it is gone.
    ///
    /// # Errors
    ///
    /// When it is still running afterwards.
    pub fn kill(mut self) -> Result<(), FakeError> {
        if self.try_status()?.is_none() {
            let _ = self.child.kill();
        }
        self.wait(STOP_DEADLINE).map(|_| ())
    }

    /// Closes its standard input, gives it a moment to stop by itself, then
    /// stops it by its handle, and checks it is gone.
    ///
    /// # Errors
    ///
    /// When it is still running afterwards.
    pub fn stop(mut self) -> Result<(), FakeError> {
        self.stdin = None;
        if self.wait(Duration::from_secs(2)).is_err() {
            let _ = self.child.kill();
        }
        self.wait(STOP_DEADLINE).map(|_| ())
    }
}

impl Drop for FakeProcess {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.wait(STOP_DEADLINE);
        }
        self.join_readers();
    }
}

/// A running fake Hugging Face or fake GitHub, started by the test with
/// `--root <folder> --port 0`; it chose its own port and printed it.
#[derive(Debug)]
pub struct FakeServer {
    process: FakeProcess,
    port: u16,
}

impl FakeServer {
    /// Starts the fake program `exe` serving from `root`, and waits for it to
    /// say where it listens.
    ///
    /// # Errors
    ///
    /// When it cannot be started or does not say where it listens.
    pub fn start(exe: &Path, root: &Path) -> Result<Self, FakeError> {
        let mut command = Command::new(exe);
        command.arg("--root").arg(root).args(["--port", "0"]);
        let process = FakeProcess::spawn(command)?;
        let line = process.first_line(START_TIMEOUT)?;
        let port = line
            .strip_prefix("listening on http://127.0.0.1:")
            .and_then(|port| port.trim().parse().ok())
            .ok_or_else(|| FakeError::Process(format!("{} printed {line:?}", exe.display())))?;
        Ok(Self { process, port })
    }

    /// The port it listens on.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Its address, `http://127.0.0.1:<port>`, without a trailing `/`.
    #[must_use]
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// The process.
    #[must_use]
    pub fn process(&mut self) -> &mut FakeProcess {
        &mut self.process
    }

    /// Stops it (see [`FakeProcess::stop`]).
    ///
    /// # Errors
    ///
    /// When it is still running afterwards.
    pub fn stop(self) -> Result<(), FakeError> {
        self.process.stop()
    }
}
