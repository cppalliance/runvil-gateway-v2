//! Model servers end with the Gateway (S-1.22) and start with no console
//! window (S-1.7).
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
//! Gateway (`startup::detached`, C-3.9); model servers never ask. Linux
//! and macOS (S-1.23) are stage 6; there a model server is only started.

#[cfg(test)]
#[cfg(windows)]
#[path = "job-tests.rs"]
mod tests;

use std::process::Child;
use std::process::Command;
/// Why a model server could not be started tied to the Gateway.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SpawnError {
    /// The process could not be started.
    #[error("{0}")]
    Start(#[from] std::io::Error),
    /// Its main thread could not be resumed; it was ended.
    #[error("could not resume it: {0}")]
    Resume(String),
}

/// Starts `command` with no console window (S-1.7), suspended, places it
/// in the Gateway's job object (S-1.22) and only then lets it run. When it
/// cannot be placed, a warning is logged and it runs on (S-1.22); when it
/// cannot be resumed, it is ended by its handle and the start fails.
pub(crate) fn spawn_tied(command: &mut Command) -> Result<Child, SpawnError> {
    spawn_with(command, tie)
}

/// [`spawn_tied`], placing the process with `assign`. The Gateway joins
/// the job first, so the process is in it from the start.
pub(crate) fn spawn_with(
    command: &mut Command,
    assign: impl FnOnce(&Child) -> Result<(), String>,
) -> Result<Child, SpawnError> {
    join();
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
    }
    let child = command.spawn()?;
    let ended = |mut child: Child, error: SpawnError| {
        let _ = child.kill();
        let _ = child.wait();
        Err(error)
    };
    if let Err(reason) = assign(&child) {
        tracing::warn!("could not tie child to gateway lifetime: {reason}");
    }
    if let Err(reason) = resume(&child) {
        return ended(child, SpawnError::Resume(reason));
    }
    Ok(child)
}

/// A job object of its own for one short-lived program and every process
/// it starts, set to end them all when it closes: dropping it, or
/// [`Tree::end`], stops the whole tree, not only the program (a `.cmd`
/// file's `cmd.exe` and the `node` or `python` it started). Elsewhere it
/// holds nothing.
#[derive(Debug)]
pub(crate) struct Tree {
    /// The job's handle, as its address.
    #[cfg(windows)]
    job: usize,
}

