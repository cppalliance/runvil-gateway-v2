//! A Gateway started through the `ctrl-c` helper
//! ([`GatewayCommand::in_own_console`](super::GatewayCommand::in_own_console)),
//! so a test can send it Ctrl+C alone.

use std::io::Write as _;
use std::process::Child;
use std::thread;
use std::time::{Duration, Instant};

use super::collector::Collector;
use super::{POLL, RunningGateway};
use crate::HarnessError;

/// The start of the helper's standard-error line naming the Gateway's
/// process id (`src/bin/ctrl-c.rs`).
const STARTED: &str = "ctrl-c: started process ";

/// How long the helper gets to start the Gateway.
const START_TIMEOUT: Duration = Duration::from_secs(10);

/// The Gateway's process id, as the helper `child` announced it on its
/// standard error (`stderr`).
pub(super) fn announced_pid(stderr: &Collector, child: &mut Child) -> Result<u32, HarnessError> {
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        let text = stderr.so_far();
        let pid = text
            .lines()
            .find_map(|line| line.strip_prefix(STARTED))
            .and_then(|pid| pid.trim().parse().ok());
        if let Some(pid) = pid {
            return Ok(pid);
        }
        if Instant::now() >= deadline || !matches!(child.try_wait(), Ok(None)) {
            return Err(HarnessError::Executable(format!(
                "the ctrl-c helper did not start the Gateway: {text}"
            )));
        }
        thread::sleep(POLL);
    }
}

impl RunningGateway {
    /// Asks the `ctrl-c` helper to send this Gateway Ctrl+C.
    ///
    /// # Errors
    ///
    /// When the Gateway was not started through the helper, or the helper
    /// cannot be told.
    pub fn ctrl_c(&mut self) -> Result<(), HarnessError> {
        let io = |source| HarnessError::Io {
            action: "ask to send Ctrl+C through",
            path: "the ctrl-c helper".into(),
            source,
        };
        let stdin = self.stdin.as_mut().ok_or_else(|| {
            io(std::io::Error::new(
                std::io::ErrorKind::Unsupported,
                "the Gateway was not started with in_own_console",
            ))
        })?;
        stdin
            .write_all(b"ctrl-c\n")
            .and_then(|()| stdin.flush())
            .map_err(io)
    }
}
