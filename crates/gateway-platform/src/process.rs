//! Model servers end with the Gateway and start with no console
//! window; bounded subprocess execution (`run_with_limit`,
//! `run_stdout_with_limit`) and detached process/browser launching
//! (`start_detached`, `open_url_detached`).
//!
//! On Windows every model server is placed in one job object per Gateway
//! process, set to end all its processes when it closes. The job's handle is
//! never closed, so Windows closes it when the Gateway process ends, however
//! it ends, and every model server ends with it.
//!
//! The Gateway process itself joins the job before its first model server
//! starts, so every process it starts is in the job from the moment it
//! exists. Placing a model server in the job only after it was made would
//! leave it behind, suspended, when the Gateway is killed in between (while
//! Windows is still making it, which can take a while). The Gateway's other
//! short-lived programs (`llama-server --version`) are in the job too. When
//! the Gateway cannot join, each model server is still placed in the job
//! before it runs. The job lets a program leave it only when the program is
//! started asking to: Workshop and the browser, which must outlive the
//! Gateway ([`start_detached`], [`open_url_detached`], C-3.9); model servers
//! never ask.
//!
//! Programs that must outlive the Gateway (Workshop from the tray, C-3.9;
//! the browser that opens the Settings page, C-3.5, C-3.6, C-8.3; the file
//! manager, S-19.32) are started as Workshop starts the Gateway:
//! with no console, in a new process group, with standard input and output
//! sent to null, and outside the job. Where a job the Gateway was itself
//! started in forbids breaking away, the program is started inside it, with
//! a warning.
//!
//! The browser is reached through Windows' own `rundll32.exe`, from the
//! System32 folder Windows names, as `rundll32.exe
//! url.dll,FileProtocolHandler <url>`: it hands the URL, whole, to the
//! program Windows has for `http` addresses (the default browser), as a
//! clicked web link is opened. `rundll32.exe` is started outside the job,
//! so the browser it starts is outside it too and stays open whatever
//! happens to the Gateway. (Explorer, used before, is not made to take a
//! URL: on 2026-11-21 it showed a folder instead.)

use crate::error::{PlatformError, format_span};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

/// The most bytes [`run_with_limit`] keeps of each stream.
const KEPT: u64 = 1024 * 1024;
/// How often a running bounded subprocess is looked at.
const POLL: Duration = Duration::from_millis(25);
/// How many times a rename or removal is tried again while the system
/// answers "access denied" or "in use".
const RETRIES: u32 = 8;
/// The pause between those tries: 8 of them make about 6 seconds.
const RETRY_PAUSE: Duration = Duration::from_millis(750);

/// Starts `command` with no console window, suspended, places it
/// in the Gateway's job object and only then lets it run. When it
/// cannot be placed, a warning is logged and it runs on; when it
/// cannot be resumed, it is ended by its handle and the start fails.
///
/// # Errors
/// Returns [`PlatformError::SpawnStart`] if spawning fails, or
/// [`PlatformError::SpawnResumeIo`] / [`PlatformError::SpawnNoThread`] if
/// resuming fails.
pub fn spawn_tied(command: &mut Command) -> Result<Child, PlatformError> {
    spawn_with(command, tie)
}

/// [`spawn_tied`], placing the process with `assign`. The Gateway joins
/// the job first, so the process is in it from the start.
pub(crate) fn spawn_with<E: std::fmt::Display>(
    command: &mut Command,
    assign: impl FnOnce(&Child) -> Result<(), E>,
) -> Result<Child, PlatformError> {
    join();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    }
    let child = command.spawn().map_err(PlatformError::SpawnStart)?;
    let ended = |mut child: Child, error: PlatformError| {
        let _ = child.kill();
        let _ = child.wait();
        Err(error)
    };
    if let Err(reason) = assign(&child) {
        tracing::warn!("could not tie child to gateway lifetime: {reason}");
    }
    if let Err(error) = resume(&child) {
        return ended(child, error);
    }
    Ok(child)
}

/// A job object of its own for one short-lived program and every process
/// it starts, set to end them all when it closes: dropping it, or
/// [`Tree::end`], stops the whole tree, not only the program (a `.cmd`
/// file's `cmd.exe` and the `node` or `python` it started). Elsewhere it
/// holds nothing.
#[derive(Debug)]
pub struct Tree {
    /// The job's handle, as its address.
    #[cfg(windows)]
    job: usize,
}

