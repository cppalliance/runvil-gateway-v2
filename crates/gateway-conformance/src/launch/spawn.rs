//! Starting the Gateway as Workshop does, or the `ctrl-c` helper
//! that starts it for the Ctrl+C test.

use std::process::{Child, Command};

/// Windows: a new process group.
#[cfg(windows)]
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
/// Windows: no console.
#[cfg(windows)]
const DETACHED_PROCESS: u32 = 0x0000_0008;
/// Windows: outside the starting process's job object, where allowed.
#[cfg(windows)]
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Spawns `command` detached as Workshop does: on Windows in a new
/// process group with no console, elsewhere in its own process group. With
/// `breakaway`, on Windows it first asks to break away from the job object
/// too, and tries again without when that is refused (a job that forbids
/// breakaway refuses with "access denied"), exactly as Workshop does.
pub(super) fn spawn_detached(command: &mut Command, breakaway: bool) -> std::io::Result<Child> {
    #[cfg(not(windows))]
    let _ = breakaway;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        let detached = CREATE_NEW_PROCESS_GROUP | DETACHED_PROCESS;
        if !breakaway {
            return command.creation_flags(detached).spawn();
        }
        match command
            .creation_flags(detached | CREATE_BREAKAWAY_FROM_JOB)
            .spawn()
        {
            Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
                command.creation_flags(detached).spawn()
            }
            result => result,
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0).spawn()
    }
    #[cfg(not(any(windows, unix)))]
    {
        command.spawn()
    }
}

/// Windows: a console of its own that has no window.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Spawns `command` (the `ctrl-c` helper) on Windows with a console of its
/// own (no window) and in a new process group, which it leads, so the
/// helper can send Ctrl+C to that group alone. Elsewhere
/// it starts as usual.
pub(super) fn spawn_in_own_console(command: &mut Command) -> std::io::Result<Child> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP);
    }
    command.spawn()
}
