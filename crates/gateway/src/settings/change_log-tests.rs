//! E-1.19: the change log's file, its entries, the hand edits it notices
//! and `?limit=`.

use super::Action;
use super::Author;
use super::ChangeLog;
use super::Entry;
use super::KEPT;
use super::KeyFacts;
use super::limit;
use crate::llama::scratch::Scratch;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Change;
use crate::settings::stage::review::Kind;
use crate::settings::view::entries::Applies;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::path::PathBuf;
/// A home with a settings file and the change log beside it.
struct Home {
    _scratch: Scratch,
    settings_file: PathBuf,
    log: PathBuf,
}

impl Home {
    fn new(test: &str) -> Self {
        let scratch = Scratch::new(&format!("change-log-{test}"));
        let settings_file = scratch.join("gateway.toml");
        fs::write(&settings_file, "[server]\nbind = \"127.0.0.1:0\"\n").unwrap();
        let log = scratch.join("config-log.jsonl");
        Self {
            _scratch: scratch,
            settings_file,
            log,
        }
    }

    fn change_log(&self) -> ChangeLog {
        ChangeLog::new(self.log.clone())
    }

    /// Adds an entry for `action` by the Gateway's own key at `revision`.
    fn add(&self, log: &ChangeLog, action: Action, revision: &str, changes: &[Change]) {
        log.add(
            &self.settings_file,
            &Entry {
                action,
                by: Author::of(&By::kind(Kind::GatewayKey)),
                revision: revision.to_owned(),
                changes,
                key: None,
            },
        );
    }

    fn lines(&self) -> Vec<String> {
        fs::read_to_string(&self.log)
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn hand_edit(&self) {
        let text = fs::read_to_string(&self.settings_file).unwrap();
        fs::write(&self.settings_file, format!("{text}# by hand\n")).unwrap();
    }
}

fn row() -> Change {
    Change::new(
        "local.max_loaded_models",
        (json!(1), json!(2)),
        Applies::Apply,
        false,
    )
}

#[test]
fn e1_19_each_entry_is_one_json_line_appended_and_read_newest_first() {
    let home = Home::new("lines");
    let log = home.change_log();
    home.add(&log, Action::Stage, "rev-1", &[row()]);
    home.add(&log, Action::Revert, "rev-2", &[]);
    let lines = home.lines();
    assert_eq!(lines.len(), 2);
    for line in &lines {
        let entry: Value = serde_json::from_str(line).unwrap();
        // The digest that notices hand edits is kept in the file.
        assert!(entry["file"].is_string(), "{line}");
    }
    let entries = log.read(100).unwrap();
    let actions: Vec<&Value> = entries.iter().map(|entry| &entry["action"]).collect();
    assert_eq!(actions, [&json!("revert"), &json!("stage")]);
    let stage = &entries[1];
    assert_eq!(
        stage["by"],
        json!({"kind": "gateway_key", "name": null, "via": "admin_api"})
    );
    assert_eq!(stage["revision"], "rev-1");
    assert_eq!(stage["changes"][0]["path"], "local.max_loaded_models");
    assert_eq!(stage["changes"][0]["pending"], 2);
    let at = stage["at"].as_str().unwrap();
    // RFC 3339, in UTC: 2026-11-23T10:00:00.123Z.
    let bytes = at.as_bytes();
    assert!(at.len() >= 20 && at.ends_with('Z'), "{at}");
    assert_eq!((bytes[4], bytes[7], bytes[10]), (b'-', b'-', b'T'), "{at}");
    // The answer shows only the spec's fields.
    let mut fields: Vec<&str> = stage
        .as_object()
        .unwrap()
        .keys()
        .map(String::as_str)
        .collect();
    fields.sort_unstable();
    assert_eq!(fields, ["action", "at", "by", "changes", "revision"]);
    assert_eq!(log.read(1).unwrap().len(), 1);
}

#[test]
fn e1_19_only_the_newest_1000_entries_are_kept() {
    let home = Home::new("kept");
    let old: Vec<String> = (0..KEPT)
        .map(|index| {
            json!({"at": "2026-01-01T00:00:00Z", "action": "stage", "by": null,
                "revision": format!("old-{index}"), "changes": [], "file": "x"})
            .to_string()
        })
        .collect();
    fs::write(&home.log, format!("{}\n", old.join("\n"))).unwrap();
    let log = home.change_log();
    home.add(&log, Action::Apply, "new-0", &[]);
    home.add(&log, Action::Apply, "new-1", &[]);
    let lines = home.lines();
    assert_eq!(lines.len(), KEPT);
    assert!(lines[0].contains("\"old-2\""), "{}", lines[0]);
    assert!(lines[KEPT - 1].contains("\"new-1\""));
    let entries = log.read(KEPT).unwrap();
    assert_eq!(entries.len(), KEPT);
    assert_eq!(entries[0]["revision"], "new-1");
}

#[test]
fn e1_19_a_hand_edit_is_noticed_once_as_file_changed() {
    let home = Home::new("hand-edit");
    let log = home.change_log();
    home.add(&log, Action::Apply, "rev-1", &[row()]);
    // Unchanged: nothing to log.
    assert!(!log.notice(&home.settings_file, &|| "rev-1".to_owned()));
    home.hand_edit();
    assert!(log.notice(&home.settings_file, &|| "rev-2".to_owned()));
    assert!(!log.notice(&home.settings_file, &|| "rev-2".to_owned()));
    let entries = log.read(100).unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[0]["action"], "file_changed");
    assert_eq!(
        entries[0]["by"],
        json!({"kind": "file", "name": null, "via": null})
    );
    assert_eq!(entries[0]["revision"], "rev-2");
    assert_eq!(entries[0]["changes"], json!([]));
}