impl Tree {
    /// Ends every process in the tree now.
    pub fn end(&self) {
        #[cfg(windows)]
        windows::end_tree(self.job);
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        #[cfg(windows)]
        windows::close_tree(self.job);
    }
}

/// Starts `command` as `spawn_with` does, placed in a new [`Tree`] before
/// it runs, so every process it starts is in the tree too. When the tree
/// cannot be made or the program placed in it, it is ended and the start
/// fails.
///
/// # Errors
/// Returns `Spawn*` [`PlatformError`] variants on failure.
pub fn spawn_tree(command: &mut Command) -> Result<(Child, Tree), PlatformError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        join();
        let job = windows::new_tree().map_err(PlatformError::SpawnJob)?;
        let tree = Tree { job };
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn().map_err(PlatformError::SpawnStart)?;
        // Placed while still suspended, so nothing it starts is outside.
        let started = windows::place(job, &child)
            .map_err(PlatformError::SpawnPlaceJob)
            .and_then(|()| resume(&child));
        if let Err(error) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((child, tree))
    }
    #[cfg(not(windows))]
    {
        Ok((spawn_with(command, |_| Ok::<(), io::Error>(()))?, Tree {}))
    }
}

/// Makes the Gateway's job object, if not made yet, with the Gateway in it.
fn join() {
    #[cfg(windows)]
    {
        let _ = windows::job();
    }
}

/// Places `child` in the Gateway's job object, made at first use, so it ends
/// with the Gateway; one already in it (started while the Gateway
/// is in it) is left there.
#[cfg_attr(
    not(windows),
    expect(
        clippy::unnecessary_wraps,
        reason = "matches the fallible Windows job-object placement"
    )
)]
fn tie(child: &Child) -> io::Result<()> {
    #[cfg(windows)]
    {
        windows::tie(child)
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        Ok(())
    }
}

/// Lets the suspended `child` run.
#[cfg_attr(
    not(windows),
    expect(
        clippy::unnecessary_wraps,
        reason = "matches the fallible Windows thread resume"
    )
)]
fn resume(child: &Child) -> Result<(), PlatformError> {
    #[cfg(windows)]
    {
        windows::resume(child.id())
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        Ok(())
    }
}

/// Whether `child` is in the Gateway's job object.
#[cfg(all(test, windows))]
pub(crate) fn in_job(child: &Child) -> io::Result<bool> {
    windows::in_job(child)
}

/// The limit flags of the Gateway's job object.
#[cfg(all(test, windows))]
pub(crate) fn limit_flags() -> io::Result<u32> {
    windows::limit_flags()
}

/// How [`run_bounded`] runs a program.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Bounds {
    /// How long it may run.
    pub(crate) limit: Duration,
    /// How long, once it ended or was stopped, it and its output are still
    /// waited for, both within this one span.
    pub(crate) grace: Duration,
    /// The most bytes kept of each stream; the rest is read and dropped.
    pub(crate) most: u64,
    /// Whether only standard output is kept (standard error goes nowhere).
    pub(crate) stdout_only: bool,
    /// Whether it runs in a job of its own with everything it starts
    /// ([`spawn_tree`]): all of them are ended when it runs out of time or
    /// ends.
    pub(crate) tree: bool,
}

/// Runs `command` with no input and its output collected, allowed `limit`,
/// then stopped by its handle together with every process it started (a
/// job of its own). From the moment it ends or is stopped, one `grace`
/// covers both the wait for it to end (Windows may hold a stopped program)
/// and the wait for its output (a process it started may hold the pipes
/// open); it is never waited for longer. Returns how it ended and its
/// output (standard output, then standard error, trimmed; at most 1 MiB of
/// each), or why it did not end (with partial output on
/// [`PlatformError::process_output`]).
///
/// # Errors
/// Returns [`PlatformError::ProcessTimedOut`] or
/// [`PlatformError::ProcessFailed`] if spawning, waiting, or the timeout fails.
pub fn run_with_limit(
    command: Command,
    limit: Duration,
    grace: Duration,
) -> Result<(ExitStatus, String), PlatformError> {
    run_bounded(
        command,
        Bounds {
            limit,
            grace,
            most: KEPT,
            stdout_only: false,
            tree: true,
        },
    )
}

