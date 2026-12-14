//! The record of running model servers, `<home>/.runvil/run/
//! gateway.children.json` (S-1.14), and stopping the model servers an
//! earlier Gateway left behind (S-1.15).
//!
//! The file is a JSON object whose `model_servers` list holds one entry per
//! model server started and not yet stopped: the Gateway's process id and
//! start time, the model server's process id and start time (seconds since
//! the Unix epoch, 0 when unknown) and the program's path
//! (OVERNIGHT-DECISIONS.md 149). Every write goes to a sibling temporary
//! file renamed over the record (S-2.33); a missing or unreadable record
//! counts as empty, and failures to read or write it are ignored.
//!
//! A leftover is ended only when it is provably the process recorded: one
//! with that id is running, the recorded start time is not 0 and equals
//! its start time, and its program is the recorded one. It is checked and
//! ended through one handle ([`identity::Running`]), so its id cannot be
//! given to another process in between.

use self as identity;
use serde::Deserialize;
use serde::Serialize;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
/// The record's file name, in the run folder (C-1.1).
pub(crate) const RECORD_FILE: &str = "gateway.children.json";

/// How long leftovers that were ended get to exit (S-1.15).
const EXIT_WAIT: Duration = Duration::from_secs(5);

/// One model server in the record (S-1.14).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The process id of the Gateway that started it.
    pub(crate) gateway_pid: u32,
    /// That Gateway's start time.
    pub(crate) gateway_started: u64,
    /// The model server's process id.
    pub(crate) pid: u32,
    /// Its start time.
    pub(crate) started: u64,
    /// The program it runs.
    pub(crate) program: PathBuf,
}

impl Entry {
    /// The entry of `child`, running `program`, started by this Gateway.
    pub(crate) fn of(child: &Child, program: &Path) -> Self {
        let (gateway_pid, gateway_started) = identity::own();
        Self {
            gateway_pid,
            gateway_started,
            pid: child.id(),
            started: identity::started(child),
            program: program.to_owned(),
        }
    }
}

/// The file's shape.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Saved {
    /// The entries.
    #[serde(default)]
    model_servers: Vec<Entry>,
}

/// The record; clones share it. One without a place keeps nothing.
#[derive(Debug, Clone, Default)]
pub(crate) struct Record(Arc<Inner>);

#[derive(Debug, Default)]
struct Inner {
    /// The file, if any.
    path: Option<PathBuf>,
    /// One change of the file at a time, holding the entries last read or
    /// written (none yet: `None`): the base of a change when the file
    /// cannot be read for a moment (OVERNIGHT-DECISIONS.md 159).
    lock: Mutex<Option<Vec<Entry>>>,
}

impl Record {
    /// The record in the run folder `run_dir`.
    pub(crate) fn in_folder(run_dir: &Path) -> Self {
        Self(Arc::new(Inner {
            path: Some(run_dir.join(RECORD_FILE)),
            lock: Mutex::new(None),
        }))
    }

    /// Adds `entry` (S-1.14).
    pub(crate) fn add(&self, entry: &Entry) {
        self.change(|entries| entries.push(entry.clone()));
    }

    /// Removes `entry`; nothing when it is not there.
    pub(crate) fn remove(&self, entry: &Entry) {
        self.change(|entries| entries.retain(|kept| kept != entry));
    }

    /// The entries now.
    #[cfg(test)]
    pub(crate) fn entries(&self) -> Vec<Entry> {
        self.0
            .path
            .as_deref()
            .and_then(|path| read(path).ok())
            .unwrap_or_default()
    }

    /// Reads the record, lets `change` change its entries and writes it.
    fn change(&self, change: impl FnOnce(&mut Vec<Entry>)) {
        let Some(path) = self.0.path.as_deref() else {
            return;
        };
        let mut known = self.0.lock.lock().unwrap_or_else(PoisonError::into_inner);
        // With nothing read or written yet, a change waits for the next one
        // rather than drop entries it cannot see.
        let Some(mut entries) = read(path).ok().or_else(|| known.clone()) else {
            return;
        };
        change(&mut entries);
        write(path, &entries);
        *known = Some(entries);
    }

