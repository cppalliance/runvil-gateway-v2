//! Running `llama-server` process registry (`gateway.children.json`) and
//! identity-verified leftover termination on startup.

use gateway_platform::{RunningProcess, atomic_save, child_started_secs, own_process_identity};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

pub(crate) const RECORD_FILE: &str = "gateway.children.json";
const EXIT_WAIT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    pub(crate) gateway_pid: u32,
    pub(crate) gateway_started: u64,
    pub(crate) pid: u32,
    pub(crate) started: u64,
    pub(crate) program: PathBuf,
}

impl Entry {
    pub(crate) fn of(child: &Child, program: &Path) -> Self {
        let (gateway_pid, gateway_started) = own_process_identity();
        Self {
            gateway_pid,
            gateway_started,
            pid: child.id(),
            started: child_started_secs(child),
            program: program.to_owned(),
        }
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    #[serde(default)]
    model_servers: Vec<Entry>,
}

/// Shared registry of running `llama-server` processes backed by
/// `<run_dir>/gateway.children.json`. All fields are private.
#[derive(Debug, Clone, Default)]
pub struct Record(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    path: Option<PathBuf>,
    /// Serializes updates and caches the last known entry list so a momentary
    /// read contention does not drop active entries.
    lock: Mutex<Option<Vec<Entry>>>,
}

impl Record {
    /// Creates a process registry backed by `<run_dir>/gateway.children.json`.
    #[must_use]
    pub fn in_folder(run_dir: &Path) -> Self {
        Self(Arc::new(Inner {
            path: Some(run_dir.join(RECORD_FILE)),
            lock: Mutex::new(None),
        }))
    }

    pub(crate) fn add(&self, entry: &Entry) {
        self.change(|entries| entries.push(entry.clone()));
    }

    pub(crate) fn remove(&self, entry: &Entry) {
        self.change(|entries| entries.retain(|kept| kept != entry));
    }

    #[cfg(test)]
    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.0
            .path
            .as_deref()
            .and_then(|path| read(path).ok())
            .unwrap_or_default()
    }

    fn change(&self, change: impl FnOnce(&mut Vec<Entry>)) {
        let Some(path) = self.0.path.as_deref() else {
            return;
        };
        let mut known = self.0.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(mut entries) = read(path).ok().or_else(|| known.clone()) else {
            return;
        };
        change(&mut entries);
        write(path, &entries);
        *known = Some(entries);
    }

    /// Stops any `llama-server` processes recorded by an earlier Gateway
    /// instance that is no longer running (matching PID, start timestamp, and
    /// executable path through a single open OS handle so PID reuse cannot hit
    /// an unrelated process). Returns the number of processes stopped.
    pub fn stop_leftovers(&self) -> usize {
        let own = own_process_identity();
        let mut ended: Vec<RunningProcess> = Vec::new();
        self.change(|entries| {
            entries.retain(|entry| {
                let keep = (entry.gateway_pid, entry.gateway_started) != own && gateway_runs(entry);
                if !keep && let Some(process) = provably(entry) {
                    process.end();
                    ended.push(process);
                }
                keep
            });
        });
        if ended.is_empty() {
            return 0;
        }
        tracing::warn!(
            "stopped {} model server(s) left running by an earlier Gateway",
            ended.len()
        );
        let deadline = Instant::now() + EXIT_WAIT;
        let stuck = ended
            .iter()
            .filter(|process| !process.wait_until(deadline))
            .count();
        if stuck > 0 {
            tracing::warn!(
                "{stuck} model server(s) left by an earlier Gateway did not exit within {} seconds",
                EXIT_WAIT.as_secs()
            );
        }
        ended.len()
    }
}

fn gateway_runs(entry: &Entry) -> bool {
    RunningProcess::open(entry.gateway_pid, false)
        .is_some_and(|process| process.started() == entry.gateway_started)
}

fn provably(entry: &Entry) -> Option<RunningProcess> {
    if entry.started == 0 {
        return None;
    }
    let process = RunningProcess::open(entry.pid, true)?;
    let same = process.started() == entry.started
        && process
            .program()
            .is_some_and(|program| same_program(&program, &entry.program));
    same.then_some(process)
}

pub(crate) fn same_program(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

fn read(path: &Path) -> Result<Vec<Entry>, ()> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice::<Saved>(&bytes)
            .map_or_else(|_| Vec::new(), |saved| saved.model_servers)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(()),
    }
}

fn write(path: &Path, entries: &[Entry]) {
    let saved = Saved {
        model_servers: entries.to_vec(),
    };
    let Ok(mut bytes) = serde_json::to_vec_pretty(&saved) else {
        return;
    };
    bytes.push(b'\n');
    if let Some(folder) = path.parent() {
        let _ = fs::create_dir_all(folder);
    }
    let _ = atomic_save(path, &bytes);
}

#[cfg(test)]
#[path = "children-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "children-identity-tests.rs"]
mod identity_tests;