/// Runs `command` inside a [`Tree`] job object capturing standard output only
/// (up to `most` bytes, with standard error sent to null), stopped after
/// `limit` and drained for at most `grace`.
///
/// # Errors
/// Returns [`PlatformError::ProcessTimedOut`] or
/// [`PlatformError::ProcessFailed`] if spawning, waiting, or the timeout fails.
pub fn run_stdout_with_limit(
    command: Command,
    limit: Duration,
    grace: Duration,
    most: u64,
) -> Result<(ExitStatus, String), PlatformError> {
    run_bounded(
        command,
        Bounds {
            limit,
            grace,
            most,
            stdout_only: true,
            tree: true,
        },
    )
}

/// [`run_with_limit`] within `bounds`.
pub(crate) fn run_bounded(
    command: Command,
    bounds: Bounds,
) -> Result<(ExitStatus, String), PlatformError> {
    run_stopping(command, bounds, stop_tree)
}

/// Ends `child` and every process in its `tree` now, by their handles.
fn stop_tree(child: &mut Child, tree: Option<&Tree>) {
    if let Some(tree) = tree {
        tree.end();
    }
    let _ = child.kill();
}

enum WaitOutcome {
    Exited(ExitStatus),
    TimedOut,
    WaitError(io::Error),
}

/// [`run_bounded`], ending the program with `stop` when its time is up.
pub(crate) fn run_stopping(
    mut command: Command,
    bounds: Bounds,
    stop: impl FnOnce(&mut Child, Option<&Tree>),
) -> Result<(ExitStatus, String), PlatformError> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if bounds.stdout_only {
            Stdio::null()
        } else {
            Stdio::piped()
        });
    let (mut child, tree) = if bounds.tree {
        let (child, tree) =
            spawn_tree(&mut command).map_err(|err| PlatformError::ProcessFailed {
                source: Box::new(err),
                output: String::new(),
            })?;
        (child, Some(tree))
    } else {
        no_window(&mut command);
        let child = command
            .spawn()
            .map_err(|err| PlatformError::ProcessFailed {
                source: Box::new(PlatformError::SpawnStart(err)),
                output: String::new(),
            })?;
        (child, None)
    };
    let most = bounds.most;
    let readers = [
        child.stdout.take().map(|stream| collect(stream, most)),
        child.stderr.take().map(|stream| collect(stream, most)),
    ];
    let started = Instant::now();
    // One grace from the moment it ended or was stopped covers both the
    // wait for it to end and the wait for its output.
    let mut deadline = None;
    let outcome = loop {
        match child.try_wait() {
            Ok(Some(status)) => break WaitOutcome::Exited(status),
            Ok(None) if started.elapsed() >= bounds.limit => {
                let until = Instant::now() + bounds.grace;
                deadline = Some(until);
                stop(&mut child, tree.as_ref());
                // Never waited for without a limit once its time is up.
                let left = until.saturating_duration_since(Instant::now());
                if wait_within(&mut child, left).is_none() {
                    tracing::warn!(
                        "{:?} was stopped after {} but has not ended yet",
                        command.get_program(),
                        format_span(bounds.limit)
                    );
                }
                break WaitOutcome::TimedOut;
            }
            Ok(None) => thread::sleep(POLL),
            Err(error) => break WaitOutcome::WaitError(error),
        }
    };
    // Whatever it started and left running ends with its tree, which
    // closes the pipes too.
    drop(tree);
    let deadline = deadline.unwrap_or_else(|| Instant::now() + bounds.grace);
    let output: Vec<String> = readers
        .into_iter()
        .flatten()
        .filter_map(|reader| {
            reader
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
                .ok()
        })
        .collect();
    let output = output.join("\n").trim().to_owned();
    match outcome {
        WaitOutcome::Exited(status) => Ok((status, output)),
        WaitOutcome::TimedOut => Err(PlatformError::ProcessTimedOut {
            limit: bounds.limit,
            output,
        }),
        WaitOutcome::WaitError(error) => Err(PlatformError::ProcessFailed {
            source: Box::new(PlatformError::Io(error)),
            output,
        }),
    }
}