#[test]
fn e1_19_a_hand_edit_is_noticed_across_a_restart() {
    let home = Home::new("restart");
    home.add(&home.change_log(), Action::Apply, "rev-1", &[]);
    home.hand_edit();
    // A new start reads the newest entry's digest from the file.
    let log = home.change_log();
    assert!(log.notice(&home.settings_file, &|| "rev-2".to_owned()));
    assert_eq!(home.lines().len(), 2);
}

#[test]
fn e1_19_with_no_entry_yet_there_is_nothing_to_compare() {
    let home = Home::new("empty");
    let log = home.change_log();
    home.hand_edit();
    assert!(!log.notice(&home.settings_file, &|| "rev".to_owned()));
    assert!(!home.log.exists());
    assert!(log.read(100).unwrap().is_empty());
}

#[test]
fn e1_19_a_damaged_line_is_skipped_and_the_next_entry_starts_its_own_line() {
    let home = Home::new("damaged");
    fs::write(&home.log, "not json\n{\"cut\": ").unwrap();
    let log = home.change_log();
    home.add(&log, Action::Stage, "rev-1", &[]);
    let entries = log.read(100).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["revision"], "rev-1");
    assert_eq!(home.lines().len(), 3);
}

#[test]
fn e1_19_a_log_that_cannot_be_written_only_warns_and_one_that_cannot_be_read_is_an_error() {
    let home = Home::new("unwritable");
    // A folder where the file should be: neither written nor read.
    fs::create_dir(&home.log).unwrap();
    let log = home.change_log();
    home.add(&log, Action::Stage, "rev-1", &[]);
    assert!(home.log.is_dir());
    assert!(log.read(100).is_err());
}

#[test]
fn e1_19_limit_is_1_to_1000_with_100_by_default() {
    assert_eq!(limit("").unwrap(), 100);
    assert_eq!(limit("other=1").unwrap(), 100);
    assert_eq!(limit("limit=1").unwrap(), 1);
    assert_eq!(limit("limit=1000").unwrap(), 1000);
    for wrong in ["limit=0", "limit=1001", "limit=x", "limit=", "limit=-1"] {
        let error = limit(wrong).unwrap_err();
        assert_eq!(error.code(), "malformed_request", "{wrong}");
    }
}

#[test]
fn e1_19_a_hand_edit_before_the_first_entry_is_noticed() {
    let home = Home::new("before-first");
    let log = home.change_log();
    // At start: the file is remembered, nothing is written.
    assert!(!log.notice(&home.settings_file, &|| "rev-0".to_owned()));
    assert!(!home.log.exists());
    home.hand_edit();
    assert!(log.notice(&home.settings_file, &|| "rev-1".to_owned()));
    let entries = log.read(100).unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["action"], "file_changed");
}

#[test]
fn e1_19_a_hand_edit_whose_entry_cannot_be_written_is_tried_once() {
    let home = Home::new("unwritable-once");
    // A log in a folder that does not exist: read as empty, never written.
    let log = ChangeLog::new(home.log.with_file_name("missing").join("config-log.jsonl"));
    assert!(!log.notice(&home.settings_file, &|| "rev-0".to_owned()));
    home.hand_edit();
    assert!(log.notice(&home.settings_file, &|| "rev-1".to_owned()));
    // The next check (a dirty poll) neither tries again nor warns again.
    assert!(!log.notice(&home.settings_file, &|| "rev-1".to_owned()));
}

