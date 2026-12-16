//! What a test needs to know about a process it can see: when it started,
//! as the Gateway's record of model servers holds it, in whole
//! seconds since the Unix epoch. Read only, through Windows PowerShell's
//! `Get-Process` (no `unsafe` code in this crate); nothing here stops a
//! process.

use std::fmt::Write as _;
use std::process::{Command, Stdio};

/// When each process of `pids` started, in whole seconds since the Unix
/// epoch, in order; `None` for one that cannot be read (no such process, or
/// not on Windows).
#[must_use]
pub fn started_seconds_of(pids: &[u32]) -> Vec<Option<u64>> {
    let mut script = String::from("$ErrorActionPreference = 'SilentlyContinue';");
    for pid in pids {
        let _ = write!(
            script,
            " $p = Get-Process -Id {pid}; if ($p) {{ ([DateTimeOffset]$p.StartTime).ToUnixTimeSeconds() }} else {{ 'none' }};"
        );
    }
    let output = if cfg!(windows) {
        Command::new("powershell")
            .args(["-NoProfile", "-NonInteractive", "-Command", &script])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()
    } else {
        None
    };
    let text = output.map_or_else(String::new, |output| {
        String::from_utf8_lossy(&output.stdout).into_owned()
    });
    let mut lines = text.lines().map(|line| line.trim().parse::<u64>().ok());
    pids.iter().map(|_| lines.next().flatten()).collect()
}

/// When process `pid` started ([`started_seconds_of`]).
#[must_use]
pub fn started_seconds(pid: u32) -> Option<u64> {
    started_seconds_of(&[pid]).pop().flatten()
}