/// Waits at most `within` for `child` to end; how it ended, or `None`
/// when it has not (Windows may hold a stopped program a long while, for
/// example while a file it opened is being scanned).
pub(crate) fn wait_within(child: &mut Child, within: Duration) -> Option<ExitStatus> {
    let deadline = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) if Instant::now() < deadline => thread::sleep(POLL),
            Ok(None) | Err(_) => return None,
        }
    }
}

/// Reads `stream` on a thread of its own: its first `most` bytes, as lossy
/// text, sent then; the rest is read and dropped until the stream ends, so
/// the program never waits on a full pipe.
fn collect(stream: impl io::Read + Send + 'static, most: u64) -> mpsc::Receiver<String> {
    let (send, receive) = mpsc::channel();
    thread::spawn(move || {
        use std::io::Read as _;
        let mut bytes = Vec::new();
        let mut kept = stream.take(most);
        let _ = kept.read_to_end(&mut bytes);
        let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
        let _ = io::copy(&mut kept.into_inner(), &mut io::sink());
    });
    receive
}

/// Starts a console program without a window of its own: the Gateway may
/// have no console.
#[cfg(windows)]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Other systems open no windows.
#[cfg(not(windows))]
fn no_window(_: &mut Command) {}

/// Makes `folder` exist and be empty.
///
/// # Errors
/// Returns [`PlatformError::EmptyDir`] or [`PlatformError::CreateDir`] if
/// removing or recreating `folder` fails.
pub(crate) fn empty_dir(folder: &Path) -> Result<(), PlatformError> {
    if folder.exists() {
        fs::remove_dir_all(folder).map_err(|source| PlatformError::EmptyDir {
            path: folder.to_path_buf(),
            source,
        })?;
    }
    fs::create_dir_all(folder).map_err(|source| PlatformError::CreateDir {
        path: folder.to_path_buf(),
        source,
    })
}

/// Runs `step`, trying again up to 8 times (~6 s) while the system
/// answers "access denied" or "in use".
///
/// # Errors
/// Returns [`PlatformError::Io`] if `step` still fails after retries.
pub fn retried_io(step: impl Fn() -> io::Result<()>) -> Result<(), PlatformError> {
    retried_io_with(step, RETRY_PAUSE).map_err(PlatformError::from)
}

/// [`retried_io`] with `pause` between tries.
pub(crate) fn retried_io_with(
    step: impl Fn() -> io::Result<()>,
    pause: Duration,
) -> io::Result<()> {
    let mut tries = 0;
    loop {
        match step() {
            Err(error) if tries < RETRIES && busy(&error) => {
                tries += 1;
                thread::sleep(pause);
            }
            other => return other,
        }
    }
}

/// Whether `error` is "access denied" or "in use", which an antivirus or
/// Windows still releasing a program can cause for a moment.
fn busy(error: &io::Error) -> bool {
    // ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION, ERROR_LOCK_VIOLATION.
    error.kind() == io::ErrorKind::PermissionDenied
        || (cfg!(windows) && matches!(error.raw_os_error(), Some(5 | 32 | 33)))
}

/// Starts `program` with no arguments, detached from the Gateway. The program
/// is left to run: dropping its handle neither waits for it nor ends it.
///
/// # Errors
/// Returns [`PlatformError::DetachedSpawn`] if spawning fails.
pub fn start_detached(program: &Path) -> Result<(), PlatformError> {
    spawn_detached_child(program, &[], None).map(drop)
}

/// Starts `program` with `args` and then `raw` (see `detached_command`),
/// detached from the Gateway and outside its job, as the browser is: the file
/// manager stays open whatever happens to the Gateway.
///
/// # Errors
/// Returns [`PlatformError::DetachedSpawn`] if spawning fails.
pub fn start_detached_with(
    program: &Path,
    args: &[&OsStr],
    raw: Option<&str>,
) -> Result<(), PlatformError> {
    spawn_detached_child(program, args, raw).map(drop)
}

/// Opens `url` in the default browser, detached from the Gateway.
///
/// # Errors
/// Returns `InvalidBrowserUrl`, `BrowserUnsupportedOs`, `System32*`, or
/// `DetachedSpawn` [`PlatformError`] variants on failure.
pub fn open_url_detached(url: &str) -> Result<(), PlatformError> {
    let (program, args) = browser_command(url)?;
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    spawn_detached_child(&program, &args, None).map(drop)
}

