//! Trying a new build, putting it in place safely and repairing an
//! interrupted install (S-13.13, S-13.14, S-13.15).

use crate::llama::find as record;
use crate::llama::find::PROGRAM;
use crate::llama::job::Tree;
use std::collections::VecDeque;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::ExitStatus;
use std::process::Stdio;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use std::time::Instant;
/// How long a new build's `--version` may take (S-13.13).
pub(crate) const VERSION_LIMIT: Duration = Duration::from_secs(60);

/// How many times a rename or removal is tried again while the system
/// answers "access denied" or "in use" (S-13.14).
const RETRIES: u32 = 8;

/// The pause between those tries: 8 of them make about 6 seconds.
const RETRY_PAUSE: Duration = Duration::from_millis(750);

/// How long the output of a finished `--version` is still waited for.
const OUTPUT_GRACE: Duration = Duration::from_secs(5);

/// How often a running `--version` is looked at.
const POLL: Duration = Duration::from_millis(25);

/// The install folder and its working folders (S-13.2).
#[derive(Debug, Clone)]
pub(crate) struct Folders {
    /// `llama.cpp`, the install.
    pub(crate) install: PathBuf,
    /// `llama.cpp.download`.
    pub(crate) download: PathBuf,
    /// `llama.cpp.staging`.
    pub(crate) staging: PathBuf,
    /// `llama.cpp.rollback`.
    pub(crate) rollback: PathBuf,
}

/// The shallowest `llama-server` program under `folder`, searched breadth
/// first with folders in name order (S-13.13).
pub(crate) fn program_in(folder: &Path) -> Option<PathBuf> {
    let mut queue = VecDeque::from([folder.to_path_buf()]);
    while let Some(current) = queue.pop_front() {
        let Ok(entries) = fs::read_dir(&current) else {
            continue;
        };
        let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        let mut folders = Vec::new();
        for entry in entries {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() && entry.file_name() == PROGRAM {
                return Some(entry.path());
            }
        }
        queue.extend(folders);
    }
    None
}

/// Runs `program --version`, allowed `limit`; `Ok` when it ends
/// successfully in time (S-13.13).
pub(crate) fn try_version(program: &Path, limit: Duration) -> Result<(), String> {
    let failed = |status: &str, output: &str| {
        format!("the new llama-server failed to start ({status}): {output}")
    };
    let mut command = Command::new(program);
    command.arg("--version");
    match run_with_limit(command, limit, OUTPUT_GRACE) {
        Ok((status, _)) if status.success() => Ok(()),
        Ok((status, output)) => Err(failed(&status.to_string(), &output)),
        Err((reason, output)) => Err(failed(&reason, &output)),
    }
}

/// The most bytes [`run_with_limit`] keeps of each stream.
const KEPT: u64 = 1024 * 1024;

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
    /// ([`super::job::spawn_tree`]): all of them are ended when it runs out
    /// of time or ends.
    pub(crate) tree: bool,
}

/// Runs `command` with no input and its output collected, allowed `limit`,
/// then stopped by its handle together with every process it started (a
/// job of its own, [`Bounds::tree`]). From the moment it ends or is
/// stopped, one `grace` covers both the wait for it to end (Windows may
/// hold a stopped program) and the wait for its output (a process it
/// started may hold the pipes open); it is never waited for longer.
/// Returns how it ended and its output (standard output, then standard
/// error, trimmed; at most 1 MiB of each), or why it did not end and its
/// output so far.
pub(crate) fn run_with_limit(
    command: Command,
    limit: Duration,
    grace: Duration,
) -> Result<(ExitStatus, String), (String, String)> {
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

/// [`run_with_limit`] within `bounds`.
pub(crate) fn run_bounded(
    command: Command,
    bounds: Bounds,
) -> Result<(ExitStatus, String), (String, String)> {
    run_stopping(command, bounds, stop)
}

/// Ends `child` and every process in its `tree` now, by their handles.
fn stop(child: &mut Child, tree: Option<&Tree>) {
    if let Some(tree) = tree {
        tree.end();
    }
    let _ = child.kill();
}

/// [`run_bounded`], ending the program with `stop` when its time is up.
fn run_stopping(
    mut command: Command,
    bounds: Bounds,
    stop: impl FnOnce(&mut Child, Option<&Tree>),
) -> Result<(ExitStatus, String), (String, String)> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(if bounds.stdout_only {
            Stdio::null()
        } else {
            Stdio::piped()
        });
    let (mut child, tree) = if bounds.tree {
        let (child, tree) = crate::llama::job::spawn_tree(&mut command)
            .map_err(|error| (error.to_string(), String::new()))?;
        (child, Some(tree))
    } else {
        no_window(&mut command);
        let child = command
            .spawn()
            .map_err(|error| (error.to_string(), String::new()))?;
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
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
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
                        span(bounds.limit)
                    );
                }
                break Err(format!("no answer within {}", span(bounds.limit)));
            }
            Ok(None) => thread::sleep(POLL),
            Err(error) => break Err(error.to_string()),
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
    match status {
        Ok(status) => Ok((status, output)),
        Err(reason) => Err((reason, output)),
    }
}

