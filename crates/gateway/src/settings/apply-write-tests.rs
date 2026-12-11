use super::Flow;
use super::Point;
use super::Recovered;
use super::Refusal;
use super::at_start;
use super::test_home::BASE;
use super::test_home::Files;
use super::test_home::Home;
use super::test_home::TOKEN;
use super::test_home::base;
use super::with_own_key;
use crate::settings::store::HF_TOKEN;
use crate::settings::store::OWN_KEY;
use serde_json::json;
/// A home with a saved key before (the Gateway's own, when `own`), and an
/// edit staged that changes `max_loaded_models` when `value` and the
/// Hugging Face token when `key`.
fn staged(test: &str, own: bool, value: bool, key: bool) -> Home {
    let home = Home::new(test, BASE);
    if own {
        home.store
            .save(OWN_KEY, "own-key-made-at-start-0001")
            .unwrap();
    }
    let mut config = base(if value { 2 } else { 1 });
    if key {
        config["hf"] = json!({"token": TOKEN});
    }
    home.stage(&config);
    home
}

/// Stops at `point` (or nowhere), then starts again: the files are either
/// as before the apply, with the edit still staged, or as after it.
fn stop_then_start(test: &str, own: bool, value: bool, key: bool) {
    let points = Point::ALL.into_iter().map(Some).chain([None]);
    for (index, point) in points.enumerate() {
        let home = staged(&format!("{test}-{index}"), own, value, key);
        let before = home.files();
        let stop = |at: Point| {
            if Some(at) == point {
                Flow::Stop
            } else {
                Flow::Go
            }
        };
        let stopped = home.apply_with(&stop);
        // With no keys staged, step a's points never come.
        let reached = key || !matches!(point, Some(Point::Previous | Point::Store));
        assert_eq!(stopped.is_err(), point.is_some() && reached, "{point:?}");
        let recovered = at_start(&home.settings_file, &home.store);
        let after = home.files();
        // An edit of keys only leaves `gateway.toml` as it was, so once
        // step a is done, it is done.
        let written = !reached
            || matches!(
                point,
                None | Some(Point::StagedKeys | Point::StagedFile | Point::PreviousGone)
            )
            || (point == Some(Point::Settings) && !value);
        if written {
            assert_eq!(after.settings, before.next, "{point:?}");
            assert_eq!(
                (&after.next, &after.next_store),
                (&None, &None),
                "{point:?}"
            );
            assert!(!after.previous, "{point:?}");
            let token = home.store.read().value(HF_TOKEN).map(str::to_owned);
            assert_eq!(token.as_deref(), key.then_some(TOKEN), "{point:?}");
        } else {
            assert_eq!(after, before, "{point:?}: {recovered:?}");
        }
        if own {
            assert_eq!(
                home.store.read().value(OWN_KEY),
                Some("own-key-made-at-start-0001")
            );
        }
        drop(home.scratch);
    }
}

#[test]
fn s2_9_s2_33_a_stop_at_any_point_leaves_old_or_new_files_after_the_next_start() {
    stop_then_start("stop-keys", true, true, true);
    stop_then_start("stop-new-store", false, true, true);
    stop_then_start("stop-no-keys", true, true, false);
}

#[test]
fn s2_9_an_edit_of_keys_only_is_never_taken_for_a_finished_apply() {
    // `gateway.toml` is the same before and after such an edit, so only
    // the store tells whether step a happened.
    stop_then_start("stop-keys-only", true, false, true);
    let home = staged("keys-only-restart", true, false, true);
    let before = home.files();
    assert_eq!(before.next, before.settings);
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Nothing
    );
    assert_eq!(home.files(), before);
    drop(home.scratch);
}

#[test]
fn s2_9_recover_says_what_it_did_at_each_point() {
    let expected = [
        (Point::Previous, Recovered::Nothing),
        (Point::Store, Recovered::Undone),
        (Point::Settings, Recovered::Undone),
        (Point::StagedFile, Recovered::Finished),
        (Point::StagedKeys, Recovered::Cleaned),
        (Point::PreviousGone, Recovered::Cleaned),
    ];
    for (point, said) in expected {
        let home = staged(&format!("said-{point:?}"), true, true, true);
        let stop = |at: Point| if at == point { Flow::Stop } else { Flow::Go };
        home.apply_with(&stop).unwrap_err();
        assert_eq!(
            at_start(&home.settings_file, &home.store),
            said,
            "{point:?}"
        );
        drop(home.scratch);
    }
}