/// The program, and its arguments, that open `url` in the default
/// browser: what [`open_url_detached`] starts, and what test builds record.
/// Only an `http://` URL that stays one argument as written (no space, quote
/// or other character a command line would split or change) is opened; the
/// error never holds the URL, which holds the key.
///
/// # Errors
/// Returns [`PlatformError::InvalidBrowserUrl`],
/// [`PlatformError::BrowserUnsupportedOs`], or `System32*` on failure.
pub fn browser_command(url: &str) -> Result<(PathBuf, Vec<OsString>), PlatformError> {
    if !one_web_address(url) {
        return Err(PlatformError::InvalidBrowserUrl);
    }
    #[cfg(windows)]
    {
        let rundll32 = system_folder_win32()?.join("rundll32.exe");
        let handler = OsString::from("url.dll,FileProtocolHandler");
        Ok((rundll32, vec![handler, OsString::from(url)]))
    }
    #[cfg(not(windows))]
    {
        Err(PlatformError::BrowserUnsupportedOs)
    }
}

/// Whether `url` is an `http://` address of printable ASCII with no space
/// or quote: a command-line argument Windows passes on unchanged.
fn one_web_address(url: &str) -> bool {
    url.starts_with("http://")
        && url
            .bytes()
            .all(|byte| byte.is_ascii_graphic() && byte != b'"')
}

/// The System32 folder, as Windows itself names it (where `rundll32.exe`
/// is), not as an environment variable says. When Windows cannot say, the
/// browser is not opened: nothing else is tried.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the System32 folder is read only through the Windows API (windows-sys)"
)]
fn system_folder_win32() -> Result<PathBuf, PlatformError> {
    use std::os::windows::ffi::OsStringExt as _;
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buffer = vec![0_u16; 260];
    // A second try is for a folder longer than the first buffer.
    for _ in 0..2 {
        let size = u32::try_from(buffer.len()).unwrap_or(u32::MAX);
        // SAFETY: the buffer holds `size` UTF-16 units, all the call may
        // write.
        let written = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), size) };
        let written = usize::try_from(written).unwrap_or(0);
        if written == 0 {
            return Err(PlatformError::System32Io(io::Error::last_os_error()));
        }
        if written < buffer.len() {
            // It fitted: `written` units, without the ending null.
            buffer.truncate(written);
            return Ok(OsString::from_wide(&buffer).into());
        }
        // Too small: `written` is the size needed, the ending null included.
        buffer.resize(written, 0);
    }
    Err(PlatformError::System32Growing)
}

/// Spawns `program` detached, giving the started child.
fn spawn_detached_child(
    program: &Path,
    args: &[&OsStr],
    raw: Option<&str>,
) -> Result<Child, PlatformError> {
    match detached_command(program, args, raw, true).spawn() {
        Ok(child) => Ok(child),
        Err(error) if refused_breakaway(&error) => {
            tracing::warn!(
                "{} cannot be started outside the job the Gateway was started in; it may end with the Gateway",
                program.display()
            );
            detached_command(program, args, raw, false)
                .spawn()
                .map_err(PlatformError::DetachedSpawn)
        }
        Err(error) => Err(PlatformError::DetachedSpawn(error)),
    }
}

/// The command for `program` with `args`: detached, and outside the job
/// when `breakaway`; `raw`, when given, is written last on Windows' command
/// line exactly as it is (elsewhere it is one more argument).
fn detached_command(
    program: &Path,
    args: &[&OsStr],
    raw: Option<&str>,
    breakaway: bool,
) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(detached_flags(breakaway));
        if let Some(raw) = raw {
            command.raw_arg(raw);
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        let _ = breakaway;
        if let Some(raw) = raw {
            command.arg(raw);
        }
        command.process_group(0);
    }
    command
}

/// Windows' start flags: no console, a new process group and, when
/// `breakaway`, outside the job.
#[cfg(windows)]
fn detached_flags(breakaway: bool) -> u32 {
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };
    let away = if breakaway {
        CREATE_BREAKAWAY_FROM_JOB
    } else {
        0
    };
    DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | away
}

/// Whether `error` is Windows refusing to start a program outside a job
/// that does not allow it (access denied).
fn refused_breakaway(error: &io::Error) -> bool {
    cfg!(windows) && error.raw_os_error() == Some(5)
}