/// `limit` in words: whole seconds as `N s`, anything else as `N ms`.
fn span(limit: Duration) -> String {
    if limit.subsec_nanos() == 0 {
        format!("{} s", limit.as_secs())
    } else {
        format!("{} ms", limit.as_millis())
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
/// have no console (C-3.2).
#[cfg(windows)]
fn no_window(command: &mut Command) {
    use std::os::windows::process::CommandExt as _;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

/// Other systems open no windows.
#[cfg(not(windows))]
fn no_window(_: &mut Command) {}

/// Puts the tried build in `folders.staging` in place (S-13.14): an old
/// rollback folder is removed, the current install moved aside to it, the
/// staging folder renamed to the install, then the rollback folder removed.
/// If the second rename fails the old install is put back.
pub(crate) fn put_in_place(folders: &Folders) -> Result<(), String> {
    if folders.rollback.exists() {
        retried(|| fs::remove_dir_all(&folders.rollback)).map_err(|error| {
            format!(
                "moving the old build aside ({error}); is a llama-server from it still running?"
            )
        })?;
    }
    let had_install = folders.install.exists();
    if had_install {
        retried(|| fs::rename(&folders.install, &folders.rollback)).map_err(|error| {
            format!(
                "moving the old build aside ({error}); is a llama-server from it still running?"
            )
        })?;
    }
    if let Err(error) = retried(|| fs::rename(&folders.staging, &folders.install)) {
        if had_install
            && let Err(back) = retried(|| fs::rename(&folders.rollback, &folders.install))
        {
            tracing::error!(
                "cannot put the old llama.cpp build back from {} ({back})",
                folders.rollback.display()
            );
        }
        return Err(format!(
            "putting the new build in place at {} ({error})",
            folders.install.display()
        ));
    }
    if had_install && let Err(error) = retried(|| fs::remove_dir_all(&folders.rollback)) {
        tracing::warn!(
            "cannot remove the old llama.cpp build at {} ({error})",
            folders.rollback.display()
        );
    }
    Ok(())
}

/// What the repair of an interrupted install did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Repair {
    /// Nothing needed doing.
    Nothing,
    /// The rollback folder was renamed back to the install.
    Restored,
    /// It should have been, but the rename failed: why.
    Failed(String),
}

/// When the install folder is missing but the rollback folder holds an
/// install record, renames the rollback folder back (S-13.15).
pub(crate) fn repair(folders: &Folders) -> Repair {
    if folders.install.exists() || record::read(&folders.rollback).is_none() {
        return Repair::Nothing;
    }
    match retried(|| fs::rename(&folders.rollback, &folders.install)) {
        Ok(()) => Repair::Restored,
        Err(error) => Repair::Failed(error.to_string()),
    }
}

/// Runs `step`, trying again up to [`RETRIES`] times while the system
/// answers "access denied" or "in use".
pub(crate) fn retried(step: impl Fn() -> io::Result<()>) -> io::Result<()> {
    retried_with(step, RETRY_PAUSE)
}

/// [`retried`] with `pause` between tries.
fn retried_with(step: impl Fn() -> io::Result<()>, pause: Duration) -> io::Result<()> {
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

#[cfg(test)]
#[path = "place-tests.rs"]
mod tests;
