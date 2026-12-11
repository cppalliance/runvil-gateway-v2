//! Starting programs that must outlive the Gateway: Workshop from the
//! tray (C-3.9) and the browser that opens the Settings page (C-3.5, C-3.6,
//! C-8.3).
//!
//! Every model server ends with the Gateway through its job object
//! (S-1.22, [`crate::llama::job`]), and so would any other program it
//! starts. These are started as Workshop starts the Gateway (C-3.2): with
//! no console, in a new process group, with standard input and output sent
//! to null, and outside the job (the job allows breaking away). Where a job
//! the Gateway was itself started in forbids that, the program is started
//! inside it, with a warning.
//!
//! The browser is reached through Windows' own `rundll32.exe`, from the
//! System32 folder Windows names, as `rundll32.exe
//! url.dll,FileProtocolHandler <url>`: it hands the URL, whole, to the
//! program Windows has for `http` addresses (the default browser), as a
//! clicked web link is opened. `rundll32.exe` is started outside the job,
//! so the browser it starts is outside it too and stays open whatever
//! happens to the Gateway. (Explorer, used before, is not made to take a
//! URL: on 2026-11-21 it showed a folder instead.) Only release builds
//! open it ([`super::hand_off`]).

use std::ffi::OsStr;
use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::Child;
use std::process::Command;
use std::process::Stdio;
/// Starts `program` with no arguments, detached from the Gateway.
pub(crate) fn start(program: &Path) -> Result<(), String> {
    spawn(program, &[])
}

/// Opens `url` in the default browser, detached from the Gateway.
#[cfg_attr(
    debug_assertions,
    expect(dead_code, reason = "test builds record the URL instead (R-41)")
)]
pub(crate) fn open_url(url: &str) -> Result<(), String> {
    let (program, args) = browser(url)?;
    let args: Vec<&OsStr> = args.iter().map(OsString::as_os_str).collect();
    spawn(&program, &args)
}

/// The program, and its arguments, that open `url` in the default
/// browser: what [`open_url`] starts, and what test builds record. Only an
/// `http://` URL that stays one argument as written (no space, quote or
/// other character a command line would split or change) is opened; the
/// reason given never holds the URL, which holds the key.
pub(crate) fn browser(url: &str) -> Result<(PathBuf, Vec<OsString>), String> {
    if !one_web_address(url) {
        return Err("the address is not a plain http:// address".to_owned());
    }
    #[cfg(windows)]
    {
        let rundll32 = system_folder()?.join("rundll32.exe");
        let handler = OsString::from("url.dll,FileProtocolHandler");
        Ok((rundll32, vec![handler, OsString::from(url)]))
    }
    #[cfg(not(windows))]
    {
        Err("opening a browser is built only for Windows".to_owned())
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
fn system_folder() -> Result<PathBuf, String> {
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
            return Err(format!(
                "cannot find the System32 folder: {}",
                io::Error::last_os_error()
            ));
        }
        if written < buffer.len() {
            // It fitted: `written` units, without the ending null.
            buffer.truncate(written);
            return Ok(OsString::from_wide(&buffer).into());
        }
        // Too small: `written` is the size needed, the ending null included.
        buffer.resize(written, 0);
    }
    Err("cannot find the System32 folder: its name keeps growing".to_owned())
}

/// Starts `program` with `args`, detached; on failure, why. The program is
/// left to run: dropping its handle neither waits for it nor ends it.
fn spawn(program: &Path, args: &[&OsStr]) -> Result<(), String> {
    spawn_child(program, args, None).map(drop)
}

