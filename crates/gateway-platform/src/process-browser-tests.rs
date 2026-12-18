use super::browser_command;
#[cfg(unix)]
use std::ffi::OsString;
#[cfg(unix)]
use std::path::PathBuf;

#[test]
fn c3_5_c8_3_each_system_opens_a_plain_web_address_with_its_own_browser_command() {
    let url = "http://127.0.0.1:4321/auth?key=a%26b%25c-._~";
    let (program, args) = browser_command(url).unwrap();
    #[cfg(windows)]
    {
        assert_eq!(
            program,
            super::system_folder_win32().unwrap().join("rundll32.exe")
        );
        assert_eq!(args, ["url.dll,FileProtocolHandler", url]);
    }
    #[cfg(target_os = "macos")]
    {
        assert_eq!(program, PathBuf::from("/usr/bin/open"));
        assert_eq!(args, [OsString::from(url)]);
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        assert!(program.is_absolute(), "{}", program.display());
        let trusted = [
            PathBuf::from("/usr/bin/xdg-open"),
            PathBuf::from("/bin/xdg-open"),
            PathBuf::from("/run/current-system/sw/bin/xdg-open"),
        ];
        assert!(trusted.contains(&program), "{}", program.display());
        assert_eq!(args, [OsString::from(url)]);
    }
    for refused in [
        "file:///tmp/",
        "https://example.com/",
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

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn c3_5_c8_3_xdg_open_resolves_only_existing_files_in_order() {
    use super::first_existing;
    use crate::scratch::Scratch;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    let scratch = Scratch::new("browser_program");
    let missing = scratch.join("missing");
    let nonexecutable = scratch.join("nonexecutable");
    let second = scratch.join("second");
    let first = scratch.join("first");
    let folder = scratch.join("folder");
    fs::create_dir(&folder).unwrap();
    fs::write(&nonexecutable, b"").unwrap();
    fs::write(&second, b"").unwrap();
    fs::write(&first, b"").unwrap();
    let chmod = |path: &Path, mode: u32| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    chmod(&folder, 0o755);
    chmod(&nonexecutable, 0o644);
    chmod(&second, 0o755);
    chmod(&first, 0o755);

    let paths = [
        missing.as_path(),
        nonexecutable.as_path(),
        second.as_path(),
        first.as_path(),
    ];
    assert_eq!(first_existing(&paths), Some(second.clone()));
    assert_eq!(
        first_existing(&[nonexecutable.as_path()]),
        None,
        "a file without an execute bit is not xdg-open"
    );
    assert_eq!(
        first_existing(&[missing.as_path(), folder.as_path()]),
        None,
        "a folder is not xdg-open"
    );
    assert_eq!(first_existing(&[Path::new("/nonexistent/xdg-open")]), None);
}

#[cfg(all(unix, not(target_os = "macos")))]
#[test]
fn c3_5_c8_3_xdg_open_candidates_must_not_be_group_or_world_writable() {
    use super::is_executable_file;
    use crate::scratch::Scratch;
    use std::fs;
    use std::os::unix::fs::PermissionsExt as _;
    use std::path::Path;

    let scratch = Scratch::new("browser_modes");
    let make = |name: &str, mode: u32| {
        let path = scratch.join(name);
        fs::write(&path, b"").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).unwrap();
        path
    };
    let executable = make("executable", 0o755);
    let group_writable = make("group-writable", 0o775);
    let world_writable = make("world-writable", 0o777);
    let not_executable = make("not-executable", 0o644);
    assert!(is_executable_file(Path::new(&executable)));
    assert!(!is_executable_file(Path::new(&group_writable)));
    assert!(!is_executable_file(Path::new(&world_writable)));
    assert!(!is_executable_file(Path::new(&not_executable)));
}
