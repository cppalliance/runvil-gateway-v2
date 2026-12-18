#[cfg(windows)]
use super::{
    browser_command, detached_flags, in_job, refused_breakaway, spawn_detached_child, spawn_tied,
    system_folder_win32,
};
#[cfg(windows)]
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
};

#[cfg(windows)]
#[test]
fn c3_5_c8_3_rundll32_is_found_in_the_folder_windows_names() {
    let folder = system_folder_win32().unwrap();
    assert!(folder.is_absolute(), "{}", folder.display());
    assert!(
        folder.join("rundll32.exe").is_file(),
        "{}",
        folder.display()
    );
}

#[cfg(windows)]
#[test]
fn c3_5_c8_3_only_a_plain_web_address_is_handed_on_whole() {
    let url = "http://127.0.0.1:4321/auth?key=a%26b%25c-._~";
    let (program, args) = browser_command(url).unwrap();
    assert_eq!(program, system_folder_win32().unwrap().join("rundll32.exe"));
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
        let error = browser_command(refused).unwrap_err().to_string();
        assert!(!error.contains("key="), "{error}");
    }
}

#[cfg(windows)]
#[test]
fn c3_9_c3_2_programs_start_as_workshop_starts_the_gateway() {
    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    assert_eq!(detached_flags(true), detached | CREATE_BREAKAWAY_FROM_JOB);
    assert_eq!(detached_flags(false), detached);
    assert!(refused_breakaway(&std::io::Error::from_raw_os_error(5)));
    assert!(!refused_breakaway(&std::io::Error::from_raw_os_error(2)));
}

#[cfg(windows)]
#[test]
fn c3_9_s1_22_a_detached_program_is_outside_the_gateways_job() {
    // A model server makes the job and puts the Gateway in it first.
    let mut tied = spawn_tied(&mut ping()).unwrap();
    assert!(in_job(&tied).unwrap());
    let root = std::env::var_os("SystemRoot").unwrap();
    let program = std::path::Path::new(&root)
        .join("System32")
        .join("PING.EXE");
    let args = ["-n", "30", "127.0.0.1"].map(std::ffi::OsStr::new);
    let mut detached = spawn_detached_child(&program, &args, None).unwrap();
    assert!(!in_job(&detached).unwrap());
    for child in [&mut tied, &mut detached] {
        child.kill().unwrap();
        child.wait().unwrap();
    }
}

#[cfg(windows)]
fn ping() -> std::process::Command {
    let mut command = std::process::Command::new("ping");
    command
        .args(["-n", "30", "127.0.0.1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    command
}

#[cfg(unix)]
#[test]
fn c3_9_s1_22_a_fast_exiting_detached_child_is_reaped_automatically() {
    use std::time::{Duration, Instant};

    let args = ["-c", "exit 0"].map(std::ffi::OsStr::new);
    let child = super::spawn_detached_child(std::path::Path::new("sh"), &args, None).unwrap();
    let pid = child.id();
    super::release_detached(child).unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !matches!(
        super::linux::unreaped_state(pid),
        super::linux::UnreapedState::ReapedOrUnknown
    ) {
        assert!(
            Instant::now() < deadline,
            "detached child {pid} is still an unreaped zombie"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[test]
fn c3_9_s1_22_failed_reaper_thread_stops_and_reaps_the_detached_child() {
    use crate::error::PlatformError;
    use std::time::{Duration, Instant};

    // A still-running child is stopped and reaped when thread creation fails.
    let sleep_args = ["30"].map(std::ffi::OsStr::new);
    let running =
        super::spawn_detached_child(std::path::Path::new("sleep"), &sleep_args, None).unwrap();
    let running_pid = running.id();
    let err = super::release_detached_with(running, |_| Err(std::io::Error::other("no threads")))
        .unwrap_err();
    assert!(matches!(err, PlatformError::DetachedSpawn(_)), "{err:?}");
    assert!(matches!(
        super::linux::unreaped_state(running_pid),
        super::linux::UnreapedState::ReapedOrUnknown
    ));

    // An already-exited zombie is also reaped cleanly when thread creation fails.
    let exit_args = ["-c", "exit 0"].map(std::ffi::OsStr::new);
    let exited = super::spawn_detached_child(std::path::Path::new("sh"), &exit_args, None).unwrap();
    let exited_pid = exited.id();
    let deadline = Instant::now() + Duration::from_secs(5);
    while super::linux::unreaped_state(exited_pid) != super::linux::UnreapedState::Exited {
        assert!(
            Instant::now() < deadline,
            "child {exited_pid} did not reach Exited state"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let err = super::release_detached_with(exited, |_| Err(std::io::Error::other("no threads")))
        .unwrap_err();
    assert!(matches!(err, PlatformError::DetachedSpawn(_)), "{err:?}");
    assert!(matches!(
        super::linux::unreaped_state(exited_pid),
        super::linux::UnreapedState::ReapedOrUnknown
    ));

    // A reaper closure dropped before receiving the child stops and reaps it too.
    let dropped =
        super::spawn_detached_child(std::path::Path::new("sleep"), &sleep_args, None).unwrap();
    let dropped_pid = dropped.id();
    let err = super::release_detached_with(dropped, |task| {
        drop(task);
        Ok(())
    })
    .unwrap_err();
    assert!(matches!(err, PlatformError::DetachedSpawn(_)), "{err:?}");
    assert!(matches!(
        super::linux::unreaped_state(dropped_pid),
        super::linux::UnreapedState::ReapedOrUnknown
    ));
}

#[cfg(unix)]
#[test]
fn c3_9_s1_22_a_unix_detached_program_has_its_own_process_group_and_null_stdio() {
    let args = ["30"].map(std::ffi::OsStr::new);
    let mut child =
        super::spawn_detached_child(std::path::Path::new("sleep"), &args, None).unwrap();
    let pid = child.id();
    assert_eq!(super::process_group(pid), Some(pid));
    let parent_pid = std::process::id();
    assert_ne!(
        super::process_group(pid),
        super::process_group(parent_pid),
        "the child must not share the Gateway's process group"
    );
    #[cfg(target_os = "linux")]
    for fd in 0..=2 {
        let target = std::fs::read_link(format!("/proc/{pid}/fd/{fd}")).unwrap();
        assert_eq!(target, std::path::Path::new("/dev/null"), "fd {fd}");
    }
    child.kill().unwrap();
    child.wait().unwrap();
}
