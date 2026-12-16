use super::Start;
use super::asked;
use super::check;
use super::files;
use super::of;
use crate::llama::scratch::Scratch;
use crate::settings::apply::test_home::BASE;
use crate::settings::apply::test_home::Home;
use crate::settings::live::Live;
use crate::settings::routes::config_answer;
use crate::settings::stage::review::dirty_now;
use crate::settings::stage::review::pending_now;
use crate::settings::view::Staging;
use crate::settings::view::View;
use axum::http::Request;
use axum::http::StatusCode;
use gateway_secrets::SecretStore as Store;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
/// A temporary folder with a settings file and a store beside it.
struct Folder {
    scratch: Scratch,
    settings_file: PathBuf,
    store: Store,
}

fn folder(test: &str) -> Folder {
    let scratch = Scratch::new(&format!("revision-{test}"));
    let settings_file = scratch.join("gateway.toml");
    fs::write(&settings_file, "config-version = 0\n").unwrap();
    let store = Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("secret.key"),
    );
    Folder {
        scratch,
        settings_file,
        store,
    }
}

impl Folder {
    fn revision(&self, start: &Start) -> String {
        of(start, &files(&self.settings_file, Some(&self.store)))
    }
}

/// The request parts of `uri` with the headers `headers`.
fn parts(uri: &str, headers: &[(&str, &str)]) -> axum::http::request::Parts {
    let mut request = Request::builder().method("PUT").uri(uri);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    request.body(()).unwrap().into_parts().0
}

/// The status, code and envelope of `error`.
fn shown(error: &crate::http::error::ApiError) -> (StatusCode, &'static str, serde_json::Value) {
    (error.status(), error.code(), error.object())
}

#[test]
fn e1_1_the_revision_is_short_letters_and_digits() {
    let folder = folder("shape");
    let revision = folder.revision(&Start::for_tests("a"));
    assert!(!revision.is_empty() && revision.len() <= 64, "{revision}");
    assert!(
        revision
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-'),
        "{revision}"
    );
    // The same files give the same revision.
    assert_eq!(revision, folder.revision(&Start::for_tests("a")));
}

#[test]
fn e1_1_each_configuration_file_moves_the_revision() {
    let folder = folder("files");
    let start = Start::for_tests("a");
    let mut seen = vec![folder.revision(&start)];
    let next = |name: &str| folder.settings_file.with_file_name(name);
    for (path, text) in [
        (
            folder.settings_file.clone(),
            "config-version = 0\n# hand edit\n",
        ),
        (next("gateway.toml.next"), "config-version = 0\n"),
        (next("gateway.toml.next.base"), "[[edit]]\n"),
        (next("gateway.secrets.toml.next"), "version = 1\n"),
        (next("gateway.secrets.toml"), "version = 1\n"),
    ] {
        fs::write(&path, text).unwrap();
        let revision = folder.revision(&start);
        assert!(
            !seen.contains(&revision),
            "{} did not move the revision",
            path.display()
        );
        seen.push(revision);
    }
    // Deleting a staged file (a revert) moves it too.
    fs::remove_file(next("gateway.toml.next")).unwrap();
    assert!(!seen.contains(&folder.revision(&start)));
}

#[test]
fn e1_1_the_profile_selection_and_other_files_do_not_move_it() {
    let folder = folder("state");
    let start = Start::for_tests("a");
    let before = folder.revision(&start);
    fs::write(
        folder.scratch.join("gateway.state.toml"),
        "profile = \"a\"\n",
    )
    .unwrap();
    fs::write(folder.scratch.join("gateway.json"), "{}").unwrap();
    assert_eq!(before, folder.revision(&start));
}

#[test]
fn e1_1_every_start_gives_a_new_revision() {
    let folder = folder("start");
    assert_ne!(
        folder.revision(&Start::new()),
        folder.revision(&Start::new())
    );
}

#[test]
fn e1_1_with_no_store_the_settings_files_still_make_it() {
    let folder = folder("no-store");
    let start = Start::for_tests("a");
    let before = of(&start, &files(&folder.settings_file, None));
    fs::write(&folder.settings_file, "config-version = 0\n# edit\n").unwrap();
    assert_ne!(before, of(&start, &files(&folder.settings_file, None)));
}

#[test]
fn e1_2_if_match_with_or_without_quotes_and_the_query() {
    for (uri, headers) in [
        ("/admin/config", vec![("if-match", "\"abc-1\"")]),
        ("/admin/config", vec![("if-match", "abc-1")]),
        ("/admin/config?revision=abc-1", vec![]),
        (
            "/admin/config?revision=abc-1",
            vec![("if-match", "\"abc-1\"")],
        ),
    ] {
        assert_eq!(
            asked(&parts(uri, &headers), true).unwrap(),
            Some(vec!["abc-1".to_owned()]),
            "{uri} {headers:?}"
        );
    }
}

