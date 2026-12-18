use super::INSTALL_STT;
use super::INSTALLER_KEY;
use super::RUN_KEY;
use super::RUN_VALUE;
use super::Registry;
use super::StandIn;
use super::Value;
use super::installer_speech;
use super::launches_at_login;
use super::login_entry;
use super::set_launch_at_login;
use crate::settings::Speech;
use std::io;
use std::path::Path;
const PROGRAM: &str = r"C:\Program Files\Runvil\runvil-gateway.exe";

#[test]
fn c3_10_the_login_entry_is_the_contracts_key_value_and_command_line() {
    assert_eq!(RUN_KEY, r"Software\Microsoft\Windows\CurrentVersion\Run");
    assert_eq!(RUN_VALUE, "RunvilGateway");
    assert_eq!(
        login_entry(Path::new(PROGRAM)),
        r#""C:\Program Files\Runvil\runvil-gateway.exe" --login"#
    );
}

#[test]
fn c3_10_ticking_writes_the_entry_and_unticking_removes_it() {
    let registry = StandIn::default();
    assert!(!launches_at_login(&registry));
    set_launch_at_login(&registry, Path::new(PROGRAM), true).unwrap();
    assert!(launches_at_login(&registry));
    assert_eq!(
        registry.get(RUN_KEY, RUN_VALUE).unwrap(),
        Some(Value::Text(login_entry(Path::new(PROGRAM))))
    );
    // Ticking again writes the same entry.
    set_launch_at_login(&registry, Path::new(PROGRAM), true).unwrap();
    assert_eq!(registry.len(), 1);
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
    assert!(!launches_at_login(&registry));
    assert_eq!(registry.get(RUN_KEY, RUN_VALUE).unwrap(), None);
    assert_eq!(registry.len(), 0);
    // Unticking with no entry is fine.
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
}

