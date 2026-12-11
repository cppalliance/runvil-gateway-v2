use super::Choice;
use super::Profile;
use super::Saved;
use super::Selection;
use super::SwitchError;
use super::choose;
use super::parse_saved;
use super::read_saved;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
fn defined(names: &[&str]) -> Vec<Profile> {
    names
        .iter()
        .map(|name| Profile {
            name: (*name).to_owned(),
            models: Vec::new(),
        })
        .collect()
}

const STATE: &str = "gateway.state.toml";

/// One test's folder (R-40).
struct Folder(Scratch);

impl Folder {
    fn new(test: &str) -> Self {
        Self(Scratch::new(&format!("profiles-{test}")))
    }

    fn state(&self) -> PathBuf {
        self.0.join(STATE)
    }

    fn files(&self) -> usize {
        fs::read_dir(self.0.path()).unwrap().count()
    }

    fn selection(&self, names: &[&str], running: Option<&str>) -> Selection {
        Selection::new(&defined(names), running.map(str::to_owned), self.state())
    }
}

#[test]
fn c12_2_the_saved_selection_is_read_from_active_profile() {
    assert_eq!(
        parse_saved("active_profile = \"work\"\n"),
        Saved::Named("work".to_owned())
    );
    for text in ["", "other = 1\n", "active_profile = 3\n", "[x\n"] {
        assert!(
            matches!(parse_saved(text), Saved::Unreadable(_)),
            "{text:?}"
        );
    }
    let folder = Folder::new("read");
    assert_eq!(read_saved(&folder.state()), Saved::Absent);
}

#[test]
fn c12_2_s1_2_runvil_profile_wins_then_the_saved_selection() {
    let profiles = defined(&["a", "b"]);
    let file = Path::new(STATE);
    let saved = || Saved::Named("b".to_owned());
    assert_eq!(
        choose(&profiles, None, Some("a"), saved(), file).unwrap(),
        Choice {
            profile: Some("a".to_owned()),
            warning: None
        }
    );
    // An empty variable counts as not set.
    assert_eq!(
        choose(&profiles, None, Some(""), saved(), file)
            .unwrap()
            .profile,
        Some("b".to_owned())
    );
    assert_eq!(
        choose(&profiles, None, None, saved(), file)
            .unwrap()
            .profile,
        Some("b".to_owned())
    );
    // An absent file means "no profile", quietly.
    assert_eq!(
        choose(&profiles, None, None, Saved::Absent, file).unwrap(),
        Choice {
            profile: None,
            warning: None
        }
    );
}

#[test]
fn s1_2_runvil_profile_naming_no_profile_stops_the_start() {
    let message = choose(
        &defined(&["a", "b"]),
        None,
        Some("c"),
        Saved::Absent,
        Path::new(STATE),
    )
    .unwrap_err();
    assert_eq!(
        message,
        "profile \"c\" (from RUNVIL_PROFILE) is not defined; defined profiles: a, b"
    );
    let message = choose(&[], None, Some("c"), Saved::Absent, Path::new(STATE)).unwrap_err();
    assert_eq!(
        message,
        "profile \"c\" (from RUNVIL_PROFILE) is not defined; defined profiles: none"
    );
}

#[test]
fn c12_2_a_saved_profile_that_no_longer_exists_warns_and_boots_with_none() {
    let chosen = choose(
        &defined(&["a"]),
        None,
        None,
        Saved::Named("gone".to_owned()),
        Path::new(STATE),
    )
    .unwrap();
    assert_eq!(chosen.profile, None);
    let warning = chosen.warning.unwrap();
    assert!(
        warning.contains("\"gone\", which is not defined"),
        "{warning}"
    );
    let chosen = choose(
        &defined(&["a"]),
        None,
        None,
        Saved::Unreadable("it is not TOML".to_owned()),
        Path::new(STATE),
    )
    .unwrap();
    assert_eq!(chosen.profile, None);
    assert!(chosen.warning.unwrap().contains("it is not TOML"));
}

#[test]
fn c7_3_c12_2_s2_33_a_switch_saves_the_name_whole_and_null_deletes_the_file() {
    let folder = Folder::new("save");
    let selection = folder.selection(&["a", "b \"quoted\""], Some("a"));
    let switched = selection.switch(Some("b \"quoted\"")).unwrap();
    assert_eq!(switched.profile.as_deref(), Some("b \"quoted\""));
    assert!(switched.restart_required);
    assert_eq!(
        read_saved(&folder.state()),
        Saved::Named("b \"quoted\"".to_owned())
    );
    // The temporary file is gone: it was renamed into place.
    assert_eq!(folder.files(), 1);
    let switched = selection.switch(Some("a")).unwrap();
    assert!(!switched.restart_required);
    assert_eq!(read_saved(&folder.state()), Saved::Named("a".to_owned()));
    let switched = selection.switch(None).unwrap();
    assert_eq!(switched.profile, None);
    assert!(switched.restart_required);
    assert_eq!(read_saved(&folder.state()), Saved::Absent);
    // Deleting a file that is not there is no failure.
    assert!(selection.switch(None).is_ok());
}

