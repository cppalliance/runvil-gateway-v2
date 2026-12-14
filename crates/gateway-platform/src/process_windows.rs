//! Windows Job Object and thread-resume implementation via `windows-sys`.

#![expect(
    unsafe_code,
    reason = "the job object is reached only through the Windows API (windows-sys)"
)]

use crate::error::PlatformError;
use std::io;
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

/// The job's handle, kept as its address so it can sit in a static; it is
/// never closed. Raw OS error codes are stored on failure so each caller gets
/// a typed `io::Error`.
static JOB: OnceLock<Result<usize, i32>> = OnceLock::new();

fn last_os_code() -> i32 {
    io::Error::last_os_error().raw_os_error().unwrap_or(1)
}

/// Makes the job, set to end its processes when it closes.
fn create() -> Result<usize, i32> {
    // SAFETY: null attributes and a null name ask for an unnamed job with
    // default security; the call reads nothing else.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(last_os_code());
    }
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    // Breaking away is allowed only to programs started asking for it,
    // which model servers never do (`gateway_platform::start_detached`, C-3.9).
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
    let Ok(size) = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()) else {
        // SAFETY: `job` is valid and not used again.
        unsafe { CloseHandle(job) };
        return Err(87); // ERROR_INVALID_PARAMETER
    };
    // SAFETY: `job` is the valid handle just made, and the pointer and size
    // describe `limits`, which outlives the call.
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size,
        )
    };
    if set == 0 {
        let code = last_os_code();
        // SAFETY: `job` is valid and not used again.
        unsafe { CloseHandle(job) };
        return Err(code);
    }
    // SAFETY: `job` is valid, and the pseudo handle of the current process
    // needs no closing.
    if unsafe { AssignProcessToJobObject(job, GetCurrentProcess()) } == 0 {
        tracing::warn!(
            "the Gateway could not join its job object ({}); a model server being started when the Gateway is killed may be left behind",
            io::Error::last_os_error()
        );
    }
    Ok(job.expose_provenance())
}

/// A new job of its own for one program's tree, set to end its processes when
/// it closes; no breaking away. Its handle as an address.
pub(super) fn new_tree() -> io::Result<usize> {
    // SAFETY: null attributes and a null name ask for an unnamed job with
    // default security; the call reads nothing else.
    let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if job.is_null() {
        return Err(io::Error::last_os_error());
    }
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
        .map_err(io::Error::other)?;
    // SAFETY: `job` is the valid handle just made, and the pointer and size
    // describe `limits`, which outlives the call.
    let set = unsafe {
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size,
        )
    };
    if set == 0 {
        let error = io::Error::last_os_error();
        // SAFETY: `job` is valid and not used again.
        unsafe { CloseHandle(job) };
        return Err(error);
    }
    Ok(job.expose_provenance())
}

/// Places `child` in the tree's job `job`.
pub(super) fn place(job: usize, child: &Child) -> io::Result<()> {
    let job: HANDLE = std::ptr::with_exposed_provenance_mut(job);
    // SAFETY: `job` is valid until the tree is dropped, and `child` holds its
    // process's handle open for the call.
    if unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) } == 0 {
        return Err(io::Error::last_os_error());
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
    // SAFETY: `job` is valid and closed only here, once, when the tree is dropped.
    unsafe { CloseHandle(job) };
}

/// Places `child` in the job, unless it is in it already.
pub(super) fn tie(child: &Child) -> io::Result<()> {
    if in_job(child)? {
        return Ok(());
    }
    let job = job()?;
    // SAFETY: the job's handle is valid for the life of the process (it is
    // never closed), and `child` holds its process's handle open for the call.
    let assigned = unsafe { AssignProcessToJobObject(job, child.as_raw_handle()) };
    if assigned == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// The job's handle, made at first use with the Gateway in it.
pub(super) fn job() -> io::Result<HANDLE> {
    let job = (*JOB.get_or_init(create)).map_err(io::Error::from_raw_os_error)?;
    Ok(std::ptr::with_exposed_provenance_mut(job))
}

/// Resumes every thread of the suspended process `pid`: its main thread, the
/// only one a process started suspended has.
pub(super) fn resume(pid: u32) -> Result<(), PlatformError> {
    // SAFETY: asks for a snapshot of every thread; reads nothing else.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.is_null() {
        return Err(PlatformError::SpawnResumeIo(io::Error::last_os_error()));
    }
    let mut entry = THREADENTRY32 {
        dwSize: u32::try_from(size_of::<THREADENTRY32>()).unwrap_or(0),
        ..THREADENTRY32::default()
    };
    let mut resumed = 0;
    let mut failure: Option<io::Error> = None;
    // SAFETY: `snapshot` is valid and `entry` is a THREADENTRY32 with its size
    // set, written by the call.
    let mut more = unsafe { Thread32First(snapshot, &raw mut entry) } != 0;
    while more {
        if entry.th32OwnerProcessID == pid {
            // SAFETY: opens a thread by id with the right to resume it.
            let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
            if thread.is_null() {
                failure = Some(io::Error::last_os_error());
            } else {
                // SAFETY: `thread` is the valid handle just opened.
                if unsafe { ResumeThread(thread) } == u32::MAX {
                    failure = Some(io::Error::last_os_error());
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
        (0, Some(error)) => Err(PlatformError::SpawnResumeIo(error)),
        (0, None) => Err(PlatformError::SpawnNoThread { pid }),
        _ => Ok(()),
    }
}

/// Whether `child` is in the job.
pub(super) fn in_job(child: &Child) -> io::Result<bool> {
    let job = job()?;
    let mut result = 0;
    // SAFETY: both handles are valid for the call, and `result` is written by it.
    let asked = unsafe {
        windows_sys::Win32::System::JobObjects::IsProcessInJob(
            child.as_raw_handle(),
            job,
            &raw mut result,
        )
    };
    if asked == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result != 0)
}

/// The job's limit flags.
#[cfg(test)]
pub(super) fn limit_flags() -> io::Result<u32> {
    use windows_sys::Win32::System::JobObjects::QueryInformationJobObject;
    let job = job()?;
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    let size = u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
        .map_err(io::Error::other)?;
    // SAFETY: `job` is valid for the life of the process, and the pointer and
    // size describe `limits`, which the call writes.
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
        return Err(io::Error::last_os_error());
    }
    Ok(limits.BasicLimitInformation.LimitFlags)
}