/// Whether environment variable names `one` and `other` refer to the same OS
/// environment variable (case-insensitive on Windows, exact elsewhere).
#[must_use]
pub fn same_env_var(one: &str, other: &str) -> bool {
    if cfg!(windows) {
        one.eq_ignore_ascii_case(other)
    } else {
        one == other
    }
}

/// Returns `(pid, started_epoch_secs)` for the current process (`0` when OS
/// start time is unavailable).
#[must_use]
pub fn own_process_identity() -> (u32, u64) {
    #[cfg(windows)]
    let started = windows::own_started();
    #[cfg(not(windows))]
    let started = 0;
    (std::process::id(), started)
}

/// Returns the Unix-epoch start timestamp in seconds for `child` (`0` on
/// non-Windows platforms or when unavailable).
#[must_use]
pub fn child_started_secs(child: &Child) -> u64 {
    #[cfg(windows)]
    {
        windows::child_started(child)
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        0
    }
}

/// Returns the resident working-set memory of `child` in bytes, when readable.
#[must_use]
pub fn child_resident_bytes(child: &Child) -> Option<u64> {
    #[cfg(windows)]
    {
        windows::child_resident(child)
    }
    #[cfg(not(windows))]
    {
        let _ = child;
        None
    }
}

/// Whether a process with `pid` is currently running (`true` conservatively on
/// platforms without handle-based inspection or on `ERROR_ACCESS_DENIED`).
#[must_use]
pub fn is_pid_running(pid: u32) -> bool {
    #[cfg(windows)]
    {
        windows::is_pid_running(pid)
    }
    #[cfg(not(windows))]
    {
        let _ = pid;
        true
    }
}

/// Open OS handle to a running process for identity-checked leftover cleanup.
/// All fields are private and the underlying OS handle closes on drop.
#[derive(Debug)]
pub struct RunningProcess {
    #[cfg(windows)]
    raw: usize,
    _private: (),
}

impl RunningProcess {
    /// Opens `pid` for inspection (and termination when `to_end` is `true`) if
    /// it is currently running.
    #[must_use]
    pub fn open(pid: u32, to_end: bool) -> Option<Self> {
        #[cfg(windows)]
        {
            windows::open_running(pid, to_end).map(|raw| Self { raw, _private: () })
        }
        #[cfg(not(windows))]
        {
            let _ = (pid, to_end);
            None
        }
    }

    /// Unix-epoch start timestamp in seconds (`0` when unknown).
    #[must_use]
    pub fn started(&self) -> u64 {
        #[cfg(windows)]
        {
            windows::handle_started(self.raw)
        }
        #[cfg(not(windows))]
        {
            0
        }
    }

    /// Full executable image path of the open process, when readable.
    #[must_use]
    pub fn program(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        {
            windows::handle_program(self.raw)
        }
        #[cfg(not(windows))]
        {
            None
        }
    }

    /// Whether the process has exited.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        #[cfg(windows)]
        {
            windows::handle_exited(self.raw)
        }
        #[cfg(not(windows))]
        {
            true
        }
    }

    /// Terminates the process through its held OS handle.
    pub fn end(&self) {
        #[cfg(windows)]
        windows::handle_end(self.raw);
    }

    /// Polls until the process exits or `deadline` passes.
    #[must_use]
    pub fn wait_until(&self, deadline: Instant) -> bool {
        loop {
            if self.has_exited() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(windows)]
impl Drop for RunningProcess {
    fn drop(&mut self) {
        windows::handle_close(self.raw);
    }
}

/// Resolves `<WindowsDir>\explorer.exe` via `GetSystemWindowsDirectoryW` on
/// Windows.
///
/// # Errors
/// Returns [`PlatformError`] if the Windows directory cannot be queried or on
/// non-Windows platforms.
pub fn windows_explorer_path() -> Result<PathBuf, PlatformError> {
    #[cfg(windows)]
    {
        windows::explorer_path()
    }
    #[cfg(not(windows))]
    {
        Err(PlatformError::ExplorerUnsupportedOs)
    }
}

#[cfg(windows)]
#[path = "process_windows.rs"]
mod windows;

#[cfg(all(test, windows))]
#[path = "process-job-tests.rs"]
mod job_tests;

#[cfg(test)]
#[path = "process-place-tests.rs"]
mod place_tests;

#[cfg(all(test, windows))]
#[path = "process-detached-tests.rs"]
mod detached_tests;