/// Starts `program` with `args` and then `raw` (see [`command`]), detached
/// from the Gateway and outside its job, as the browser is: the file
/// manager (S-19.32) stays open whatever happens to the Gateway.
#[cfg_attr(
    debug_assertions,
    expect(dead_code, reason = "test builds record the command instead (R-41)")
)]
pub(crate) fn start_with(program: &Path, args: &[&OsStr], raw: Option<&str>) -> Result<(), String> {
    spawn_child(program, args, raw).map(drop)
}
/// [`spawn`], giving the started program.
fn spawn_child(program: &Path, args: &[&OsStr], raw: Option<&str>) -> Result<Child, String> {
    match command(program, args, raw, true).spawn() {
        Ok(child) => Ok(child),
        Err(error) if refused_breakaway(&error) => {
            tracing::warn!(
                "{} cannot be started outside the job the Gateway was started in; it may end with the Gateway",
                program.display()
            );
            command(program, args, raw, false)
                .spawn()
                .map_err(|error| error.to_string())
        }
        Err(error) => Err(error.to_string()),
    }
}

/// The command for `program` with `args`: detached, and outside the job
/// when `breakaway`; `raw`, when given, is written last on Windows' command
/// line exactly as it is (elsewhere it is one more argument).
fn command(program: &Path, args: &[&OsStr], raw: Option<&str>, breakaway: bool) -> Command {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(flags(breakaway));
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
/// `breakaway`, outside the job (C-3.2).
#[cfg(windows)]
fn flags(breakaway: bool) -> u32 {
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

#[cfg(all(test, windows))]
mod tests {
    use windows_sys::Win32::System::Threading::{
        CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
    };

    use super::{browser, flags, refused_breakaway, spawn_child, system_folder};

    #[test]
    fn c3_5_c8_3_rundll32_is_found_in_the_folder_windows_names() {
        let folder = system_folder().unwrap();
        assert!(folder.is_absolute(), "{}", folder.display());
        assert!(
            folder.join("rundll32.exe").is_file(),
            "{}",
            folder.display()
        );
    }

    #[test]
    fn c3_5_c8_3_only_a_plain_web_address_is_handed_on_whole() {
        let url = "http://127.0.0.1:4321/auth?key=a%26b%25c-._~";
        let (program, args) = browser(url).unwrap();
        assert_eq!(program, system_folder().unwrap().join("rundll32.exe"));
        assert_eq!(args, ["url.dll,FileProtocolHandler", url]);
        for refused in [
            "C:\\Windows\\System32\\calc.exe",
            "file:///C:/",
            "http://127.0.0.1:1/auth?key=a b",
            "http://127.0.0.1:1/auth?key=a\"b",
            "http://127.0.0.1:1/auth?key=a\tb",
            "http://127.0.0.1:1/auth?key=\u{e9}",
            "",
        ] {
            let error = browser(refused).unwrap_err();
            assert!(!error.contains("key="), "{error}");
        }
    }

    #[test]
    fn c3_9_c3_2_programs_start_as_workshop_starts_the_gateway() {
        let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
        assert_eq!(flags(true), detached | CREATE_BREAKAWAY_FROM_JOB);
        assert_eq!(flags(false), detached);
        assert!(refused_breakaway(&std::io::Error::from_raw_os_error(5)));
        assert!(!refused_breakaway(&std::io::Error::from_raw_os_error(2)));
    }

    #[test]
    fn c3_9_s1_22_a_detached_program_is_outside_the_gateways_job() {
        // A model server makes the job and puts the Gateway in it first.
        let mut tied = crate::llama::job::spawn_tied(&mut ping()).unwrap();
        assert_eq!(crate::llama::job::in_job(&tied), Ok(true));
        let root = std::env::var_os("SystemRoot").unwrap();
        let program = std::path::Path::new(&root)
            .join("System32")
            .join("PING.EXE");
        let args = ["-n", "30", "127.0.0.1"].map(std::ffi::OsStr::new);
        let mut detached = spawn_child(&program, &args, None).unwrap();
        assert_eq!(crate::llama::job::in_job(&detached), Ok(false));
        for child in [&mut tied, &mut detached] {
            child.kill().unwrap();
            child.wait().unwrap();
        }
    }

    fn ping() -> std::process::Command {
        let mut command = std::process::Command::new("ping");
        command
            .args(["-n", "30", "127.0.0.1"])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null());
        command
    }
}