    /// Start-up's stop of the model servers earlier Gateways left (S-1.15):
    /// an entry whose Gateway still runs and is not this one is kept; for
    /// every other entry the model server is ended if it is provably the
    /// one recorded, and the entry is dropped. A warning says how many were
    /// ended, and they get up to 5 seconds to exit. How many were ended.
    pub(crate) fn stop_leftovers(&self) -> usize {
        let own = identity::own();
        let mut ended: Vec<Running> = Vec::new();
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

/// Whether the Gateway of `entry` is running: a process with its id and
/// the same start time exists.
fn gateway_runs(entry: &Entry) -> bool {
    Running::open(entry.gateway_pid, false)
        .is_some_and(|process| process.started() == entry.gateway_started)
}

/// The model server of `entry`, open to be ended, only when it is provably
/// the process recorded (S-1.15).
fn provably(entry: &Entry) -> Option<Running> {
    if entry.started == 0 {
        return None;
    }
    let process = Running::open(entry.pid, true)?;
    let same = process.started() == entry.started
        && process
            .program()
            .is_some_and(|program| same_program(&program, &entry.program));
    same.then_some(process)
}

/// Whether `a` and `b` are the same program: compared after resolving
/// both, or as written when either cannot be resolved (S-1.15).
pub(crate) fn same_program(a: &Path, b: &Path) -> bool {
    match (fs::canonicalize(a), fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// The entries of the record at `path`; none when it is missing or its
/// content cannot be read as a record. `Err` when the file is there but
/// cannot be opened or read just now (held by another program).
fn read(path: &Path) -> Result<Vec<Entry>, ()> {
    match fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice::<Saved>(&bytes)
            .map_or_else(|_| Vec::new(), |saved| saved.model_servers)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(_) => Err(()),
    }
}

/// Writes `entries` to the record at `path` through a sibling temporary
/// file renamed over it ([`gateway_platform::atomic_save`]); a failure leaves the
/// record as it was.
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
    // The shared safe write (WHAT-TO-STEAL-CHECK.md item 2); a failure is
    // ignored (S-1.14).
    let _ = gateway_platform::atomic_save(path, &bytes);
}

/// Seconds between 1601-01-01 (Windows file times) and 1970-01-01.
#[cfg(windows)]
const EPOCH_GAP: u64 = 11_644_473_600;

/// The Gateway's own process id and start time (0 when unknown).
pub(crate) fn own() -> (u32, u64) {
    (std::process::id(), own_started())
}

/// When the Gateway's own process started.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "reading the process's start time is a Windows call"
)]
fn own_started() -> u64 {
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: the pseudo handle of the current process needs no closing.
    start_of(unsafe { GetCurrentProcess() })
}

/// When the Gateway's own process started: unknown here.
#[cfg(not(windows))]
fn own_started() -> u64 {
    0
}

/// When `child` started, 0 when unknown.
#[cfg(windows)]
pub(crate) fn started(child: &Child) -> u64 {
    use std::os::windows::io::AsRawHandle as _;
    start_of(child.as_raw_handle())
}

/// When `child` started: unknown here.
#[cfg(not(windows))]
pub(crate) fn started(_child: &Child) -> u64 {
    0
}

/// The start time of the process behind `handle`, 0 when unknown.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "reading a process's start time is a Windows call"
)]
fn start_of(handle: windows_sys::Win32::Foundation::HANDLE) -> u64 {
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Threading::GetProcessTimes;
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: `handle` is open for the call; the four times are ours.
    let read = unsafe {
        GetProcessTimes(
            handle,
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if read == 0 {
        return 0;
    }
    let ticks = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
    (ticks / 10_000_000).saturating_sub(EPOCH_GAP)
}

/// Whether a process with id `pid` is running (S-1.16): one that cannot be
/// opened for lack of rights still runs.
#[cfg(windows)]
#[expect(unsafe_code, reason = "opening a process is a Windows call")]
pub(crate) fn is_running(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GetLastError};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
    };
    let rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
    // SAFETY: a plain call; a null handle means it failed.
    let handle = unsafe { OpenProcess(rights, 0, pid) };
    if handle.is_null() {
        // SAFETY: a plain call, right after the failed open.
        return unsafe { GetLastError() } == ERROR_ACCESS_DENIED;
    }
    !Running { handle }.has_exited()
}

/// Whether a process with id `pid` is running: nothing can be read here,
/// so every process counts as running and nothing is removed.
#[cfg(not(windows))]
pub(crate) fn is_running(_pid: u32) -> bool {
    true
}

/// A running process, held open by its handle (closed when dropped).
#[derive(Debug)]
pub(crate) struct Running {
    #[cfg(windows)]
    handle: windows_sys::Win32::Foundation::HANDLE,
}