/// Makes the operation at `point` fail, and checks nothing changed (with
/// a store before when `own`).
fn fails_at(test: &str, point: Point, own: bool) {
    let home = staged(test, own, true, true);
    let before = home.files();
    let fail = |at: Point| if at == point { Flow::Fail } else { Flow::Go };
    match home.apply_with(&fail) {
        Err(Refusal::NotWritten(why)) => assert!(why.contains("a test failure"), "{why}"),
        other => panic!("{point:?}: {other:?}"),
    }
    assert_eq!(home.files(), before, "{point:?}");
    drop(home.scratch);
}

#[test]
fn s2_9_a_failure_in_step_a_puts_the_store_back() {
    fails_at("fail-previous", Point::Previous, true);
    fails_at("fail-store", Point::Store, true);
    fails_at("fail-store-none-before", Point::Store, false);
}

#[test]
fn s2_9_a_failure_in_step_b_puts_both_back() {
    fails_at("fail-settings", Point::Settings, true);
    // With no store before, none with keys is left after.
    fails_at("fail-settings-no-store", Point::Settings, false);
}

#[test]
fn s2_9_a_failure_in_step_c_is_finished_at_the_next_start() {
    let home = staged("fail-clean-up", true, true, true);
    let staged_text = home.files().next;
    let fail = |at: Point| {
        if at == Point::StagedFile {
            Flow::Fail
        } else {
            Flow::Go
        }
    };
    assert!(home.apply_with(&fail).unwrap().applied);
    let after: Files = home.files();
    assert_eq!(after.settings, staged_text);
    // The staged file stays whole, its keys with it (13.6 review).
    assert!(after.next.is_some() && after.next_store.is_some() && !after.previous);
    assert_eq!(
        at_start(&home.settings_file, &home.store),
        Recovered::Finished
    );
    assert_eq!(home.files().next, None);
    drop(home.scratch);
}

#[test]
fn s2_15_the_gateways_own_key_is_taken_from_the_store_as_it_is() {
    let home = Home::new("own-key", BASE);
    home.store.save(OWN_KEY, "older-own-key").unwrap();
    home.store.save(HF_TOKEN, "hf_token_kept").unwrap();
    let older = home.store.raw().unwrap();
    home.store.save(OWN_KEY, "newer-own-key").unwrap();
    let now = home.store.raw().unwrap();
    let merged = with_own_key(&older, &now);
    // The own key keeps its place in the staged store.
    let settings = |keys: &[crate::settings::store::Raw]| {
        keys.iter()
            .map(|raw| raw.setting().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(settings(&merged), [OWN_KEY, HF_TOKEN]);
    let own = now.iter().find(|raw| raw.setting() == OWN_KEY).unwrap();
    assert_eq!(merged[0].mark(), own.mark());
    // With no own key now, none is kept.
    let without = with_own_key(&older, &[]);
    assert_eq!(settings(&without), [HF_TOKEN]);
    drop(home.scratch);
}

#[test]
fn s2_9_a_staged_file_left_by_step_c_still_reads_whole() {
    let home = Home::new("left-by-step-c", BASE);
    let mut config = base(2);
    config["hf"] = json!({"token": TOKEN});
    home.stage(&config);
    let fail = |at: Point| {
        if at == Point::StagedFile {
            Flow::Fail
        } else {
            Flow::Go
        }
    };
    assert!(home.apply_with(&fail).unwrap().applied);
    assert!(home.next().exists());
    // Not left half: it reads whole (applying it again changes nothing).
    let edit = crate::settings::stage::files::staged_edit(&home.settings_file, &home.store);
    assert!(edit.is_ok(), "{edit:?}");
    drop(home.scratch);
}
