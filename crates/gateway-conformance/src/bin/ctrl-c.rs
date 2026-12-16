//! A helper for the tests of the clean stop:
//! `ctrl-c <program> [arguments]` starts the program (a test's Gateway) and
//! sends it Ctrl+C, as a person pressing Ctrl+C in its console would, when
//! the line `ctrl-c` arrives on standard input. Once the program has
//! started, it writes `ctrl-c: started process <id>` on standard error, the
//! program's own output going to the same streams. It exits with the
//! program's exit status (1 when there is none to give); 2 for a wrong
//! command line or a program that cannot be started. When Ctrl+C is refused
//! or cannot be sent, or standard input ends (the harness stopping it, or
//! the test gone) while the program runs, it stops the program by its
//! handle and exits 3, so no Gateway is left behind.
//!
//! The harness starts it on Windows with a console of its own (no window)
//! and in a new process group (`GatewayCommand::in_own_console`), which it
//! leads. A new group's leader starts with Ctrl+C switched off, and a
//! program it starts inherits that, so it switches Ctrl+C back on just to
//! start the program, then off for itself. When asked, it checks that only
//! itself and that program share its console, and sends Ctrl+C to its own
//! process group's id, never to group 0. So the event can reach nothing but
//! the test's own Gateway: not the test runner, not the owner's console,
//! not any process the test did not start. Elsewhere it sends SIGINT to
//! that one process.

use std::io::{BufRead as _, Write as _};
use std::process::{Child, Command, ExitCode, Stdio};
use std::sync::mpsc::{self, TryRecvError};
use std::thread;
use std::time::Duration;

/// The start of the standard-error line naming the program's process id,
/// written once it has started (the harness reads it).
const STARTED: &str = "ctrl-c: started process ";

/// Program entry point.
fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let Some(program) = args.next() else {
        eprintln!("usage: ctrl-c <program> [arguments]");
        return ExitCode::from(2);
    };
    let mut command = Command::new(program);
    command.args(args).stdin(Stdio::null());
    let mut child = match platform::start(&mut command) {
        Ok(child) => child,
        Err(error) => {
            eprintln!("ctrl-c: cannot start the program: {error}");
            return ExitCode::from(2);
        }
    };
    // One whole line, so it never mixes with the program's own output.
    let _ = std::io::stderr().write_all(format!("{STARTED}{}\n", child.id()).as_bytes());
    let (lines, asked) = mpsc::channel();
    thread::spawn(move || {
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let code = status.code().and_then(|code| u8::try_from(code).ok());
                return ExitCode::from(code.unwrap_or(1));
            }
            Ok(None) => {}
            Err(error) => return stop(&mut child, &format!("cannot look at the program: {error}")),
        }
        match asked.try_recv() {
            Ok(line) if line.trim() == "ctrl-c" => {
                if let Err(error) = platform::send(child.id()) {
                    return stop(&mut child, &error);
                }
            }
            Ok(line) => return stop(&mut child, &format!("unknown request {line:?}")),
            Err(TryRecvError::Disconnected) => {
                return stop(&mut child, "standard input ended");
            }
            Err(TryRecvError::Empty) => {}
        }
        thread::sleep(Duration::from_millis(20));
    }
}

/// Says why, stops `child` by its handle, waits for it, and gives status 3.
fn stop(child: &mut Child, why: &str) -> ExitCode {
    eprintln!("ctrl-c: {why}: stopping the program by its handle");
    let _ = child.kill();
    let _ = child.wait();
    ExitCode::from(3)
}

/// Starting the program and sending it Ctrl+C on Windows.
#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "a console's Ctrl+C is sent only through the Windows API (windows-sys); the owner's OK, 2026-11-21"
)]
mod platform {
    use std::process::{Child, Command};

    use windows_sys::Win32::System::Console::{
        CTRL_C_EVENT, GenerateConsoleCtrlEvent, GetConsoleProcessList, SetConsoleCtrlHandler,
    };

    /// The last Windows error, as text.
    fn last() -> String {
        std::io::Error::last_os_error().to_string()
    }

    /// Switches Ctrl+C on (`ignore` false) or off for this process; a
    /// program started afterwards inherits it.
    fn ignore_ctrl_c(ignore: bool) -> std::io::Result<()> {
        // SAFETY: no handler routine, only the flag: plain values.
        if unsafe { SetConsoleCtrlHandler(None, i32::from(ignore)) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// Starts `command` hearing Ctrl+C, then stops hearing it here.
    pub(super) fn start(command: &mut Command) -> std::io::Result<Child> {
        ignore_ctrl_c(false)?;
        let child = command.spawn();
        ignore_ctrl_c(true)?;
        child
    }

    /// Sends Ctrl+C to this process's own group once only this process and
    /// `child` share its console.
    pub(super) fn send(child: u32) -> Result<(), String> {
        let own = std::process::id();
        let mut ids = [0u32; 8];
        let capacity = u32::try_from(ids.len()).map_err(|error| error.to_string())?;
        // SAFETY: `ids` is a writable buffer of exactly `capacity` ids.
        let count = unsafe { GetConsoleProcessList(ids.as_mut_ptr(), capacity) };
        let mut found = usize::try_from(count)
            .ok()
            .and_then(|count| ids.get(..count))
            .ok_or_else(|| format!("cannot list this console's processes ({count}): {}", last()))?
            .to_vec();
        let mut expected = vec![own, child];
        found.sort_unstable();
        expected.sort_unstable();
        if found != expected {
            return Err(format!(
                "the console is shared by {found:?}, not only by this helper and process {child}: nothing sent"
            ));
        }
        if own == 0 {
            return Err("this helper's process id is 0: nothing sent".to_owned());
        }
        // SAFETY: plain values; `own` is not 0, so only this helper's own
        // process group (itself, ignoring Ctrl+C, and `child`) gets it.
        if unsafe { GenerateConsoleCtrlEvent(CTRL_C_EVENT, own) } == 0 {
            return Err(format!("cannot send Ctrl+C: {}", last()));
        }
        Ok(())
    }
}

/// Starting the program and sending it SIGINT elsewhere.
#[cfg(not(windows))]
mod platform {
    use std::process::{Child, Command};

    /// Starts `command`.
    pub(super) fn start(command: &mut Command) -> std::io::Result<Child> {
        command.spawn()
    }

    /// Sends SIGINT to `child`.
    pub(super) fn send(child: u32) -> Result<(), String> {
        let status = Command::new("kill")
            .args(["-INT", &child.to_string()])
            .status()
            .map_err(|error| error.to_string())?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("kill answered {status}"))
        }
    }
}
