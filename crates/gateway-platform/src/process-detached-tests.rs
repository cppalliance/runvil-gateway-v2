#![cfg(windows)]

use super::{
    browser_command, detached_flags, in_job, refused_breakaway, spawn_detached_child, spawn_tied,
    system_folder_win32,
};
use windows_sys::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, DETACHED_PROCESS,
};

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

#[test]
fn c3_9_c3_2_programs_start_as_workshop_starts_the_gateway() {
    let detached = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP;
    assert_eq!(detached_flags(true), detached | CREATE_BREAKAWAY_FROM_JOB);
    assert_eq!(detached_flags(false), detached);
    assert!(refused_breakaway(&std::io::Error::from_raw_os_error(5)));
    assert!(!refused_breakaway(&std::io::Error::from_raw_os_error(2)));
}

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

fn ping() -> std::process::Command {
    let mut command = std::process::Command::new("ping");
    command
        .args(["-n", "30", "127.0.0.1"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null());
    command
}
