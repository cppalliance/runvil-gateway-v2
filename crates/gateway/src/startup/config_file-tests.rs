use super::Candidates;
use super::How;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
fn candidates() -> Candidates {
    Candidates {
        command_line: None,
        variable: Some(OsString::from("var.toml")),
        program_dir: Some(PathBuf::from("exe")),
        working_dir: Some(PathBuf::from("cwd")),
        default: PathBuf::from("home/.runvil/gateway.toml"),
    }
}

#[test]
fn c12_1_the_first_existing_file_is_used_in_the_contracts_order() {
    let all = |_: &Path| true;
    let chosen = candidates().choose(all);
    assert_eq!(
        (chosen.path, chosen.how),
        (Path::new("cwd").join("var.toml"), How::Variable)
    );
    let not_var = |path: &Path| !path.ends_with("var.toml");
    let chosen = candidates().choose(not_var);
    assert_eq!(chosen.path, Path::new("exe").join("gateway.toml"));
    assert_eq!(chosen.how, How::BesideProgram);
    let only_cwd = |path: &Path| path == Path::new("cwd").join("gateway.toml");
    let chosen = candidates().choose(only_cwd);
    assert_eq!(chosen.path, Path::new("cwd").join("gateway.toml"));
    assert_eq!(chosen.how, How::WorkingFolder);
    let chosen = candidates().choose(|_| false);
    assert_eq!(chosen.path, PathBuf::from("home/.runvil/gateway.toml"));
    assert_eq!(chosen.how, How::StateFolder);
}

#[test]
fn c12_1_config_on_the_command_line_wins_even_when_missing() {
    let mut given = candidates();
    given.command_line = Some(PathBuf::from("mine.toml"));
    let chosen = given.choose(|_| false);
    assert_eq!(
        (chosen.path, chosen.how),
        (Path::new("cwd").join("mine.toml"), How::CommandLine)
    );
}

#[test]
#[cfg(windows)]
fn s2_18_c12_1_a_relative_config_is_read_from_the_working_folder_then_judged() {
    let never = |path: &Path| panic!("{} was looked at", path.display());
    let mut given = candidates();
    given.working_dir = Some(PathBuf::from(r"\\server\share\work"));
    given.command_line = Some(PathBuf::from(r"sub\gateway.toml"));
    let chosen = given.choose(never);
    let expected = PathBuf::from(r"\\server\share\work\sub\gateway.toml");
    assert_eq!((&chosen.path, chosen.how), (&expected, How::CommandLine));
    assert_eq!(
        crate::settings::settings_file_place(&chosen.path)
            .unwrap_err()
            .to_string(),
        crate::settings::network_path_problem("the settings file", &expected)
    );
    // The variable too: resolved, then used unlooked at.
    given.command_line = None;
    given.variable = Some(OsString::from("gateway.toml"));
    let chosen = given.choose(never);
    assert_eq!(
        (chosen.path, chosen.how),
        (
            PathBuf::from(r"\\server\share\work\gateway.toml"),
            How::Variable
        )
    );
    // An absolute one is kept as given.
    given.command_line = Some(PathBuf::from(r"C:\settings\gateway.toml"));
    assert_eq!(
        given.choose(never).path,
        PathBuf::from(r"C:\settings\gateway.toml")
    );
}

#[test]
fn c12_1_an_empty_variable_counts_as_not_set() {
    let mut given = candidates();
    given.variable = Some(OsString::new());
    let chosen = given.choose(|path: &Path| path.as_os_str().is_empty());
    assert_eq!(chosen.how, How::StateFolder);
}