#[test]
fn e1_2_no_revision_is_428_when_one_is_needed() {
    for headers in [vec![], vec![("if-match", "*")]] {
        let error = asked(&parts("/admin/config", &headers), true).unwrap_err();
        let (status, code, object) = shown(&error);
        assert_eq!(status, StatusCode::PRECONDITION_REQUIRED);
        assert_eq!(code, "config_revision_required");
        assert_eq!(object["type"], "invalid_request_error");
        assert_eq!(
            object["message"],
            "Send the revision you read: If-Match: \"<revision>\" or ?revision=<revision>."
        );
        // A write that needs none (the revert) goes ahead.
        assert_eq!(
            asked(&parts("/admin/config", &headers), false).unwrap(),
            None
        );
    }
}

#[test]
fn e1_2_if_match_and_the_query_must_agree() {
    let error = asked(
        &parts("/admin/config?revision=one", &[("if-match", "\"two\"")]),
        false,
    )
    .unwrap_err();
    let (status, code, _) = shown(&error);
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(code, "malformed_request");
}

#[test]
fn e1_2_a_revision_that_is_not_current_is_412_naming_the_current_one() {
    let named = |tags: &[&str]| tags.iter().map(|tag| (*tag).to_owned()).collect::<Vec<_>>();
    assert!(check(Some(&named(&["now"])), "now").is_ok());
    assert!(check(None, "now").is_ok());
    let error = check(Some(&named(&["before"])), "now").unwrap_err();
    let (status, code, object) = shown(&error);
    assert_eq!(status, StatusCode::PRECONDITION_FAILED);
    assert_eq!(code, "config_revision_stale");
    assert_eq!(object["type"], "invalid_request_error");
    assert_eq!(object["revision"], "now");
    assert_eq!(
        object["message"],
        "The settings changed since you read them (now at revision now): read them again and redo the change."
    );
}

#[test]
fn e1_2_an_if_match_list_matches_when_any_strong_tag_does() {
    let list = parts("/admin/config", &[("if-match", "\"old\", \"abc-1\"")]);
    let named = asked(&list, true).unwrap();
    assert!(check(named.as_deref(), "abc-1").is_ok());
    assert!(check(named.as_deref(), "other").is_err());
    // A weak tag names a revision but never matches (strong comparison).
    let weak = parts("/admin/config", &[("if-match", "W/\"abc-1\"")]);
    let named = asked(&weak, true).unwrap();
    assert_eq!(
        check(named.as_deref(), "abc-1").unwrap_err().status(),
        StatusCode::PRECONDITION_FAILED
    );
    // The query agrees with a list holding it.
    let both = parts(
        "/admin/config?revision=abc-1",
        &[("if-match", "\"old\", \"abc-1\"")],
    );
    assert!(asked(&both, true).is_ok());
}

#[test]
fn e1_2_an_empty_revision_counts_as_none() {
    for (uri, headers) in [
        ("/admin/config", vec![("if-match", "\"\"")]),
        ("/admin/config?revision=", vec![]),
        ("/admin/config?revision=", vec![("if-match", "\"\"")]),
    ] {
        let error = asked(&parts(uri, &headers), true).unwrap_err();
        assert_eq!(
            error.code(),
            "config_revision_required",
            "{uri} {headers:?}"
        );
        assert_eq!(asked(&parts(uri, &headers), false).unwrap(), None);
    }
}

/// A view of a temporary home `test`, with staging set up.
fn view_of(home: &Home) -> View {
    let settings = crate::settings::parse(&home.settings_file, BASE).unwrap();
    View::new(&home.settings_file).with_staging(Staging {
        store: home.store.clone(),
        state_file: home.settings_file.with_file_name("gateway.state.toml"),
        places: home.places.clone(),
        live: Arc::new(Live::new(settings)),
        secrets: home.secrets.clone(),
        change_log: Arc::new(crate::settings::change_log::ChangeLog::new(
            home.places.config_log(),
        )),
    })
}

/// A hand edit of the settings file of `home`.
fn hand_edit(home: &Home) {
    let text = fs::read_to_string(&home.settings_file).unwrap();
    fs::write(&home.settings_file, format!("{text}# a hand edit\n")).unwrap();
}

/// Whether a write sent with `read` after the read would be refused
/// with 412 (E-1.2).
fn refused_after(view: &View, read: &str) -> bool {
    check(Some(&[read.to_owned()]), &view.revision())
        .is_err_and(|error| error.status() == StatusCode::PRECONDITION_FAILED)
}

#[test]
fn e1_2_a_hand_edit_during_get_config_makes_the_next_write_412() {
    let home = Home::new("race-config", BASE);
    let view = view_of(&home);
    let answer = config_answer(&view, &|| hand_edit(&home)).unwrap();
    assert!(refused_after(&view, &answer.revision));
}

#[test]
fn e1_2_a_hand_edit_during_the_review_makes_the_next_write_412() {
    let home = Home::new("race-pending", BASE);
    let view = view_of(&home);
    let staging = view.staging().unwrap().clone();
    let pending = pending_now(&view, &staging, None, &|| hand_edit(&home)).unwrap();
    assert!(refused_after(&view, &pending.revision));
}

#[test]
fn e1_2_a_hand_edit_during_the_dirty_check_makes_the_next_write_412() {
    let home = Home::new("race-dirty", BASE);
    let view = view_of(&home);
    let staging = view.staging().unwrap().clone();
    let dirty = dirty_now(&view, &staging, &|| hand_edit(&home)).unwrap();
    assert!(refused_after(&view, &dirty.revision));
}