#[test]
fn c3_10_the_tick_reads_the_entry_from_the_registry_only() {
    let registry = StandIn::default();
    // An entry written by someone else (an older Gateway, by hand) counts.
    registry
        .set_text(RUN_KEY, RUN_VALUE, r#""D:\old\runvil-gateway.exe" --login"#)
        .unwrap();
    assert!(launches_at_login(&registry));
    // Unticking removes it by its name, as the uninstaller does.
    set_launch_at_login(&registry, Path::new(PROGRAM), false).unwrap();
    assert!(!launches_at_login(&registry));
    // Another program's entry is not the Gateway's.
    registry.set_text(RUN_KEY, "SomethingElse", "x").unwrap();
    assert!(!launches_at_login(&registry));
}

/// A registry that cannot be read or written.
struct Broken;

impl Registry for Broken {
    fn get(&self, _: &str, _: &str) -> io::Result<Option<Value>> {
        Err(io::Error::other("access denied"))
    }
    fn set_text(&self, _: &str, _: &str, _: &str) -> io::Result<()> {
        Err(io::Error::other("access denied"))
    }
    fn remove(&self, _: &str, _: &str) -> io::Result<()> {
        Err(io::Error::other("access denied"))
    }
}

#[test]
fn c3_10_c3_11_a_registry_that_cannot_be_read_counts_as_no_entry() {
    assert!(!launches_at_login(&Broken));
    assert!(set_launch_at_login(&Broken, Path::new(PROGRAM), true).is_err());
    assert!(set_launch_at_login(&Broken, Path::new(PROGRAM), false).is_err());
    assert_eq!(installer_speech(&Broken), Speech::Included);
}

#[cfg(not(windows))]
#[test]
fn c3_10_an_unavailable_registry_reads_no_entry_and_refuses_writes() {
    let registry = super::Unavailable;
    assert_eq!(registry.get(RUN_KEY, RUN_VALUE).unwrap(), None);
    assert!(!launches_at_login(&registry));
    assert!(registry.set_text(RUN_KEY, RUN_VALUE, "x").is_err());
    assert!(registry.remove(RUN_KEY, RUN_VALUE).is_err());
    assert!(set_launch_at_login(&registry, Path::new(PROGRAM), true).is_err());
    assert!(set_launch_at_login(&registry, Path::new(PROGRAM), false).is_err());
    assert_eq!(installer_speech(&registry), Speech::Included);
}

#[test]
fn c3_11_the_installers_speech_choice_is_read_from_its_value() {
    assert_eq!(INSTALLER_KEY, r"Software\Runvil\Runvil");
    assert_eq!(INSTALL_STT, "InstallSTT");
    let registry = StandIn::default();
    // Absent: speech is included (and runs outside the installer).
    assert_eq!(installer_speech(&registry), Speech::Included);
    registry.set(INSTALLER_KEY, INSTALL_STT, Value::Number(0));
    assert_eq!(installer_speech(&registry), Speech::Declined);
    // Only DWORD 0 declines.
    for other in [Value::Number(1), Value::Text("0".to_owned()), Value::Other] {
        registry.set(INSTALLER_KEY, INSTALL_STT, other.clone());
        assert_eq!(installer_speech(&registry), Speech::Included, "{other:?}");
    }
}

#[cfg(target_os = "linux")]
mod xdg {
    use super::super::Registry;
    use super::super::Value;
    use super::super::linux::{
        XdgAutostart, autostart_path, desktop_entry_path, exec_line, home_dir,
        settings_desktop_entry,
    };
    use super::super::{
        RUN_KEY, RUN_VALUE, installer_speech, launches_at_login, set_launch_at_login,
    };
    use crate::llama::scratch::Scratch;
    use crate::settings::Speech;
    use std::ffi::OsString;
    use std::fs;
    use std::path::Path;

    #[test]
    fn c3_10_xdg_entry_uses_xdg_config_home_when_absolute_and_home_config_otherwise() {
        let folder = Scratch::new("c3_10_xdg_path");
        let home = folder.join("home");
        let config_home = folder.join("xdg-config");
        let absolute: &dyn Fn(&str) -> Option<OsString> =
            &|name| (name == "XDG_CONFIG_HOME").then(|| config_home.clone().into_os_string());
        let expected = config_home.join("autostart").join("runvil-gateway.desktop");
        assert_eq!(desktop_entry_path(&home, absolute), expected);
        assert_eq!(XdgAutostart::from_home(&home, absolute).path(), expected);

        let unset: &dyn Fn(&str) -> Option<OsString> = &|_| None;
        let empty: &dyn Fn(&str) -> Option<OsString> =
            &|name| (name == "XDG_CONFIG_HOME").then(OsString::new);
        let relative: &dyn Fn(&str) -> Option<OsString> =
            &|name| (name == "XDG_CONFIG_HOME").then(|| OsString::from("relative/config"));
        for var in [unset, empty, relative] {
            let expected = home
                .join(".config")
                .join("autostart")
                .join("runvil-gateway.desktop");
            assert_eq!(desktop_entry_path(&home, var), expected);
            assert_eq!(XdgAutostart::from_home(&home, var).path(), expected);
        }
    }

    #[test]
    fn c3_10_xdg_ticking_writes_the_desktop_entry_and_unticking_removes_it() {
        let folder = Scratch::new("c3_10_xdg_toggle");
        // The autostart folder does not exist yet.
        let path = folder.join("config/autostart/runvil-gateway.desktop");
        let program = folder.join("Program Files/runvil-gateway");
        let registry = XdgAutostart::at(path.clone());
        assert!(!launches_at_login(&registry));

        set_launch_at_login(&registry, &program, true).unwrap();
        assert!(path.is_file());
        let exec = exec_line(&program).unwrap();
        let expected = format!(
            "[Desktop Entry]\nType=Application\nName=Runvil Gateway\nExec={exec}\nHidden=false\n"
        );
        let text = fs::read_to_string(&path).unwrap();
        assert_eq!(text, expected);
        assert!(launches_at_login(&registry));
        assert_eq!(
            registry.get(RUN_KEY, RUN_VALUE).unwrap(),
            Some(Value::Text(exec))
        );

        // Ticking again keeps the same single entry.
        set_launch_at_login(&registry, &program, true).unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), expected);

        set_launch_at_login(&registry, &program, false).unwrap();
        assert!(!path.exists());
        assert!(!launches_at_login(&registry));
        // Unticking with no entry is fine.
        set_launch_at_login(&registry, &program, false).unwrap();
    }

    #[test]
    fn c3_10_xdg_exec_quotes_and_escapes_special_characters() {
        let program = Path::new(r#"/home/me/My Program/a"b`c$d\e%f"#);
        assert_eq!(
            exec_line(program).unwrap(),
            r#""/home/me/My Program/a\\"b\\`c\\$d\\\\e%%f" --login"#
        );
        assert_eq!(
            exec_line(Path::new("/opt/runvil/runvil-gateway")).unwrap(),
            r#""/opt/runvil/runvil-gateway" --login"#
        );
    }

    #[test]
    fn c3_10_xdg_exec_rejects_control_characters_and_non_utf8_paths() {
        for bad in [
            "/tmp/a\nb",
            "/tmp/a\rb",
            "/tmp/a\tb",
            "/tmp/a\0b",
            "/tmp/a\x1fb",
            "/tmp/a\x7fb",
        ] {
            let error = exec_line(Path::new(bad)).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
        }
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            use std::path::PathBuf;
            let bad = PathBuf::from(OsString::from_vec(b"/tmp/bad\xffname".to_vec()));
            let error = exec_line(&bad).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn c3_10_xdg_relative_or_empty_home_is_ignored_and_never_used() {
        use std::path::PathBuf;

        let with_home = |home: Option<OsString>| {
            move |name: &str| {
                if name == "HOME" { home.clone() } else { None }
            }
        };
        let fallback = |home: Option<&str>| {
            let home = home.map(PathBuf::from);
            move || home.clone()
        };
        assert_eq!(
            home_dir(
                &with_home(Some(OsString::from("/home/me"))),
                &fallback(Some("/home/other")),
            ),
            Some(PathBuf::from("/home/me")),
            "an absolute HOME is used"
        );
        assert_eq!(
            home_dir(
                &with_home(Some(OsString::from("relative/home"))),
                &fallback(Some("/home/fallback")),
            ),
            Some(PathBuf::from("/home/fallback")),
            "a relative HOME falls back to an absolute home_dir"
        );
        assert_eq!(
            home_dir(
                &with_home(Some(OsString::new())),
                &fallback(Some("/home/fallback")),
            ),
            Some(PathBuf::from("/home/fallback")),
            "an empty HOME falls back to an absolute home_dir"
        );
        assert_eq!(
            home_dir(
                &with_home(Some(OsString::from("relative/home"))),
                &fallback(Some("also/relative")),
            ),
            None,
            "a relative home is never written relative to the process folder"
        );
        assert_eq!(home_dir(&with_home(None), &fallback(None)), None);
    }

    /// Applies the Desktop Entry specification's generic `string` unescaping.
    fn unescape_desktop_string(value: &str) -> String {
        let mut out = String::with_capacity(value.len());
        let mut chars = value.chars();
        while let Some(ch) = chars.next() {
            if ch != '\\' {
                out.push(ch);
                continue;
            }
            match chars.next() {
                Some('s') => out.push(' '),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some('r') => out.push('\r'),
                Some('\\') | None => out.push('\\'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
            }
        }
        out
    }

    /// Splits an `Exec` value into its argv with Desktop Entry word quoting.
    fn split_exec_argv(exec: &str) -> Vec<String> {
        let mut argv = Vec::new();
        let mut word = String::new();
        let mut in_word = false;
        let mut in_quotes = false;
        let mut chars = exec.chars().peekable();
        while let Some(ch) = chars.next() {
            match (in_quotes, ch) {
                (true, '"') => in_quotes = false,
                (true, '\\') => match chars.next() {
                    Some(escaped @ ('"' | '`' | '$' | '\\')) => word.push(escaped),
                    Some(other) => {
                        word.push('\\');
                        word.push(other);
                    }
                    None => word.push('\\'),
                },
                (true, '%') if chars.peek() == Some(&'%') => {
                    chars.next();
                    word.push('%');
                }
                (true, other) => word.push(other),
                (false, '"') => {
                    in_quotes = true;
                    in_word = true;
                }
                (false, ' ' | '\t') => {
                    if in_word {
                        argv.push(std::mem::take(&mut word));
                        in_word = false;
                    }
                }
                (false, '\\') => {
                    in_word = true;
                    if let Some(escaped) = chars.next() {
                        word.push(escaped);
                    }
                }
                (false, '%') if chars.peek() == Some(&'%') => {
                    chars.next();
                    in_word = true;
                    word.push('%');
                }
                (false, other) => {
                    in_word = true;
                    word.push(other);
                }
            }
        }
        if in_word {
            argv.push(word);
        }
        argv
    }

    #[test]
    fn c3_10_xdg_exec_round_trips_through_the_desktop_entry_unescaping() {
        for program in [
            "/opt/runvil/runvil-gateway",
            r#"/home/me/My Program/a"b`c$d\e%f"#,
            r#"/home/me/Many Special/a'b;c&d<e>f|g~h*i?j#k(l)m"o\p$q`r%n"#,
        ] {
            let exec = exec_line(Path::new(program)).unwrap();
            let unescaped = unescape_desktop_string(&exec);
            let argv = split_exec_argv(&unescaped);
            assert_eq!(argv, [program.to_owned(), "--login".to_owned()]);
        }
    }

    #[test]
    fn c3_10_xdg_generated_desktop_entries_pass_desktop_file_validate() {
        let validator = Path::new("/usr/bin/desktop-file-validate");
        if !validator.is_file() {
            return;
        }
        let folder = Scratch::new("c3_10_xdg_validate");
        let programs = [
            Path::new("/opt/runvil/runvil-gateway"),
            Path::new(r#"/home/me/My Program/a"b`c$d\e%f"#),
            Path::new(r#"/home/me/Many Special/a'b;c&d<e>f|g~h*i?j#k(l)m"o\p$q`r%n"#),
        ];
        for (index, program) in programs.iter().enumerate() {
            let path = folder.join(format!("entry-{index}.desktop"));
            let registry = XdgAutostart::at(path.clone());
            set_launch_at_login(&registry, program, true).unwrap();
            let output = std::process::Command::new(validator)
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{} failed for {}:\nstdout: {}\nstderr: {}",
                validator.display(),
                program.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }

    #[test]
    fn c3_10_xdg_hidden_or_incomplete_entries_count_as_absent() {
        let folder = Scratch::new("c3_10_xdg_hidden");
        let path = folder.join("runvil-gateway.desktop");
        let registry = XdgAutostart::at(path.clone());

        for disabled in [
            "[Desktop Entry]\nType=Application\nExec=\"x\" --login\nHidden=true\n",
            "[Desktop Entry]\nType=Link\nExec=\"x\" --login\nHidden=false\n",
            "[Desktop Entry]\nType=Application\nHidden=false\n",
            "[Desktop Entry]\nType=Application\nExec=\nHidden=false\n",
            "[Other]\nType=Application\nExec=\"x\" --login\nHidden=false\n",
        ] {
            fs::write(&path, disabled).unwrap();
            assert!(!launches_at_login(&registry), "{disabled:?}");
        }
        // The desktop entry with an application and Exec and no Hidden key
        // counts as enabled.
        fs::write(
            &path,
            "[Desktop Entry]\nType=Application\nExec=\"x\" --login\n",
        )
        .unwrap();
        assert!(launches_at_login(&registry));
        // The installer's speech choice is always included on Linux, whatever
        // the autostart entry says.
        assert_eq!(installer_speech(&registry), Speech::Included);
    }

    #[test]
    fn c3_10_xdg_config_home_works_without_home_and_missing_home_is_unavailable() {
        use std::path::PathBuf;

        let folder = Scratch::new("c3_10_xdg_config_home");
        let config_home = folder.join("xdg-config");
        let expected = config_home.join("autostart").join("runvil-gateway.desktop");
        let none = || None::<PathBuf>;

        let xdg_only = config_home.clone();
        let xdg_set = move |name: &str| {
            (name == "XDG_CONFIG_HOME").then(|| xdg_only.clone().into_os_string())
        };
        let no_fallback = || -> Option<PathBuf> {
            panic!("the home fallback must not be consulted when XDG_CONFIG_HOME is valid")
        };
        assert_eq!(
            autostart_path(&xdg_set, &no_fallback),
            Some(expected.clone())
        );

        let xdg_and_relative_home = config_home.clone();
        let relative_home = move |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(xdg_and_relative_home.clone().into_os_string()),
            "HOME" => Some(OsString::from("relative/home")),
            _ => None,
        };
        assert_eq!(
            autostart_path(&relative_home, &none),
            Some(expected),
            "a valid XDG_CONFIG_HOME works with a relative HOME"
        );

        let relative_xdg = |name: &str| match name {
            "XDG_CONFIG_HOME" => Some(OsString::from("relative/config")),
            _ => None,
        };
        let relative_only = |name: &str| (name == "HOME").then(|| OsString::from("relative/home"));
        let unset = |_: &str| None;
        for (var, why) in [
            (&unset as &dyn Fn(&str) -> Option<OsString>, "neither set"),
            (&relative_xdg, "relative XDG_CONFIG_HOME and no HOME"),
            (&relative_only, "relative HOME and no XDG_CONFIG_HOME"),
        ] {
            assert_eq!(autostart_path(var, &none), None, "{why}");
        }
    }

    /// Splits a generated `.desktop` entry into its `key=value` lines.
    fn desktop_entry_keys(entry: &str) -> std::collections::BTreeMap<&str, &str> {
        let mut lines = entry.lines();
        assert_eq!(lines.next(), Some("[Desktop Entry]"));
        let mut keys = std::collections::BTreeMap::new();
        for line in lines {
            assert!(!line.is_empty(), "unexpected blank line");
            let (key, value) = line.split_once('=').expect("key=value line");
            assert!(keys.insert(key, value).is_none(), "duplicate key {key}");
        }
        keys
    }

    #[test]
    fn c3_11_settings_desktop_entry_has_the_contracts_keys_and_escaped_absolute_paths() {
        let entry = settings_desktop_entry(Path::new("/opt/runvil/runvil-gateway")).unwrap();
        let keys = desktop_entry_keys(&entry);
        for (key, value) in [
            ("Type", "Application"),
            ("Name", "Runvil Gateway Settings"),
            ("Exec", r#""/opt/runvil/runvil-gateway" --browser"#),
            ("Icon", "/opt/runvil/runvil-gateway.png"),
            ("Categories", "Utility;Development;"),
            ("Terminal", "false"),
        ] {
            assert_eq!(keys.get(key).copied(), Some(value), "{key}");
        }
        assert_eq!(keys.len(), 6, "unexpected keys: {keys:?}");
        let argv = split_exec_argv(&unescape_desktop_string(keys["Exec"]));
        assert_eq!(argv, ["/opt/runvil/runvil-gateway", "--browser"]);
        assert_eq!(
            unescape_desktop_string(keys["Icon"]),
            "/opt/runvil/runvil-gateway.png"
        );
    }

    #[test]
    fn c3_11_settings_desktop_entry_quotes_the_program_and_escapes_its_sibling_icon() {
        let program = Path::new(r#"/home/me/My Program/a"b`c$d\e%f/runvil-gateway"#);
        let entry = settings_desktop_entry(program).unwrap();
        let keys = desktop_entry_keys(&entry);
        assert_eq!(
            keys["Exec"],
            r#""/home/me/My Program/a\\"b\\`c\\$d\\\\e%%f/runvil-gateway" --browser"#
        );
        assert_eq!(
            keys["Icon"],
            r#"/home/me/My Program/a"b`c$d\\e%f/runvil-gateway.png"#
        );
        let argv = split_exec_argv(&unescape_desktop_string(keys["Exec"]));
        assert_eq!(argv, [program.to_str().unwrap(), "--browser"]);
        assert_eq!(
            unescape_desktop_string(keys["Icon"]),
            r#"/home/me/My Program/a"b`c$d\e%f/runvil-gateway.png"#
        );
    }

    #[test]
    fn c3_11_settings_desktop_entry_rejects_relative_and_unsafe_paths() {
        for bad in [
            "runvil-gateway",
            "./runvil-gateway",
            "/tmp/a\nb",
            "/tmp/a\rb",
            "/tmp/a\tb",
            "/tmp/a\0b",
            "/tmp/a\x1fb",
            "/tmp/a\x7fb",
        ] {
            let error = settings_desktop_entry(Path::new(bad)).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bad:?}");
        }
        #[cfg(unix)]
        {
            use std::ffi::OsString;
            use std::os::unix::ffi::OsStringExt as _;
            use std::path::PathBuf;
            let bad = PathBuf::from(OsString::from_vec(
                b"/tmp/bad\xffname/runvil-gateway".to_vec(),
            ));
            let error = settings_desktop_entry(&bad).unwrap_err();
            assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
        }
    }

    #[test]
    fn c3_11_settings_desktop_entries_pass_desktop_file_validate() {
        let validator = Path::new("/usr/bin/desktop-file-validate");
        if !validator.is_file() {
            return;
        }
        let folder = Scratch::new("c3_11_settings_validate");
        let programs = [
            Path::new("/opt/runvil/runvil-gateway"),
            Path::new(r#"/home/me/My Program/a"b`c$d\e%f/runvil-gateway"#),
            Path::new(
                r#"/home/me/Many Special/a'b;c&d<e>f|g~h*i?j#k(l)m"o\p$q`r%n/runvil-gateway"#,
            ),
        ];
        for (index, program) in programs.iter().enumerate() {
            let entry = settings_desktop_entry(program).unwrap();
            let path = folder.join(format!("settings-{index}.desktop"));
            fs::write(&path, entry).unwrap();
            let output = std::process::Command::new(validator)
                .arg(&path)
                .output()
                .unwrap();
            assert!(
                output.status.success(),
                "{} failed for {}:\nstdout: {}\nstderr: {}",
                validator.display(),
                program.display(),
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    }
}