impl Running {
    /// The process `pid`, if one with that id is running and can be opened
    /// to read and, when `to_end`, to end it.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "opening a process is a Windows call")]
    pub(crate) fn open(pid: u32, to_end: bool) -> Option<Self> {
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        };
        let mut rights = PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE;
        if to_end {
            rights |= PROCESS_TERMINATE;
        }
        // SAFETY: a plain call; a null handle means it failed.
        let handle = unsafe { OpenProcess(rights, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let process = Self { handle };
        (!process.has_exited()).then_some(process)
    }

    /// No process can be opened here.
    #[cfg(not(windows))]
    pub(crate) fn open(_pid: u32, _to_end: bool) -> Option<Self> {
        None
    }

    /// When it started, 0 when unknown.
    #[cfg(windows)]
    pub(crate) fn started(&self) -> u64 {
        start_of(self.handle)
    }

    /// When it started: unknown here.
    #[cfg(not(windows))]
    #[expect(clippy::unused_self, reason = "matches the Windows handle method")]
    pub(crate) fn started(&self) -> u64 {
        0
    }

    /// The full path of the program it runs, when it can be read.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "reading a process's program is a Windows call")]
    pub(crate) fn program(&self) -> Option<PathBuf> {
        use std::os::windows::ffi::OsStringExt as _;
        use windows_sys::Win32::System::Threading::{
            PROCESS_NAME_WIN32, QueryFullProcessImageNameW,
        };
        let mut buffer = vec![0u16; 32_768];
        let mut size = u32::try_from(buffer.len()).ok()?;
        // SAFETY: the handle is open; `buffer` holds `size` characters.
        let read = unsafe {
            QueryFullProcessImageNameW(
                self.handle,
                PROCESS_NAME_WIN32,
                buffer.as_mut_ptr(),
                &raw mut size,
            )
        };
        if read == 0 {
            return None;
        }
        buffer.truncate(usize::try_from(size).ok()?);
        Some(PathBuf::from(std::ffi::OsString::from_wide(&buffer)))
    }

    /// Its program: unknown here.
    #[cfg(not(windows))]
    #[expect(clippy::unused_self, reason = "matches the Windows handle method")]
    pub(crate) fn program(&self) -> Option<PathBuf> {
        None
    }

    /// Whether it has exited.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "waiting on a process is a Windows call")]
    pub(crate) fn has_exited(&self) -> bool {
        use windows_sys::Win32::Foundation::WAIT_TIMEOUT;
        use windows_sys::Win32::System::Threading::WaitForSingleObject;
        // SAFETY: the handle is open; a zero wait only looks.
        unsafe { WaitForSingleObject(self.handle, 0) != WAIT_TIMEOUT }
    }

    /// Whether it has exited: always, here.
    #[cfg(not(windows))]
    #[expect(clippy::unused_self, reason = "matches the Windows handle method")]
    pub(crate) fn has_exited(&self) -> bool {
        true
    }

    /// Ends it at once, through this handle.
    #[cfg(windows)]
    #[expect(unsafe_code, reason = "ending a process is a Windows call")]
    pub(crate) fn end(&self) {
        use windows_sys::Win32::System::Threading::TerminateProcess;
        // SAFETY: the handle is open with the right to end the process.
        unsafe { TerminateProcess(self.handle, 1) };
    }

    /// Ends nothing here.
    #[cfg(not(windows))]
    #[expect(clippy::unused_self, reason = "matches the Windows handle method")]
    pub(crate) fn end(&self) {}

    /// Waits until it has exited or `deadline` passes; whether it exited.
    pub(crate) fn wait_until(&self, deadline: Instant) -> bool {
        loop {
            if self.has_exited() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

#[cfg(windows)]
impl Drop for Running {
    #[expect(unsafe_code, reason = "closing a handle is a Windows call")]
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::CloseHandle;
        // SAFETY: the handle is this value's own and closed once.
        unsafe { CloseHandle(self.handle) };
    }
}

/// The resident memory of `child` in bytes, when it can be read.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "reading a process's memory counters is a Windows call"
)]
pub(crate) fn resident(child: &Child) -> Option<u64> {
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
    let mut counters = PROCESS_MEMORY_COUNTERS {
        cb: size,
        ..PROCESS_MEMORY_COUNTERS::default()
    };
    // SAFETY: the handle is the child's own and stays open while `child`
    // lives; `counters` is ours and `size` bytes long.
    let read = unsafe { K32GetProcessMemoryInfo(child.as_raw_handle(), &raw mut counters, size) };
    (read != 0).then(|| u64::try_from(counters.WorkingSetSize).unwrap_or(u64::MAX))
}

/// The resident memory of `child`: not read on this system yet.
#[cfg(not(windows))]
pub(crate) fn resident(_child: &Child) -> Option<u64> {
    None
}

#[cfg(test)]
#[path = "children-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "children-identity-tests.rs"]
mod identity_tests;