#[test]
fn e1_19_a_settings_file_briefly_unreadable_is_no_hand_edit() {
    let home = Home::new("unreadable");
    let log = home.change_log();
    home.add(&log, Action::Apply, "rev-1", &[]);
    let text = fs::read_to_string(&home.settings_file).unwrap();
    fs::remove_file(&home.settings_file).unwrap();
    // A folder in its place: it cannot be read.
    fs::create_dir(&home.settings_file).unwrap();
    assert!(!log.notice(&home.settings_file, &|| "rev-2".to_owned()));
    fs::remove_dir(&home.settings_file).unwrap();
    fs::write(&home.settings_file, text).unwrap();
    assert!(!log.notice(&home.settings_file, &|| "rev-1".to_owned()));
    assert_eq!(home.lines().len(), 1);
}

#[test]
fn e1_19_the_file_is_kept_under_its_size_cap_and_read_within_it() {
    let home = Home::new("cap");
    let cap = 4096;
    let log = ChangeLog::with_cap(home.log.clone(), cap);
    for index in 0..40 {
        home.add(&log, Action::Stage, &format!("rev-{index}"), &[row()]);
    }
    let size = fs::metadata(&home.log).unwrap().len();
    assert!(size <= cap as u64, "{size}");
    let entries = log.read(KEPT).unwrap();
    assert!(entries.len() < 40);
    assert_eq!(entries[0]["revision"], "rev-39");
    // A file grown past the cap by hand: only its newest whole lines are
    // read.
    let line = |index: usize| {
        json!({"action": "stage", "revision": format!("old-{index}"), "file": "x"}).to_string()
    };
    let big: Vec<String> = (0..200).map(line).collect();
    fs::write(&home.log, format!("{}\n", big.join("\n"))).unwrap();
    assert!(fs::metadata(&home.log).unwrap().len() > cap as u64);
    let entries = log.read(KEPT).unwrap();
    assert!(!entries.is_empty() && entries.len() < 200);
    assert_eq!(entries[0]["revision"], "old-199");
    home.add(&log, Action::Apply, "new", &[]);
    assert!(fs::metadata(&home.log).unwrap().len() <= cap as u64);
    assert_eq!(log.read(1).unwrap()[0]["revision"], "new");
}

#[test]
fn e1_19_a_named_key_made_or_revoked_is_an_entry_naming_the_key() {
    let home = Home::new("key-actions");
    let log = home.change_log();
    // Read once: the file as it is now is what the log knows.
    assert!(!log.notice(&home.settings_file, &|| "rev-0".to_owned()));
    let mut extensions = axum::http::Extensions::new();
    let id = gateway_secrets::KeyId::parse("0123456789abcdef").unwrap();
    let scope = gateway_secrets::Scope::Admin;
    extensions.insert(crate::http::registry::Credential::NamedKey(id, scope));
    extensions.insert(crate::http::key::KeyName("helper".to_owned()));
    for action in [Action::ApiKeyCreate, Action::ApiKeyRevoke] {
        log.add_key(&Entry {
            action,
            by: Author::of(&By::of(&extensions)),
            revision: "rev-0".to_owned(),
            changes: &[],
            key: Some(KeyFacts {
                id: "3f9a0c2e7b1d4a65".to_owned(),
                name: "script".to_owned(),
                scope: "read",
            }),
        });
    }
    let entries = log.read(10).unwrap();
    assert_eq!(entries.len(), 2);
    for (entry, action) in entries.iter().zip(["api_key_revoke", "api_key_create"]) {
        assert_eq!(entry["action"], action);
        assert_eq!(entry["id"], "3f9a0c2e7b1d4a65");
        assert_eq!(entry["name"], "script");
        assert_eq!(entry["scope"], "read");
        assert_eq!(entry["changes"], json!([]));
        assert_eq!(
            entry["by"],
            json!({"kind": "named_key", "name": "helper", "via": "admin_api"})
        );
    }
    // It keeps no digest, so a hand edit made before it is still noticed.
    assert!(home.lines().iter().all(|line| !line.contains("\"file\"")));
    home.hand_edit();
    log.add_key(&Entry {
        action: Action::ApiKeyCreate,
        by: Author::of(&By::kind(Kind::Page)),
        revision: "rev-0".to_owned(),
        changes: &[],
        key: Some(KeyFacts {
            id: "b07d55e1a9c3f218".to_owned(),
            name: "x".to_owned(),
            scope: "stage",
        }),
    });
    assert!(log.notice(&home.settings_file, &|| "rev-1".to_owned()));
    assert_eq!(log.read(1).unwrap()[0]["action"], "file_changed");
}