#[test]
fn c7_3_with_no_profile_running_a_switch_to_none_needs_no_restart() {
    let folder = Folder::new("none");
    let selection = folder.selection(&["a"], None);
    assert!(!selection.switch(None).unwrap().restart_required);
    assert!(selection.switch(Some("a")).unwrap().restart_required);
}

#[test]
fn c7_3_refusals_change_nothing() {
    let folder = Folder::new("refuse");
    fs::write(folder.state(), "active_profile = \"a\"\n").unwrap();
    let selection = folder.selection(&["a", "b"], Some("a"));
    for bad in ["", " a", "a ", ".", "..", "x/y", "x\\y"] {
        assert!(
            matches!(selection.switch(Some(bad)), Err(SwitchError::Malformed(_))),
            "{bad:?}"
        );
    }
    match selection.switch(Some("c")) {
        Err(SwitchError::Undefined(message)) => assert_eq!(
            message,
            "profile \"c\" is not defined; defined profiles: a, b"
        ),
        other => panic!("{other:?}"),
    }
    assert_eq!(
        fs::read_to_string(folder.state()).unwrap(),
        "active_profile = \"a\"\n"
    );
}

#[test]
fn c7_1_the_selection_keeps_the_names_in_the_files_order() {
    let folder = Folder::new("order");
    let selection = folder.selection(&["z", "a", "m"], Some("a"));
    assert_eq!(selection.names(), ["z", "a", "m"]);
    assert_eq!(selection.running(), Some("a"));
}

#[test]
fn c12_2_s1_2_profile_on_the_command_line_wins_over_the_variable() {
    let profiles = defined(&["a", "b"]);
    let file = Path::new(STATE);
    let chosen = choose(&profiles, Some("b"), Some("a"), Saved::Absent, file).unwrap();
    assert_eq!(chosen.profile.as_deref(), Some("b"));
    let message = choose(&profiles, Some("c"), Some("a"), Saved::Absent, file).unwrap_err();
    assert_eq!(
        message,
        "profile \"c\" (from --profile) is not defined; defined profiles: a, b"
    );
    // Someone typed it: an empty name is not a profile.
    assert!(choose(&profiles, Some(""), None, Saved::Absent, file).is_err());
}

#[test]
fn c7_3_c11_1_s1_2_names_in_messages_stay_on_one_line() {
    let folder = Folder::new("one-line");
    let selection = folder.selection(&["a\nb"], None);
    match selection.switch(Some("new\nline")) {
        Err(SwitchError::Undefined(message)) => {
            assert!(!message.contains(['\n', '\r']), "{message:?}");
            assert_eq!(
                message,
                r#"profile "new\u000Aline" is not defined; defined profiles: a\u000Ab"#
            );
        }
        other => panic!("{other:?}"),
    }
    let message = choose(
        &defined(&["a"]),
        Some("x\ry"),
        None,
        Saved::Absent,
        Path::new(STATE),
    )
    .unwrap_err();
    assert!(!message.contains(['\n', '\r']), "{message:?}");
}

#[test]
fn c7_3_a_selection_that_cannot_be_saved_is_a_write_error_and_changes_nothing() {
    let folder = Folder::new("blocked");
    // A folder where the file should be: neither renaming over it nor
    // deleting it as a file can work.
    fs::create_dir(folder.state()).unwrap();
    let selection = folder.selection(&["a"], None);
    for wanted in [Some("a"), None] {
        match selection.switch(wanted) {
            Err(SwitchError::Write(reason)) => {
                assert!(
                    reason.contains("cannot save the profile selection"),
                    "{reason}"
                );
            }
            other => panic!("{wanted:?}: {other:?}"),
        }
    }
    assert!(folder.state().is_dir());
    // The temporary file is gone.
    assert_eq!(folder.files(), 1);
}

#[test]
fn s10_24_the_allowlist_is_the_running_profiles_models_fixed_at_start() {
    let folder = Folder::new("allowlist");
    let profiles = vec![
        Profile {
            name: "a".to_owned(),
            models: vec!["x".to_owned(), "y".to_owned()],
        },
        Profile {
            name: "b".to_owned(),
            models: Vec::new(),
        },
    ];
    let selection = Selection::new(&profiles, Some("a".to_owned()), folder.state());
    assert_eq!(
        selection.allowlist(),
        Some(&["x".to_owned(), "y".to_owned()][..])
    );
    // An apply that changes the models waits for the next start (S-2.9).
    selection.set_defined(&profiles[1..]);
    assert_eq!(selection.allowlist().map(<[String]>::len), Some(2));
    // No profile: none.
    let none = Selection::new(&profiles, None, folder.state());
    assert_eq!(none.allowlist(), None);
    // An empty profile: an empty list, not none.
    let empty = Selection::new(&profiles, Some("b".to_owned()), folder.state());
    assert_eq!(empty.allowlist(), Some(&[][..]));
}
