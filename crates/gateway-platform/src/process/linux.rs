//! Unix process internals: graceful `SIGTERM`/`SIGKILL` stopping, Linux
//! parent-death-bound spawns through an immortal spawner thread, process
//! groups, and `/proc`-based process identity.

#![expect(
    unsafe_code,
    reason = "POSIX signals, process groups, the parent-death signal, parent id, clock ticks and pidfds are reached only through libc"
)]

use super::wait_within;
use std::io;
use std::process::{Child, Command};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

#[cfg(target_os = "linux")]
use super::procfs;
#[cfg(target_os = "linux")]
use std::fs;
#[cfg(target_os = "linux")]
use std::path::{Path, PathBuf};
#[cfg(target_os = "linux")]
use std::sync::OnceLock;

/// Sends `signal` to the single process `pid`, ignoring failures.
pub(super) fn signal(pid: u32, signal: i32) {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return;
    };
    if pid <= 0 {
        return;
    }
    // SAFETY: kill(2) with a positive process id signals only that process
    // and reads no memory.
    let _ = unsafe { libc::kill(pid, signal) };
}

/// The process group id of `pid`, when readable.
#[cfg(test)]
pub(super) fn process_group(pid: u32) -> Option<u32> {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return None;
    };
    // SAFETY: getpgid(2) reads only kernel process-table state and writes
    // nothing into memory.
    let group = unsafe { libc::getpgid(pid) };
    if group < 0 {
        None
    } else {
        u32::try_from(group).ok()
    }
}

/// Sends `SIGTERM`, waits up to `grace`, then sends `SIGKILL` and waits up
/// to `grace` more; true when the child exited.
pub(super) fn stop_child(child: &mut Child, grace: Duration) -> bool {
    signal(child.id(), libc::SIGTERM);
    if wait_within(child, grace).is_some() {
        return true;
    }
    signal(child.id(), libc::SIGKILL);
    wait_within(child, grace).is_some()
}

/// Whether `kill(pid, 0)` says `pid` exists and may be signalled.
fn alive_by_kill(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 0 {
        return false;
    }
    // SAFETY: signal 0 only checks that the process exists; no data is read
    // or written.
    if unsafe { libc::kill(pid, 0) } == 0 {
        return true;
    }
    io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// Whether `/proc` is mounted, checked at `root/self/stat`.
#[cfg(target_os = "linux")]
fn proc_mounted_in(root: &Path) -> bool {
    root.join("self").join("stat").is_file()
}

/// Whether `/proc` is mounted (so a missing `/proc/<pid>/stat` means the
/// process is gone rather than procfs being unavailable).
#[cfg(target_os = "linux")]
fn proc_mounted() -> bool {
    proc_mounted_in(Path::new("/proc"))
}

/// Whether `pid` names a running (non-zombie) process.
#[must_use]
pub(super) fn is_pid_running(pid: u32) -> bool {
    #[cfg(target_os = "linux")]
    {
        if pid == 0 {
            return false;
        }
        match read_stat(pid) {
            Ok(stat) => !stat.exited(),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                // `NotFound` means the process is gone only when `/proc` is
                // mounted; with `/proc` absent, ask `kill(pid, 0)` instead.
                if proc_mounted() {
                    false
                } else {
                    alive_by_kill(pid)
                }
            }
            Err(_) => alive_by_kill(pid),
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        alive_by_kill(pid)
    }
}

/// State of `pid` observed via `waitid(WNOWAIT | WNOHANG)` without reaping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnreapedState {
    /// Still running as an unreaped child of this process (`si_pid == 0`).
    Running,
    /// Exited (zombie) and not yet reaped (`si_pid == pid`), still pinning its
    /// numeric PID and PGID in the kernel process table.
    Exited,
    /// Already reaped or not a child of this process (`ECHILD` / invalid id).
    ReapedOrUnknown,
}

/// Queries whether `pid` is a running or zombie unreaped child of this process
/// without reaping it.
pub(super) fn unreaped_state(pid: u32) -> UnreapedState {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return UnreapedState::ReapedOrUnknown;
    };
    if pid <= 0 {
        return UnreapedState::ReapedOrUnknown;
    }
    let Ok(id) = libc::id_t::try_from(pid) else {
        return UnreapedState::ReapedOrUnknown;
    };
    // SAFETY: `siginfo_t` is plain C data struct whose all-zero value is valid;
    // `waitid` below fills it before it is read.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    let checked = loop {
        // SAFETY: waitid(2) with P_PID observes only the child `pid`; WEXITED
        // with WNOWAIT | WNOHANG does not block and reaps nothing, writing
        // only `info`.
        let rc = unsafe {
            libc::waitid(
                libc::P_PID,
                id,
                &raw mut info,
                libc::WEXITED | libc::WNOWAIT | libc::WNOHANG,
            )
        };
        if rc == 0 || io::Error::last_os_error().raw_os_error() != Some(libc::EINTR) {
            break rc;
        }
    };
    if checked != 0 {
        return UnreapedState::ReapedOrUnknown;
    }
    // SAFETY: `waitid` succeeded, so `info` holds the siginfo it wrote.
    if unsafe { info.si_pid() == pid } {
        UnreapedState::Exited
    } else {
        UnreapedState::Running
    }
}