impl Tree {
    /// Ends every process in the tree now.
    #[cfg_attr(
        not(windows),
        expect(clippy::unused_self, reason = "matches the Windows job-tree method")
    )]
    pub(crate) fn end(&self) {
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

/// Starts `command` as [`spawn_with`] does, placed in a new [`Tree`] before
/// it runs, so every process it starts is in the tree too. When the tree
/// cannot be made or the program placed in it, it is ended and the start
/// fails.
pub(crate) fn spawn_tree(command: &mut Command) -> Result<(Child, Tree), SpawnError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};
        join();
        let job = windows::new_tree().map_err(SpawnError::Resume)?;
        let tree = Tree { job };
        command.creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED);
        let mut child = command.spawn()?;
        // Placed while still suspended, so nothing it starts is outside.
        let started = windows::place(job, &child)
            .map_err(|reason| format!("could not place it in a job: {reason}"))
            .and_then(|()| resume(&child));
        if let Err(reason) = started {
            let _ = child.kill();
            let _ = child.wait();
            return Err(SpawnError::Resume(reason));
        }
        Ok((child, tree))
    }
    #[cfg(not(windows))]
    {
        Ok((spawn_with(command, |_| Ok(()))?, Tree {}))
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
/// with the Gateway (S-1.22); one already in it (started while the Gateway
/// is in it) is left there. On failure, the reason.
#[cfg_attr(
    not(windows),
    expect(
        clippy::unnecessary_wraps,
        reason = "matches the fallible Windows job-object placement"
    )
)]
fn tie(child: &Child) -> Result<(), String> {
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
fn resume(child: &Child) -> Result<(), String> {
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
pub(crate) fn in_job(child: &Child) -> Result<bool, String> {
    windows::in_job(child)
}

/// The limit flags of the Gateway's job object.
#[cfg(all(test, windows))]
pub(crate) fn limit_flags() -> Result<u32, String> {
    windows::limit_flags()
}

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "the job object is reached only through the Windows API (windows-sys, PLAN.md list)"
)]
mod windows {
    use std::os::windows::io::AsRawHandle as _;
    use std::process::Child;
    use std::sync::OnceLock;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, TH32CS_SNAPTHREAD, THREADENTRY32, Thread32First, Thread32Next,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, OpenThread, ResumeThread, THREAD_SUSPEND_RESUME,
    };

    /// The job's handle, kept as its address so it can sit in a static; it
    /// is never closed.
    static JOB: OnceLock<Result<usize, String>> = OnceLock::new();

    /// The last system error, in words.
    fn last_error() -> String {
        std::io::Error::last_os_error().to_string()
    }

    /// Makes the job, set to end its processes when it closes.
    fn create() -> Result<usize, String> {
        // SAFETY: null attributes and a null name ask for an unnamed job
        // with default security; the call reads nothing else.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error());
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        // Breaking away is allowed only to programs started asking for it,
        // which model servers never do (`startup::detached`, C-3.9).
        limits.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|error| error.to_string())?;
        // SAFETY: `job` is the valid handle just made, and the pointer and
        // size describe `limits`, which outlives the call.
        let set = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        };
        if set == 0 {
            let reason = last_error();
            // SAFETY: `job` is valid and not used again.
            unsafe { CloseHandle(job) };
            return Err(reason);
        }
        // SAFETY: `job` is valid, and the pseudo handle of the current
        // process needs no closing.
        if unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) } == 0 {
            tracing::warn!(
                "the Gateway could not join its job object ({}); a model server being started when the Gateway is killed may be left behind",
                last_error()
            );
        }
        Ok(job.expose_provenance())
    }

    /// A new job of its own for one program's tree, set to end its
    /// processes when it closes; no breaking away. Its handle as an address.
    pub(super) fn new_tree() -> Result<usize, String> {
        // SAFETY: null attributes and a null name ask for an unnamed job
        // with default security; the call reads nothing else.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error());
        }
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|error| error.to_string())?;
        // SAFETY: `job` is the valid handle just made, and the pointer and
        // size describe `limits`, which outlives the call.
        let set = unsafe {
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            )
        };
        if set == 0 {
            let reason = last_error();
            // SAFETY: `job` is valid and not used again.
            unsafe { CloseHandle(job) };
            return Err(reason);
        }
        Ok(job.expose_provenance())
    }

    /// Places `child` in the tree's job `job`.
    pub(super) fn place(job: usize, child: &Child) -> Result<(), String> {
        let job: HANDLE = std::ptr::with_exposed_provenance_mut(job);
        // SAFETY: `job` is valid until the tree is dropped, and `child`
        // holds its process's handle open for the call.
        if unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) } == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// Ends every process in the tree's job `job`.
    pub(super) fn end_tree(job: usize) {
        let job: HANDLE = std::ptr::with_exposed_provenance_mut(job);
        // SAFETY: `job` is valid until the tree is dropped.
        unsafe { windows_sys::Win32::System::JobObjects::TerminateJobObject(job, 1) };
    }

    /// Closes the tree's job `job`, ending every process still in it.
    pub(super) fn close_tree(job: usize) {
        let job: HANDLE = std::ptr::with_exposed_provenance_mut(job);
        // SAFETY: `job` is valid and closed only here, once, when the tree
        // is dropped.
        unsafe { CloseHandle(job) };
    }

    /// Places `child` in the job, unless it is in it already.
    pub(super) fn tie(child: &Child) -> Result<(), String> {
        if in_job(child)? {
            return Ok(());
        }
        let job = job()?;
        // SAFETY: the job's handle is valid for the life of the process (it
        // is never closed), and `child` holds its process's handle open for
        // the call.
        let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) };
        if assigned == 0 {
            return Err(last_error());
        }
        Ok(())
    }

    /// The job's handle, made at first use with the Gateway in it.
    pub(super) fn job() -> Result<HANDLE, String> {
        let job = JOB.get_or_init(create).clone()?;
        Ok(std::ptr::with_exposed_provenance_mut(job))
    }

    /// Resumes every thread of the suspended process `pid`: its main thread,
    /// the only one a process started suspended has.
    pub(super) fn resume(pid: u32) -> Result<(), String> {
        // SAFETY: asks for a snapshot of every thread; reads nothing else.
        let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
            return Err(last_error());
        }
        let mut entry = THREADENTRY32 {
            dwSize: u32::try_from(size_of::<THREADENTRY32>()).unwrap_or(0),
            ..THREADENTRY32::default()
        };
        let mut resumed = 0;
        let mut failure = None;
        // SAFETY: `snapshot` is valid and `entry` is a THREADENTRY32 with its
        // size set, written by the call.
        let mut more = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: opens a thread by id with the right to resume it.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if thread.is_null() {
                    failure = Some(last_error());
                } else {
                    // SAFETY: `thread` is the valid handle just opened.
                    if unsafe { ResumeThread(thread) } == u32::MAX {
                        failure = Some(last_error());
                    } else {
                        resumed += 1;
                    }
                    // SAFETY: `thread` is valid and not used again.
                    unsafe { CloseHandle(thread) };
                }
            }
            // SAFETY: as for Thread32First.
            more = unsafe { Thread32Next(snapshot, &raw mut entry) } != 0;
        }
        // SAFETY: `snapshot` is valid and not used again.
        unsafe { CloseHandle(snapshot) };
        match (resumed, failure) {
            (0, Some(reason)) => Err(reason),
            (0, None) => Err(format!("no thread of process {pid} was found")),
            _ => Ok(()),
        }
    }

    /// Whether `child` is in the job.
    pub(super) fn in_job(child: &Child) -> Result<bool, String> {
        let job = job()?;
        let mut result = 0;
        // SAFETY: both handles are valid for the call, and `result` is
        // written by it.
        let asked = unsafe {
            windows_sys::Win32::System::JobObjects::IsProcessInJob(
                child.as_raw_handle(),
                job,
                &raw mut result,
            )
        };
        if asked == 0 {
            return Err(last_error());
        }
        Ok(result != 0)
    }

    /// The job's limit flags.
    #[cfg(test)]
    pub(super) fn limit_flags() -> Result<u32, String> {
        use windows_sys::Win32::System::JobObjects::QueryInformationJobObject;
        let job = job()?;
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
            .map_err(|error| error.to_string())?;
        // SAFETY: `job` is valid for the life of the process, and the
        // pointer and size describe `limits`, which the call writes.
        let asked = unsafe {
            QueryInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&raw mut limits).cast(),
                size,
                std::ptr::null_mut(),
            )
        };
        if asked == 0 {
            return Err(last_error());
        }
        Ok(limits.BasicLimitInformation.LimitFlags)
    }
}