#[test]
#[cfg(windows)]
fn s2_18_c12_1_no_place_on_another_computer_is_looked_at_when_choosing() {
    use std::sync::{Arc, Mutex};

    use crate::library::browse::{Fake, REMOTE, StandIn};
    let mut fake = Fake::here();
    fake.drives.push((
        'Z',
        Some(r"\Device\LanmanRedirector\;Z:0001\server\share".to_owned()),
        REMOTE,
        PathBuf::from(r"Z:\"),
    ));
    let no_device = fake.no_device_letter();
    let _stand_in = StandIn::put(Arc::new(fake));
    let asked = Mutex::new(Vec::new());
    let is_file = |path: &Path| {
        asked.lock().unwrap().push(path.to_path_buf());
        true
    };
    // The variable naming another computer is the file, unlooked at, so
    // the start stops with S-2.18's reason.
    for named in [r"\\server\share\gateway.toml", r"Z:\gateway.toml"] {
        let mut given = candidates();
        given.variable = Some(OsString::from(named));
        let chosen = given.choose(is_file);
        assert_eq!(
            (chosen.path, chosen.how),
            (PathBuf::from(named), How::Variable)
        );
    }
    // On a letter with no device now there is no file to use.
    let mut given = candidates();
    given.variable = Some(OsString::from(format!(r"{no_device}:\gateway.toml")));
    let chosen = given.choose(is_file);
    assert_eq!(chosen.how, How::BesideProgram);
    assert_eq!(
        chosen.passed_over,
        [PathBuf::from(format!(r"{no_device}:\gateway.toml"))]
    );
    // A variable inside another app's private folder is the file, unlooked
    // at, so the start stops with S-2.19's reason.
    let private = std::env::temp_dir().join(".unsloth").join("gateway.toml");
    let mut given = candidates();
    given.variable = Some(private.clone().into());
    let chosen = given.choose(is_file);
    assert_eq!((&chosen.path, chosen.how), (&private, How::Variable));
    // The program's folder and the working folder on another computer or
    // in a private folder are passed over, each named.
    let mut given = candidates();
    given.variable = None;
    given.program_dir = Some(PathBuf::from(r"\\server\share\app"));
    given.working_dir = Some(PathBuf::from(r"Z:\work"));
    let chosen = given.choose(is_file);
    assert_eq!(chosen.how, How::StateFolder);
    assert_eq!(
        chosen.passed_over,
        [
            PathBuf::from(r"\\server\share\app\gateway.toml"),
            PathBuf::from(r"Z:\work\gateway.toml")
        ]
    );
    given.program_dir = private.parent().map(Path::to_path_buf);
    given.working_dir = None;
    assert_eq!(given.choose(is_file).passed_over, [private]);
    assert_eq!(
        *asked.lock().unwrap(),
        [Path::new("exe").join("gateway.toml")]
    );
}

#[test]
#[cfg(windows)]
fn s2_18_the_settings_file_is_judged_before_anything_beside_it_is_read() {
    use crate::startup::StartError;
    use crate::startup::places::{HOME_VARIABLE, Places};
    use crate::startup::registry;
    let home = std::env::temp_dir().join(format!(
        "rgw-unit-config-file-device-{}",
        std::process::id()
    ));
    std::fs::create_dir(&home).unwrap();
    // A device path into the test's folder: refused from its text, so
    // neither it nor the `.env` and saved keys beside it are read.
    let device = PathBuf::from(format!(r"\??\{}", home.join("gateway.toml").display()));
    let places = Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone().into()))
        .unwrap()
        .with_settings_file(device.clone());
    let expected = crate::settings::network_path_problem("the settings file", &device);
    match super::read_settings(
        &places,
        &crate::log::Secrets::default(),
        &registry::StandIn::default(),
        1,
    ) {
        Err(StartError::Settings(error)) => assert_eq!(error.to_string(), expected),
        other => panic!("{:?}", other.map(|_| ())),
    }
    assert_eq!(
        super::places_without_serving(&places).unwrap_err(),
        expected
    );
    let left: Vec<_> = std::fs::read_dir(&home).unwrap().collect();
    assert!(left.is_empty(), "{left:?}");
    std::fs::remove_dir_all(&home).unwrap();
    assert!(!home.exists());
}

#[test]
fn s2_18_s2_19_each_place_passed_over_gets_one_log_line_naming_it() {
    let places = [
        PathBuf::from("far").join("gateway.toml"),
        PathBuf::from("Z:"),
    ];
    let lines = super::passed_over_lines(&places);
    let reason = "a place on another computer, a device, a drive with no device now or another app's private folder is never looked at";
    assert_eq!(
        lines,
        [
            format!(
                "did not look for a settings file at {}: {reason}",
                places[0].display()
            ),
            format!("did not look for a settings file at Z:: {reason}"),
        ]
    );
}