/// Configures `command` so its child gets `SIGKILL` when the Gateway dies.
///
/// On Linux this runs in the child before `exec` and fails the spawn when
/// `prctl` cannot be set or the parent already died. The parent-death
/// signal is tied to the OS thread that calls `spawn`, so callers must
/// spawn through [`spawn_via_immortal`]. Other Unix systems have no such
/// setting.
pub(super) fn prepare_tied(command: &mut Command) {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::process::CommandExt as _;
        let gateway_pid = std::process::id();
        // SAFETY: the closure runs in the child between fork and exec and
        // calls only async-signal-safe libc functions: `prctl` sets only
        // this child's parent-death signal, and `getppid` reads no memory.
        unsafe {
            command.pre_exec(move || {
                if libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL) < 0 {
                    return Err(io::Error::last_os_error());
                }
                let parent = libc::getppid();
                if u32::try_from(parent).ok() != Some(gateway_pid) {
                    return Err(io::Error::from_raw_os_error(libc::ESRCH));
                }
                Ok(())
            });
        }
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = command;
    }
}

/// The Linux-only spawner: one OS thread lives for the whole Gateway
/// lifetime, so `PR_SET_PDEATHSIG` is tied to a thread that never exits
/// while the process lives. A panicking worker is caught so it keeps
/// serving, and a worker that wedges in `spawn` is replaced after a bounded
/// wait so one hung spawn cannot block all later ones.
#[cfg(target_os = "linux")]
mod spawner {
    use std::io;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::process::{Child, Command};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::mpsc::{self, Sender};
    use std::sync::{Arc, Condvar, Mutex, PoisonError};
    use std::time::{Duration, Instant};

    /// How long a caller waits for the spawner thread to answer before
    /// treating it as wedged and replacing it.
    const ANSWER_WAIT: Duration = Duration::from_secs(30);

    enum Slot {
        Pending,
        Abandoned,
        Ready(Box<(io::Result<Child>, Command)>),
    }

    /// Single-mutex handoff between the caller and the spawner worker so
    /// timeout abandonment and `Child` delivery are mutually exclusive with
    /// zero TOCTOU window.
    pub(super) struct Handoff {
        slot: Mutex<Slot>,
        done: Condvar,
    }

    impl Handoff {
        pub(super) fn new() -> Arc<Self> {
            Arc::new(Self {
                slot: Mutex::new(Slot::Pending),
                done: Condvar::new(),
            })
        }

        /// Publishes `(result, command)` to the waiting caller, or stops and
        /// reaps the child immediately if the caller already timed out and
        /// marked the slot [`Slot::Abandoned`].
        pub(super) fn finish(&self, result: io::Result<Child>, command: Command, kill_group: bool) {
            let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            if matches!(*slot, Slot::Abandoned) {
                drop(slot);
                if let Ok(mut late_child) = result {
                    stop_late_child(&mut late_child, kill_group);
                }
                return;
            }
            *slot = Slot::Ready(Box::new((result, command)));
            self.done.notify_one();
        }

