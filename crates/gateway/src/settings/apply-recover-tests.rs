use super::Flow;
use super::Point;
use super::Recovered;
use super::at_start;
use super::test_home::BASE;
use super::test_home::Home;
use super::test_home::base;
use crate::settings::store::HF_TOKEN;
use std::fs;
#[test]
fn s2_9_recover_finishes_when_the_file_matches_next() {
    let home = Home::new("finish", BASE);
    home.stage(&base(2));
    let staged = fs::read_to_string(home.next()).unwrap();
    // As a stop just after step b leaves it, `.previous` included.
    fs::write(&home.settings_file, &staged).unwrap();
    fs::write(home.store.previous_file(), "").unwrap();
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Finished
    );
    assert_eq!(home.text(), staged);
    assert!(!home.next().exists() && !home.store.previous_file().exists());
    drop(home.scratch);
}

#[test]
fn s2_9_recover_undoes_when_it_does_not() {
    let home = Home::new("undo", BASE);
    home.store.save(HF_TOKEN, "hf_before_the_apply").unwrap();
    let before = fs::read(home.store.file()).unwrap();
    let mut config = base(2);
    config["hf"] = serde_json::json!({"token": "hf_typed_in_the_edit"});
    home.stage(&config);
    // As a stop just after step a leaves it: the staged store in place,
    // the old one kept as `.previous`.
    let staged_store = fs::read_to_string(home.store.next_file()).unwrap();
    let entries = staged_store.split_once('\n').unwrap().1;
    fs::write(home.store.previous_file(), &before).unwrap();
    fs::write(home.store.file(), entries).unwrap();
    assert_eq!(
        home.store.read().value(HF_TOKEN),
        Some("hf_typed_in_the_edit")
    );
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Undone
    );
    assert_eq!(fs::read(home.store.file()).unwrap(), before);
    assert_eq!(home.text(), BASE);
    assert!(home.next().exists() && home.store.next_file().exists());
    assert!(!home.store.previous_file().exists());
    drop(home.scratch);
}

#[test]
fn s2_9_a_lone_previous_is_deleted() {
    let home = Home::new("lone", BASE);
    home.store.save(HF_TOKEN, "hf_kept_as_it_is").unwrap();
    let store = fs::read(home.store.file()).unwrap();
    fs::write(home.store.previous_file(), "stale").unwrap();
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Cleaned
    );
    assert!(!home.store.previous_file().exists());
    assert_eq!(fs::read(home.store.file()).unwrap(), store);
    assert_eq!(home.text(), BASE);
    drop(home.scratch);
}

#[test]
fn s2_7_s2_9_a_staged_edit_with_no_apply_is_left_as_it_is() {
    let home = Home::new("left", BASE);
    home.stage(&base(2));
    let before = home.files();
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

/// A home with an edit staged (`max_loaded_models` 2 when `value`, and a
/// typed token), its apply stopped before `point`.
fn stopped_before(test: &str, value: bool, point: Point) -> Home {
    let home = Home::new(test, BASE);
    home.store.save(HF_TOKEN, "hf_saved_before").unwrap();
    let mut config = base(if value { 2 } else { 1 });
    config["hf"] = serde_json::json!({"token": "hf_typed_in_the_edit"});
    home.stage(&config);
    let stop = |at: Point| if at == point { Flow::Stop } else { Flow::Go };
    home.apply_with(&stop).unwrap_err();
    home
}

#[test]
fn s2_9_recover_changes_nothing_when_a_file_it_needs_cannot_be_read() {
    // The staged keys, after step a.
    let home = stopped_before("keys-after-a", true, Point::Settings);
    fs::write(home.store.next_file(), "not = [toml").unwrap();
    let before = home.files();
    assert!(before.previous);
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert_eq!(home.files(), before);
    drop(home.scratch);
    // `gateway.toml`, after step b.
    let home = stopped_before("settings-after-b", true, Point::StagedFile);
    fs::remove_file(&home.settings_file).unwrap();
    fs::create_dir(&home.settings_file).unwrap();
    let before = home.files();
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert_eq!(home.files(), before);
    assert!(home.store.previous_file().exists());
    fs::remove_dir(&home.settings_file).unwrap();
    drop(home.scratch);
    // An edit of keys only, its staged keys unreadable, during step a.
    let home = stopped_before("keys-only", false, Point::Store);
    fs::write(home.store.next_file(), "not = [toml").unwrap();
    let before = home.files();
    assert_eq!(before.settings, before.next);
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

#[test]
fn s2_9_a_stop_while_staging_never_finishes_an_unapplied_key_only_edit() {
    use crate::settings::stage::files::{StagePoint, write_stopping};
    let home = Home::new("stop-while-staging", BASE);
    let mut config = base(1);
    config["hf"] = serde_json::json!({"token": "hf_key_only_edit_0001"});
    home.stage(&config);
    let staged = fs::read_to_string(home.next()).unwrap();
    assert_eq!(
        staged,
        home.text(),
        "a key-only edit leaves the file as it is"
    );
    // Staging another edit stops once its keys file is written.
    let newer = [home.store.seal(HF_TOKEN, "hf_newer_edit_key_02").unwrap()];
    let stopped = write_stopping(
        &home.settings_file,
        &home.store,
        ("# newer\n", &staged),
        Some(&newer),
        (None, Some(StagePoint::Record)),
    );
    assert_eq!(stopped, Ok(None));
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert!(home.next().exists() && home.store.next_file().exists());
    drop(home.scratch);
}
