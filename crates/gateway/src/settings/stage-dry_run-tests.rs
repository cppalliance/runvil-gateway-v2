//! E-1.4: a dry run makes every check of the write and writes nothing.

use super::Asked;
use super::DryRun;
use super::Refusal;
use super::asked;
use super::dry_run;
use super::files;
use super::review::By;
use super::review::Kind;
use super::stage_as;
use crate::settings::apply::test_home::BASE;
use crate::settings::apply::test_home::Home;
use crate::settings::apply::test_home::TOKEN;
use crate::settings::apply::test_home::base;
use axum::http::Request;
use axum::http::StatusCode;
use serde_json::Value;
use serde_json::json;
fn body(config: &Value) -> Vec<u8> {
    serde_json::to_vec(&json!({"config": config})).unwrap()
}

/// A dry run of `config` for `caller`, with [`BASE`] running.
fn try_out(home: &Home, config: &Value, caller: &By) -> Result<DryRun, Refusal> {
    home.with_review(|review| {
        home.with_place(|place| dry_run(place, &body(config), caller, review))
    })
}

/// Each row's path, whether it waits for a restart and who staged it.
fn rows(run: &DryRun) -> Vec<(&str, bool, Option<Kind>)> {
    run.changes
        .iter()
        .map(|row| {
            assert!(!row.needs_secret, "{row:?}");
            let by = row.staged_by.as_ref().map(|by| by.kind);
            (row.path.as_str(), row.restart_required, by)
        })
        .collect()
}

#[test]
fn e1_4_a_dry_run_writes_nothing_and_answers_the_rows_after_it() {
    let home = Home::new("dry-nothing", BASE);
    let before = home.files();
    let mut config = base(2);
    config["stt"] = json!({"window_seconds": 20});
    let run = try_out(&home, &config, &By::kind(Kind::Page)).unwrap();
    assert_eq!(home.files(), before);
    assert!(!files::base_file(&home.settings_file).exists());
    assert_eq!(
        rows(&run),
        [
            ("local.max_loaded_models", false, Some(Kind::Page)),
            ("stt.window_seconds", true, Some(Kind::Page)),
        ]
    );
    assert!(run.restart_required);
    drop(home.scratch);
}

#[test]
fn e1_4_a_dry_run_with_a_typed_key_makes_no_key_file_and_shows_stars() {
    let home = Home::new("dry-key", BASE);
    let before = home.files();
    let key_file = home.settings_file.with_file_name("secret.key");
    let mut config = base(1);
    config["hf"] = json!({"token": TOKEN});
    let page = By::kind(Kind::Page);
    let run = try_out(&home, &config, &page).unwrap();
    assert_eq!(home.files(), before);
    assert!(!key_file.exists());
    let row = run
        .changes
        .iter()
        .find(|row| row.path == "hf.token")
        .unwrap();
    assert!(row.secret);
    assert_eq!((&row.running, &row.pending), (&Value::Null, &json!("***")));
    let shown = serde_json::to_string(&run.changes).unwrap();
    assert!(!shown.contains(TOKEN), "{shown}");
    // A damaged key file refuses the dry run as it refuses the write, and
    // stays as it is.
    std::fs::write(&key_file, "damaged").unwrap();
    assert!(matches!(
        try_out(&home, &config, &page),
        Err(Refusal::NotWritten(_))
    ));
    assert!(matches!(
        home.stage_by(&config, &page),
        Err(Refusal::NotWritten(_))
    ));
    assert_eq!(std::fs::read_to_string(&key_file).unwrap(), "damaged");
    drop(home.scratch);
}

#[test]
fn e1_4_a_dry_run_is_refused_exactly_as_the_real_write() {
    let home = Home::new("dry-refused", BASE);
    let page = By::kind(Kind::Page);
    let mut bad_value = base(1);
    bad_value["timeouts"] = json!({"load_stall_seconds": 0});
    let mut profile = base(1);
    profile["active_profile"] = json!("default");
    for config in [bad_value, profile] {
        let dry = try_out(&home, &config, &page).unwrap_err();
        assert!(matches!(dry, Refusal::Rejected(_)), "{dry:?}");
        assert_eq!(
            home.with_place(|place| stage_as(place, &body(&config), &page)),
            Err(dry)
        );
    }
    assert!(!home.next().exists());
    drop(home.scratch);
}

#[test]
fn e1_4_e1_15_a_dry_run_on_a_staged_edit_credits_each_row() {
    let home = Home::new("dry-staged", BASE);
    home.stage_by(&base(2), &By::kind(Kind::Page)).unwrap();
    let before = home.files();
    let record = std::fs::read(files::base_file(&home.settings_file)).unwrap();
    let mut config = base(2);
    config["stt"] = json!({"window_seconds": 20});
    let run = try_out(&home, &config, &By::kind(Kind::GatewayKey)).unwrap();
    assert_eq!(
        rows(&run),
        [
            ("local.max_loaded_models", false, Some(Kind::Page)),
            ("stt.window_seconds", true, Some(Kind::GatewayKey)),
        ]
    );
    assert_eq!(home.files(), before);
    assert_eq!(
        std::fs::read(files::base_file(&home.settings_file)).unwrap(),
        record
    );
    drop(home.scratch);
}

/// The request parts of `PUT uri`.
fn parts(uri: &str) -> axum::http::request::Parts {
    let request = Request::builder().method("PUT").uri(uri).body(()).unwrap();
    request.into_parts().0
}

#[test]
fn e1_4_e1_2_a_dry_run_needs_no_revision_but_names_one_sent() {
    assert_eq!(
        asked(&parts("/admin/config?dry_run=true")).unwrap(),
        Asked {
            dry_run: true,
            import: false,
            revision: None
        }
    );
    assert_eq!(
        asked(&parts("/admin/config?dry_run=true&revision=abc")).unwrap(),
        Asked {
            dry_run: true,
            import: false,
            revision: Some(vec!["abc".to_owned()])
        }
    );
    for uri in ["/admin/config", "/admin/config?dry_run=false"] {
        let error = asked(&parts(uri)).unwrap_err();
        assert_eq!(error.code(), "config_revision_required", "{uri}");
    }
    for uri in ["/admin/config?dry_run=yes", "/admin/config?dry_run"] {
        let error = asked(&parts(uri)).unwrap_err();
        assert_eq!(
            (error.status(), error.code()),
            (StatusCode::BAD_REQUEST, "malformed_request"),
            "{uri}"
        );
    }
}

#[test]
fn e1_21_import_is_true_or_false_and_still_needs_the_revision() {
    assert!(
        asked(&parts("/admin/config?import=true&dry_run=true"))
            .unwrap()
            .import
    );
    let error = asked(&parts("/admin/config?import=true")).unwrap_err();
    assert_eq!(error.code(), "config_revision_required");
    for uri in ["/admin/config?import=yes", "/admin/config?import"] {
        let error = asked(&parts(uri)).unwrap_err();
        assert_eq!(error.code(), "malformed_request", "{uri}");
    }
}