        /// Waits up to `timeout` for the worker to publish `(result, command)`;
        /// on timeout, marks the slot [`Slot::Abandoned`] under the same mutex
        /// so a late completion is guaranteed to clean up the child itself.
        pub(super) fn wait(
            &self,
            timeout: Duration,
        ) -> Result<(io::Result<Child>, Command), io::Error> {
            let deadline = Instant::now() + timeout;
            let mut slot = self.slot.lock().unwrap_or_else(PoisonError::into_inner);
            loop {
                match std::mem::replace(&mut *slot, Slot::Pending) {
                    Slot::Ready(ready) => {
                        *slot = Slot::Abandoned;
                        return Ok(*ready);
                    }
                    other => *slot = other,
                }
                let remaining = deadline.saturating_duration_since(Instant::now());
                if remaining.is_zero() {
                    *slot = Slot::Abandoned;
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "the process spawner did not answer",
                    ));
                }
                slot = self
                    .done
                    .wait_timeout(slot, remaining)
                    .unwrap_or_else(PoisonError::into_inner)
                    .0;
            }
        }
    }

    struct Job {
        command: Command,
        kill_group: bool,
        handoff: Arc<Handoff>,
    }

    /// Stops a child the caller can no longer receive: the whole process
    /// group when `kill_group`, the leader itself, then reaps the leader
    /// while its unreaped PID still pins the group id.
    fn stop_late_child(late_child: &mut Child, kill_group: bool) {
        if kill_group
            && let Ok(pgid) = libc::pid_t::try_from(late_child.id())
            && pgid > 0
        {
            // SAFETY: `late_child` is an unreaped group leader created with
            // `process_group(0)`, so `pgid` names only that late group.
            let _ = unsafe { libc::killpg(pgid, libc::SIGKILL) };
        }
        let _ = late_child.kill();
        let _ = late_child.wait();
    }

    type Current = (u64, Sender<Job>);

    static SPAWNER: Mutex<Option<Current>> = Mutex::new(None);
    static NEXT_TOKEN: AtomicU64 = AtomicU64::new(1);

    fn clone_command_shell(command: &Command) -> Command {
        let mut copy = Command::new(command.get_program());
        copy.args(command.get_args());
        if let Some(dir) = command.get_current_dir() {
            copy.current_dir(dir);
        }
        for (key, value) in command.get_envs() {
            match value {
                Some(value) => copy.env(key, value),
                None => copy.env_remove(key),
            };
        }
        copy
    }

    fn start_worker() -> io::Result<Current> {
        let (sender, receiver) = mpsc::channel::<Job>();
        let token = NEXT_TOKEN.fetch_add(1, Ordering::Relaxed);
        std::thread::Builder::new()
            .name("gateway-platform-spawner".to_owned())
            .spawn(move || {
                while let Ok(job) = receiver.recv() {
                    let Job {
                        mut command,
                        kill_group,
                        handoff,
                    } = job;
                    let result = catch_unwind(AssertUnwindSafe(|| command.spawn()))
                        .unwrap_or_else(|_| Err(io::Error::other("the process spawner panicked")));
                    handoff.finish(result, command, kill_group);
                }
                // Never exit this OS thread once retired: children it spawned
                // earlier have `PR_SET_PDEATHSIG` bound to this kernel task id.
                loop {
                    std::thread::park();
                }
            })
            .map(|_| (token, sender))
            .map_err(|error| io::Error::other(error.to_string()))
    }

    /// The current spawner's token and sender, starting one if none exists.
    fn sender() -> io::Result<Current> {
        let mut guard = SPAWNER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, current)) = guard.as_ref() {
            return Ok((*token, current.clone()));
        }
        let fresh = start_worker()?;
        *guard = Some((fresh.0, fresh.1.clone()));
        Ok(fresh)
    }

    /// Replaces the spawner `failed` if it is still the current one, giving
    /// a fresh worker for later spawns; a replacement another caller already
    /// made is kept.
    fn replace(failed: u64) -> io::Result<Sender<Job>> {
        let mut guard = SPAWNER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((token, current)) = guard.as_ref()
            && *token != failed
        {
            return Ok(current.clone());
        }
        let fresh = start_worker()?;
        *guard = Some((fresh.0, fresh.1.clone()));
        Ok(fresh.1)
    }

    /// Spawns `command` on the immortal spawner thread.
    pub(super) fn spawn(command: &mut Command, kill_group: bool) -> io::Result<Child> {
        let (token, sender) = sender()?;
        let handoff = Handoff::new();
        let placeholder = clone_command_shell(command);
        let moved = std::mem::replace(command, placeholder);
        let job = Job {
            command: moved,
            kill_group,
            handoff: Arc::clone(&handoff),
        };
        if let Err(error) = sender.send(job) {
            let Job {
                command: original, ..
            } = error.0;
            *command = original;
            let _ = replace(token);
            return Err(io::Error::other("the process spawner has stopped"));
        }
        match handoff.wait(ANSWER_WAIT) {
            Ok((result, original)) => {
                *command = original;
                result
            }
            Err(error) => {
                let _ = replace(token);
                Err(error)
            }
        }
    }
}

/// Spawns `command` from the immortal spawner thread on Linux.
#[cfg(target_os = "linux")]
pub(super) fn spawn_via_immortal(command: &mut Command, kill_group: bool) -> io::Result<Child> {
    spawner::spawn(command, kill_group)
}

/// Reads `/proc/<pid>/stat`.
#[cfg(target_os = "linux")]
fn read_stat(pid: u32) -> io::Result<procfs::Stat> {
    let bytes = fs::read(format!("/proc/{pid}/stat"))?;
    let text = String::from_utf8_lossy(&bytes);
    procfs::parse_stat(&text)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "malformed /proc stat"))
}

/// Clock ticks per second (`_SC_CLK_TCK`); `0` when unavailable.
#[cfg(target_os = "linux")]
fn clock_ticks() -> u64 {
    static TICKS: OnceLock<u64> = OnceLock::new();
    *TICKS.get_or_init(|| {
        // SAFETY: sysconf(_SC_CLK_TCK) reads only a system constant and
        // writes nothing.
        let ticks = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        u64::try_from(ticks).unwrap_or(0)
    })
}

/// Boot time in Unix seconds from `/proc/stat`; `0` when unavailable.
#[cfg(target_os = "linux")]
fn boot_time() -> u64 {
    static BOOT: OnceLock<u64> = OnceLock::new();
    *BOOT.get_or_init(|| {
        fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|text| procfs::parse_btime(&text))
            .unwrap_or(0)
    })
}

#[cfg(target_os = "linux")]
fn started_secs_for_ticks(start_ticks: u64) -> u64 {
    procfs::started_secs(boot_time(), start_ticks, clock_ticks())
}

/// Unix-epoch start time of the current process in seconds (`0` when
/// unknown).
#[must_use]
pub(super) fn own_started() -> u64 {
    #[cfg(target_os = "linux")]
    {
        read_stat(std::process::id()).map_or(0, |stat| started_secs_for_ticks(stat.start_ticks))
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

/// Unix-epoch start time of `child` in seconds (`0` when unknown).
#[must_use]
pub(super) fn child_started(child: &Child) -> u64 {
    #[cfg(target_os = "linux")]
    {
        read_stat(child.id()).map_or(0, |stat| started_secs_for_ticks(stat.start_ticks))
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child;
        0
    }
}

/// Page size in bytes.
#[cfg(target_os = "linux")]
fn page_size() -> Option<u64> {
    static PAGE: OnceLock<u64> = OnceLock::new();
    let size = *PAGE.get_or_init(|| {
        // SAFETY: sysconf(_SC_PAGESIZE) reads only a system constant and
        // writes nothing.
        let size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        u64::try_from(size).unwrap_or(0)
    });
    (size > 0).then_some(size)
}

/// Resident memory of `child` in bytes (`None` when it has exited or is
/// unreadable).
#[must_use]
pub(super) fn child_resident(child: &Child) -> Option<u64> {
    #[cfg(target_os = "linux")]
    {
        let pid = child.id();
        let stat = read_stat(pid).ok()?;
        if stat.exited() {
            return None;
        }
        let status = fs::read(format!("/proc/{pid}/status")).ok()?;
        if let Some(bytes) = procfs::parse_status_rss(&String::from_utf8_lossy(&status)) {
            return Some(bytes);
        }
        let statm = fs::read(format!("/proc/{pid}/statm")).ok()?;
        let pages = procfs::parse_statm_rss(&String::from_utf8_lossy(&statm))?;
        pages.checked_mul(page_size()?)
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = child;
        None
    }
}

/// An open Linux process handle: a pidfd plus the identity read at open.
#[cfg(target_os = "linux")]
#[derive(Debug)]
pub(super) struct RunningHandle {
    pub(super) pid: u32,
    pub(super) pidfd: i32,
    pub(super) start_ticks: u64,
    pub(super) started: u64,
}

/// Opens `pidfd_open(2)` for `pid`; `None` on failure.
#[cfg(target_os = "linux")]
fn open_pidfd(pid: u32) -> Option<i32> {
    let pid = libc::pid_t::try_from(pid).ok()?;
    // SAFETY: pidfd_open(2) takes two integers, creates a new file
    // descriptor, and reads no memory.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, libc::c_long::from(pid), 0_i32) };
    i32::try_from(fd).ok().filter(|fd| *fd >= 0)
}

/// Closes a pidfd; negative values are ignored.
#[cfg(target_os = "linux")]
pub(super) fn close_pidfd(pidfd: i32) {
    if pidfd < 0 {
        return;
    }
    // SAFETY: `pidfd` is an open descriptor owned by the handle closing it,
    // and is closed only once.
    let _ = unsafe { libc::close(pidfd) };
}

/// Opens a running (non-zombie) `pid` with a pidfd, verifying its start
/// time before and after opening so a recycled id cannot be mistaken for it.
#[cfg(target_os = "linux")]
pub(super) fn open_running(pid: u32) -> Option<RunningHandle> {
    if pid == 0 {
        return None;
    }
    let stat = read_stat(pid).ok()?;
    if stat.exited() {
        return None;
    }
    let pidfd = open_pidfd(pid)?;
    let Ok(again) = read_stat(pid) else {
        close_pidfd(pidfd);
        return None;
    };
    if again.start_ticks != stat.start_ticks || again.exited() {
        close_pidfd(pidfd);
        return None;
    }
    Some(RunningHandle {
        pid,
        pidfd,
        start_ticks: again.start_ticks,
        started: started_secs_for_ticks(again.start_ticks),
    })
}

/// Whether `pidfd` already reports the process exited.
#[cfg(target_os = "linux")]
fn pidfd_exited(pidfd: i32) -> bool {
    let mut polled = libc::pollfd {
        fd: pidfd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: `polled` is one valid pollfd entry that poll(2) writes;
    // poll(2) reads no other memory and does not block with timeout 0.
    let ready = unsafe { libc::poll(&raw mut polled, 1, 0) };
    ready > 0 && polled.revents & libc::POLLIN != 0
}

/// Whether the process opened as `pid` with `start_ticks` has exited or
/// been replaced by another process with the same id.
#[cfg(target_os = "linux")]
#[must_use]
pub(super) fn has_exited(pid: u32, start_ticks: u64, pidfd: i32) -> bool {
    match read_stat(pid) {
        Ok(stat) => stat.start_ticks != start_ticks || stat.exited(),
        Err(error) if error.kind() == io::ErrorKind::NotFound => true,
        Err(_) => pidfd_exited(pidfd),
    }
}

/// The executable path of the process opened as `pid` with `start_ticks`.
#[cfg(target_os = "linux")]
pub(super) fn program(pid: u32, start_ticks: u64) -> Option<PathBuf> {
    let stat = read_stat(pid).ok()?;
    if stat.start_ticks != start_ticks {
        return None;
    }
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    Some(procfs::strip_deleted_suffix(&path))
}

/// Sends `SIGKILL` through `pidfd_send_signal(2)`; safe against pid reuse.
#[cfg(target_os = "linux")]
pub(super) fn end_pidfd(pidfd: i32) {
    // SAFETY: pidfd_send_signal(2) takes a pidfd owned by this process, a
    // signal number and a null siginfo pointer (no payload); it reads no
    // other memory.
    let _ = unsafe {
        libc::syscall(
            libc::SYS_pidfd_send_signal,
            libc::c_long::from(pidfd),
            libc::c_long::from(libc::SIGKILL),
            std::ptr::null::<libc::siginfo_t>(),
            0_i32,
        )
    };
}

/// Whether `pid` is currently an unreaped child (running or zombie) of this
/// process, checked non-destructively via `waitid(WNOWAIT | WNOHANG)`.
fn our_unreaped_child(pid: u32) -> bool {
    matches!(
        unreaped_state(pid),
        UnreapedState::Running | UnreapedState::Exited
    )
}

/// Whether the Linux guard's recorded `start_ticks` still identify the
/// leader. When `/proc` was not mounted at adopt time (`None` with
/// `proc_available` false), the unreaped-child check just done is the only
/// guard available; with `/proc` mounted but unreadable, refuse to signal.
#[cfg(target_os = "linux")]
fn leader_verified(pgid: u32, start_ticks: Option<u64>, proc_available: bool) -> bool {
    match start_ticks {
        Some(recorded) => matches!(read_stat(pgid), Ok(current) if current.start_ticks == recorded),
        None => !proc_available,
    }
}

/// The process group of one [`super::Tree`], guarded by its unreaped leader
/// check (`waitid`) and, on Linux, the leader's `/proc/<pid>/stat` `start_ticks`.
#[derive(Debug)]
pub(super) struct TreeGuard {
    pgid: u32,
    /// Set by [`TreeGuard::end`] while holding the lock so the group is
    /// signalled at most once and a concurrent caller waits until `killpg`
    /// has completed before it can reap the leader.
    ended: Mutex<bool>,
    /// The leader's start ticks recorded at spawn; `end` verifies them so a
    /// recycled numeric PGID after reaping is never signalled (a Linux `pidfd`
    /// pins `struct pid` memory, not the numeric ID in the kernel IDR).
    #[cfg(target_os = "linux")]
    start_ticks: Option<u64>,
}

impl TreeGuard {
    /// Guards the process group `pgid` (the leader's process id).
    pub(super) fn adopt(pgid: u32) -> Self {
        #[cfg(target_os = "linux")]
        {
            let start_ticks = read_stat(pgid).ok().map(|stat| stat.start_ticks);
            Self::new(pgid, start_ticks)
        }
        #[cfg(not(target_os = "linux"))]
        {
            Self::new(pgid)
        }
    }

    #[cfg(target_os = "linux")]
    fn new(pgid: u32, start_ticks: Option<u64>) -> Self {
        Self {
            pgid,
            ended: Mutex::new(false),
            start_ticks,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn new(pgid: u32) -> Self {
        Self {
            pgid,
            ended: Mutex::new(false),
        }
    }

    /// A Linux guard with explicit `start_ticks`, for unit tests of leader
    /// verification.
    #[cfg(test)]
    #[cfg(target_os = "linux")]
    pub(super) fn with_ticks_for_test(pgid: u32, start_ticks: Option<u64>) -> Self {
        Self::new(pgid, start_ticks)
    }

    /// Ends every process in the group now, at most once, and only while the
    /// group leader is still an unreaped child of this process with matching
    /// start time.
    pub(super) fn end(&self) {
        let mut ended = self.ended.lock().unwrap_or_else(PoisonError::into_inner);
        if *ended {
            return;
        }
        let Ok(pgid) = libc::pid_t::try_from(self.pgid) else {
            *ended = true;
            return;
        };
        if pgid <= 0 || !our_unreaped_child(self.pgid) {
            *ended = true;
            return;
        }
        #[cfg(target_os = "linux")]
        if !leader_verified(self.pgid, self.start_ticks, proc_mounted()) {
            return;
        }
        *ended = true;
        // SAFETY: `our_unreaped_child` (and `leader_verified` on Linux)
        // verified the group leader is still an unreaped child of this
        // process, which pins `pgid` in the kernel process table against
        // reuse. The lock is held until `killpg` returns so a concurrent
        // `end()` cannot let the leader be reaped first.
        let _ = unsafe { libc::killpg(pgid, libc::SIGKILL) };
    }
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use super::is_pid_running;
    use super::stop_child;
    #[cfg(target_os = "linux")]
    use super::{TreeGuard, read_stat};
    use crate::process::spawn_tree;
    #[cfg(target_os = "linux")]
    use crate::process::{RunningProcess, spawn_tied};
    #[cfg(target_os = "linux")]
    use crate::scratch::Scratch;
    use std::io::Read as _;
    #[cfg(target_os = "linux")]
    use std::io::{BufRead as _, BufReader};
    use std::os::unix::process::ExitStatusExt as _;
    #[cfg(target_os = "linux")]
    use std::process::Child;
    use std::process::{Command, Stdio};
    #[cfg(target_os = "linux")]
    use std::thread;
    use std::time::{Duration, Instant};

    fn sleeper(seconds: u32) -> Command {
        let mut command = Command::new("sleep");
        command
            .arg(seconds.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        command
    }

    /// Kills the helper process and waits for it on drop.
    #[cfg(target_os = "linux")]
    struct KillOnDrop(Child);

    #[cfg(target_os = "linux")]
    impl Drop for KillOnDrop {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    #[test]
    fn s1_21_a_child_stops_on_sigterm_within_the_grace() {
        let mut child = sleeper(60).spawn().unwrap();
        let started = Instant::now();
        assert!(stop_child(&mut child, Duration::from_secs(5)));
        assert!(started.elapsed() < Duration::from_secs(5));
        let status = child.try_wait().unwrap().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGTERM));
    }

    #[test]
    fn s1_21_a_child_that_ignores_sigterm_is_killed_after_the_grace() {
        let mut command = Command::new("sh");
        command
            .args(["-c", "trap '' TERM; echo R; exec sleep 60"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        // Wait for the ignored disposition to be installed: the shell writes
        // a byte only after `trap` has run.
        let mut stdout = child.stdout.take().unwrap();
        let mut ready = [0_u8; 1];
        stdout.read_exact(&mut ready).unwrap();
        assert_eq!(ready[0], b'R');
        let grace = Duration::from_millis(300);
        let started = Instant::now();
        assert!(stop_child(&mut child, grace));
        let elapsed = started.elapsed();
        assert!(elapsed >= Duration::from_millis(250), "{elapsed:?}");
        assert!(elapsed < Duration::from_secs(3), "{elapsed:?}");
        let status = child.try_wait().unwrap().unwrap();
        assert_eq!(status.signal(), Some(libc::SIGKILL));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn proc_mounted_checks_the_proc_self_stat_entry() {
        let scratch = Scratch::new("proc-mounted");
        assert!(!super::proc_mounted_in(scratch.path()));
        let self_dir = scratch.join("self");
        std::fs::create_dir_all(&self_dir).unwrap();
        std::fs::write(self_dir.join("stat"), "1 (init) S\n").unwrap();
        assert!(super::proc_mounted_in(scratch.path()));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn s1_15_a_zombie_is_not_running_and_cannot_be_opened() {
        let mut child = sleeper(60).spawn().unwrap();
        let pid = child.id();
        child.kill().unwrap();
        // The child is not reaped until `wait` below, so it becomes a zombie.
        let deadline = Instant::now() + Duration::from_secs(5);
        while is_pid_running(pid) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        assert!(!is_pid_running(pid));
        assert!(RunningProcess::open(pid, false).is_none());
        child.wait().unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn s1_23_an_abandoned_spawn_kills_and_reaps_its_child_and_group() {
        use std::os::unix::process::CommandExt as _;

        use super::spawner::Handoff;
        use super::{UnreapedState, unreaped_state};

        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 60 & echo $!; wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command.process_group(0);
        let mut child = command.spawn().unwrap();
        let leader = child.id();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().unwrap();
        let grandchild =
            RunningProcess::open(pid, true).expect("the group's child should be running");
        let handoff = Handoff::new();
        assert_eq!(
            handoff.wait(Duration::ZERO).unwrap_err().kind(),
            std::io::ErrorKind::TimedOut
        );
        handoff.finish(Ok(child), Command::new("true"), true);
        assert_eq!(
            unreaped_state(leader),
            UnreapedState::ReapedOrUnknown,
            "the late child should have been reaped"
        );
        let exited = grandchild.wait_until(Instant::now() + Duration::from_secs(5));
        if !exited {
            grandchild.end();
            let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        }
        assert!(
            exited,
            "the late child's process group should have been killed"
        );

        // Conversely, if `finish` wins the mutex just before `wait` checks the
        // zero timeout, the caller receives the live child without abandonment.
        let delivered = Handoff::new();
        let spawned = sleeper(60).spawn().unwrap();
        let spawned_pid = spawned.id();
        delivered.finish(Ok(spawned), Command::new("true"), false);
        let (received, _) = delivered.wait(Duration::ZERO).unwrap();
        let mut received = received.unwrap();
        assert_eq!(received.id(), spawned_pid);
        assert!(received.try_wait().unwrap().is_none());
        let _ = received.kill();
        let _ = received.wait();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn no_proc_guard_allows_an_unreaped_child_but_not_an_unknown_leader() {
        let mut child = sleeper(60).spawn().unwrap();
        let ticks = read_stat(child.id()).unwrap().start_ticks;
        assert!(super::leader_verified(child.id(), Some(ticks), true));
        assert!(!super::leader_verified(child.id(), Some(ticks + 1), true));
        assert!(!super::leader_verified(child.id(), None, true));
        assert!(super::leader_verified(child.id(), None, false));
        child.kill().unwrap();
        child.wait().unwrap();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn s1_23_a_tree_ends_its_whole_process_group() {
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 60 & echo $!; wait"])
            .stdout(Stdio::piped());
        let (mut child, tree) = spawn_tree(&mut command).unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().unwrap();
        let grandchild =
            RunningProcess::open(pid, true).expect("the group's child should be running");
        assert!(!grandchild.has_exited());
        tree.end();
        let exited = grandchild.wait_until(Instant::now() + Duration::from_secs(5));
        if !exited {
            grandchild.end();
            let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        }
        assert!(
            exited,
            "the process group's child (process {pid}) outlived its tree"
        );
        assert_eq!(
            child.wait().unwrap().signal(),
            Some(libc::SIGKILL),
            "the group leader should have been killed with its group"
        );
    }

    #[test]
    fn spawn_tree_spawns_commands_that_exit_at_once() {
        for _ in 0..20 {
            let mut command = Command::new("sh");
            command.args(["-c", "exit 0"]);
            let (mut child, tree) = spawn_tree(&mut command).unwrap();
            assert!(child.wait().unwrap().success());
            tree.end();
        }
    }

    #[test]
    fn tree_try_wait_returns_cached_status_on_repeated_polls() {
        let mut command = Command::new("sh");
        command.args(["-c", "exit 7"]);
        let (mut child, tree) = spawn_tree(&mut command).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let first = loop {
            if let Some(status) = tree.try_wait(&mut child).unwrap() {
                break status;
            }
            assert!(Instant::now() < deadline, "child did not exit in time");
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(first.code(), Some(7));
        assert!(
            tree.reaped.load(std::sync::atomic::Ordering::Acquire),
            "reaping the leader must be remembered so later polls skip its pid"
        );
        // A second poll after reaping must still return the cached ExitStatus
        // rather than `Ok(None)`.
        let second = tree.try_wait(&mut child).unwrap();
        assert_eq!(second.and_then(|s| s.code()), Some(7));
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn open_without_end_permission_does_not_terminate_on_end() {
        let mut child = sleeper(60).spawn().unwrap();
        let inspect_only = RunningProcess::open(child.id(), false).unwrap();
        inspect_only.end();
        thread::sleep(Duration::from_millis(50));
        assert!(
            child.try_wait().unwrap().is_none(),
            "RunningProcess::open(..., false) must not terminate on end()"
        );
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_zombie_leader_still_pins_its_group_for_end() {
        let (mut child, _, pid) = group_with_child();
        let grandchild = RunningProcess::open(pid, true).expect("child should be running");
        let tree = TreeGuard::adopt(child.id());
        // Kill the leader without reaping it so it becomes a zombie.
        child.kill().unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while is_pid_running(child.id()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        tree.end();
        let exited = grandchild.wait_until(Instant::now() + Duration::from_secs(5));
        if !exited {
            grandchild.end();
            let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        }
        child.wait().unwrap();
        assert!(
            exited,
            "an unreaped zombie leader still pins its group id for killpg"
        );
    }

    /// Starts `sh` as a process-group leader with a `sleep` child; gives
    /// the leader, plus its start ticks and the child's process id.
    #[cfg(target_os = "linux")]
    fn group_with_child() -> (Child, u64, u32) {
        use std::os::unix::process::CommandExt as _;
        let mut command = Command::new("sh");
        command
            .args(["-c", "sleep 60 & echo $!; wait"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        command.process_group(0);
        let mut child = command.spawn().unwrap();
        let ticks = read_stat(child.id()).unwrap().start_ticks;
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let mut line = String::new();
        stdout.read_line(&mut line).unwrap();
        let pid: u32 = line.trim().parse().unwrap();
        (child, ticks, pid)
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_guard_signals_the_group_while_the_leader_is_pinned() {
        let (mut child, ticks, pid) = group_with_child();
        let grandchild = RunningProcess::open(pid, true).expect("child should be running");
        let tree = TreeGuard::with_ticks_for_test(child.id(), Some(ticks));
        tree.end();
        let exited = grandchild.wait_until(Instant::now() + Duration::from_secs(5));
        if !exited {
            grandchild.end();
            let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        }
        let _ = child.kill();
        let _ = child.wait();
        assert!(exited, "a pinned guard should kill the group");
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn a_guard_never_signals_a_reaped_leader_or_a_reused_id() {
        let (mut child, ticks, pid) = group_with_child();
        let leader = child.id();
        let grandchild = RunningProcess::open(pid, true).expect("child should be running");
        // Reap the leader: its id (the group id) is no longer pinned.
        let _ = child.kill();
        let _ = child.wait();
        TreeGuard::with_ticks_for_test(leader, Some(ticks)).end();
        let alive = !grandchild.has_exited();
        grandchild.end();
        let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        assert!(alive, "a reaped leader's group id must not be signalled");
        // A live process whose id matches but whose start time differs is
        // not the guarded leader either.
        let mut live = sleeper(60).spawn().unwrap();
        let live_ticks = read_stat(live.id()).unwrap().start_ticks;
        TreeGuard::with_ticks_for_test(live.id(), Some(live_ticks + 1)).end();
        let still = live.try_wait().unwrap().is_none();
        let _ = live.kill();
        let _ = live.wait();
        assert!(
            still,
            "a guard whose leader start time differs must not signal"
        );
    }

    /// Names the file where [`tied_spawn_helper`] writes its tied child's
    /// process id; set only on the helper process started below.
    #[cfg(target_os = "linux")]
    const TIED_HELPER_FILE: &str = "RUNVIL_GATEWAY_TIED_TEST_PID_FILE";

    /// Not a test on its own (it does nothing unless [`TIED_HELPER_FILE`] is
    /// set): the "Gateway" of the test below. It starts a tied child from a
    /// short-lived thread that then exits, writes the child's process id,
    /// and waits to be killed outright.
    #[test]
    #[cfg(target_os = "linux")]
    fn tied_spawn_helper() {
        let Some(pid_file) = std::env::var_os(TIED_HELPER_FILE) else {
            return;
        };
        let mut command = sleeper(60);
        let child = thread::spawn(move || spawn_tied(&mut command))
            .join()
            .unwrap()
            .unwrap();
        let path = std::path::PathBuf::from(pid_file);
        let partial = path.with_extension("partial");
        std::fs::write(&partial, child.id().to_string()).unwrap();
        std::fs::rename(&partial, &path).unwrap();
        // Keep the handle open and the helper process alive until killed.
        let _child = child;
        loop {
            thread::sleep(Duration::from_secs(1));
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn s1_23_a_tied_child_from_a_temporary_thread_dies_with_the_gateway() {
        let scratch = Scratch::new("tied-spawn-thread");
        let pid_file = scratch.join("child.pid");
        let mut helper = KillOnDrop(
            Command::new(std::env::current_exe().unwrap())
                .args([
                    "process::linux::tests::tied_spawn_helper",
                    "--exact",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env(TIED_HELPER_FILE, &pid_file)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .unwrap(),
        );
        let started = Instant::now();
        let pid = loop {
            if let Some(pid) = std::fs::read_to_string(&pid_file)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok())
            {
                break pid;
            }
            assert!(
                started.elapsed() < Duration::from_secs(60),
                "the helper never started its tied child"
            );
            thread::sleep(Duration::from_millis(20));
        };
        let grandchild = RunningProcess::open(pid, true).expect("the tied child should be running");
        // The short-lived caller thread has already exited; the child must
        // still be alive because its parent-death signal is tied to the
        // immortal spawner thread.
        thread::sleep(Duration::from_millis(400));
        assert!(
            !grandchild.has_exited(),
            "the tied child died when its short-lived caller thread exited"
        );
        // A hard kill of the Gateway: SIGKILL, so no clean stop runs.
        helper.0.kill().unwrap();
        helper.0.wait().unwrap();
        let exited = grandchild.wait_until(Instant::now() + Duration::from_secs(5));
        if !exited {
            grandchild.end();
            let _ = grandchild.wait_until(Instant::now() + Duration::from_secs(2));
        }
        assert!(
            exited,
            "the tied child (process {pid}) outlived its killed Gateway"
        );
    }
}
