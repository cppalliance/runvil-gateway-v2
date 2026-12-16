use super::super::fake_slots::Fake;
use super::super::fake_slots::Reply;
use super::super::fake_slots::lists;
use super::Fingerprint;
use super::Kept;
use super::Saves;
use super::Slot;
use super::remove_leftovers;
use super::save;
use crate::llama::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::Duration;
const KEY: &str = "slot-key";
const ANSWER: Duration = Duration::from_millis(300);
const MAX: u64 = 1_000_000;

/// Files in `folder`, sorted.
fn files(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn quiet() -> bool {
    true
}

fn ids(slots: &[Slot]) -> Vec<u32> {
    slots.iter().map(|slot| slot.id).collect()
}

const TWO: (u16, &str) = (200, r#"[{"id":0},{"id":1}]"#);
const SAVED: Reply = Reply::Answer(200, r#"{"n_saved":1}"#);

#[test]
fn s1_1_s10_18_leftover_resume_files_are_removed_at_start_up() {
    let scratch = Scratch::new("saves-leftovers");
    let folder = scratch.join("llama-slots");
    fs::create_dir(&folder).unwrap();
    for name in [
        "resume-1a2b3c4d-slot0.bin",
        "resume-x.bin",
        "keep.txt",
        "resume-x.txt",
    ] {
        fs::write(folder.join(name), b"x").unwrap();
    }
    fs::create_dir(folder.join("resume-folder.bin")).unwrap();
    assert_eq!(remove_leftovers(&folder), 2);
    assert_eq!(
        files(&folder),
        ["keep.txt", "resume-folder.bin", "resume-x.txt"]
    );
    assert_eq!(remove_leftovers(&scratch.join("missing")), 0);
}

#[tokio::test]
async fn s10_18_a_save_asks_each_slot_the_model_server_lists_with_its_key() {
    let scratch = Scratch::new("saves-lists");
    let fake = lists(scratch.path().to_path_buf(), TWO, |_| SAVED);
    let slots = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, MAX)).await;
    assert_eq!(ids(&slots), [0, 1]);
    let seen = fake.seen();
    assert_eq!(seen[0].path, "/slots");
    assert_eq!(seen[1].path, "/slots/0?action=save");
    assert_eq!(seen[2].path, "/slots/1?action=save");
    assert!(
        seen.iter()
            .all(|s| s.headers.contains("authorization: bearer slot-key"))
    );
    for (seen, slot) in seen[1..].iter().zip(&slots) {
        let body: serde_json::Value = serde_json::from_str(&seen.body).unwrap();
        let name = body["filename"].as_str().unwrap();
        assert_eq!(name, slot.file);
        let hex = name
            .strip_prefix("resume-")
            .and_then(|rest| rest.split('-').next())
            .unwrap();
        assert!(
            hex.len() == 8 && hex.bytes().all(|b| b.is_ascii_hexdigit()),
            "{name}"
        );
        assert!(name.ends_with(&format!("-slot{}.bin", slot.id)));
    }
    assert_eq!(files(scratch.path()).len(), 2);
}

#[tokio::test]
async fn s10_18_slots_that_cannot_be_listed_are_saved_as_slot_0() {
    for listing in [(500, "no"), (200, "not json"), (200, r#"{"id":3}"#)] {
        let scratch = Scratch::new("saves-unlisted");
        let fake = lists(scratch.path().to_path_buf(), listing, |_| SAVED);
        let slots = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, MAX)).await;
        assert_eq!(ids(&slots), [0], "{listing:?}");
        assert_eq!(fake.paths(), ["/slots", "/slots/0?action=save"]);
    }
}

#[tokio::test]
async fn s10_18_any_other_answer_deletes_that_slots_file_and_goes_on() {
    let scratch = Scratch::new("saves-other-answers");
    let listing = (200, r#"[{"id":0},{"id":1},{"id":2},{"id":3},{"id":4}]"#);
    let fake = lists(scratch.path().to_path_buf(), listing, |id| match id {
        0 => Reply::Answer(200, r#"{"n_saved":0}"#),
        1 => Reply::Answer(500, r#"{"n_saved":9}"#),
        2 => Reply::Answer(200, "[1]"),
        3 => Reply::Answer(200, "plain"),
        _ => Reply::Answer(200, r#"{"n_saved":9}"#),
    });
    let slots = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, MAX)).await;
    assert_eq!(ids(&slots), [4]);
    assert_eq!(files(scratch.path()), [slots[0].file.clone()]);
    assert_eq!(fake.paths().len(), 6, "every slot was asked");
}

#[tokio::test]
async fn s10_18_no_answer_deletes_that_slots_file_and_stops_saving() {
    for hang in [true, false] {
        let scratch = Scratch::new("saves-no-answer");
        let listing = (200, r#"[{"id":0},{"id":1},{"id":2}]"#);
        let fake = lists(scratch.path().to_path_buf(), listing, move |id| match id {
            0 => Reply::Answer(200, r#"{"n_saved":2}"#),
            _ if hang => Reply::Hang,
            _ => Reply::Close,
        });
        let slots = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, MAX)).await;
        assert_eq!(ids(&slots), [0], "hang {hang}");
        assert_eq!(files(scratch.path()), [slots[0].file.clone()]);
        assert!(!fake.paths().iter().any(|path| path.starts_with("/slots/2")));
    }
}

#[tokio::test]
async fn s10_18_a_total_over_the_limit_deletes_every_file_of_the_save() {
    let scratch = Scratch::new("saves-over-limit");
    let fake = lists(scratch.path().to_path_buf(), TWO, |_| SAVED);
    // Each file is 100 bytes: the second passes 150.
    let slots = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, 150)).await;
    assert!(slots.is_empty());
    assert!(files(scratch.path()).is_empty());
    let exact = save((fake.port, KEY), scratch.path(), &quiet, (ANSWER, 200)).await;
    assert_eq!(exact.len(), 2, "a total at the limit is kept");
}

#[tokio::test]
async fn s10_18_saving_stops_before_a_slot_once_the_model_was_used() {
    let scratch = Scratch::new("saves-used");
    let fake = lists(scratch.path().to_path_buf(), TWO, |_| SAVED);
    let asked = std::sync::atomic::AtomicU32::new(0);
    let quiet_once = || asked.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0;
    let slots = save((fake.port, KEY), scratch.path(), &quiet_once, (ANSWER, MAX)).await;
    assert_eq!(ids(&slots), [0]);
    assert!(!fake.paths().iter().any(|path| path.starts_with("/slots/1")));
}

/// A kept save of two slots in `folder`, its files made, with `stamp`'s
/// fingerprint for `model`.
fn kept(folder: &Path, model: &str, stamp: &Fingerprint) -> Kept {
    let slots: Vec<Slot> = (0..2)
        .map(|id| Slot {
            id,
            file: format!("resume-0000000{id}-slot{id}.bin"),
        })
        .collect();
    for slot in &slots {
        fs::write(folder.join(&slot.file), b"x").unwrap();
    }
    Kept {
        fingerprint: Fingerprint {
            model: model.to_owned(),
            ..stamp.clone()
        },
        folder: folder.to_path_buf(),
        slots,
    }
}

fn stamp(scratch: &Scratch, args: &[&str]) -> Fingerprint {
    let (file, program) = (scratch.join("m.gguf"), scratch.join("llama-server"));
    fs::write(&file, b"GGUF").unwrap();
    fs::write(&program, b"exe").unwrap();
    let args: Vec<OsString> = args.iter().map(OsString::from).collect();
    Fingerprint::of("m", &file, &program, &args)
}

#[tokio::test]
async fn s10_19_a_save_of_this_model_with_nothing_changed_is_restored_then_deleted() {
    let scratch = Scratch::new("saves-restore");
    let (slots, stamp) = (scratch.join("slots"), stamp(&scratch, &["-c", "9"]));
    fs::create_dir(&slots).unwrap();
    let saves = Saves::default();
    saves.keep(kept(&slots, "m", &stamp));
    let fake = Fake::new(|_| Reply::Answer(200, r#"{"n_restored":1}"#));
    saves.restore(&stamp, (fake.port, KEY), ANSWER, false).await;
    let seen = fake.seen();
    assert_eq!(
        seen.iter().map(|s| s.path.as_str()).collect::<Vec<_>>(),
        ["/slots/0?action=restore", "/slots/1?action=restore"]
    );
    assert!(seen[0].body.contains("resume-00000000-slot0.bin"));
    assert!(seen[0].headers.contains("authorization: bearer slot-key"));
    assert!(
        files(&slots).is_empty(),
        "restored or not, they are deleted"
    );
    assert!(!saves.is_kept());
}

#[tokio::test]
async fn s10_19_a_save_that_does_not_match_is_deleted_and_not_restored() {
    let scratch = Scratch::new("saves-mismatch");
    let slots = scratch.join("slots");
    fs::create_dir(&slots).unwrap();
    let stamp = stamp(&scratch, &["-c", "9"]);
    let other_model = Fingerprint {
        model: "other".to_owned(),
        ..stamp.clone()
    };
    let other_args = Fingerprint::of(
        "m",
        &scratch.join("m.gguf"),
        &scratch.join("llama-server"),
        &[OsString::from("-c"), OsString::from("10")],
    );
    for now in [other_model, other_args] {
        let saves = Saves::default();
        saves.keep(kept(&slots, "m", &stamp));
        let fake = Fake::new(|_| Reply::Answer(200, "{}"));
        saves.restore(&now, (fake.port, KEY), ANSWER, false).await;
        assert!(fake.seen().is_empty(), "{now:?}");
        assert!(files(&slots).is_empty());
        assert!(!saves.is_kept());
    }
}

#[tokio::test]
async fn s10_19_a_changed_model_file_or_program_is_not_restored() {
    let scratch = Scratch::new("saves-changed-file");
    let slots = scratch.join("slots");
    fs::create_dir(&slots).unwrap();
    for (path, text) in [
        ("m.gguf", "GGUF but longer"),
        ("llama-server", "a new program"),
    ] {
        let before = stamp(&scratch, &[]);
        let saves = Saves::default();
        saves.keep(kept(&slots, "m", &before));
        let changed = fs::File::options()
            .write(true)
            .truncate(true)
            .open(scratch.join(path))
            .unwrap();
        std::io::Write::write_all(&mut &changed, text.as_bytes()).unwrap();
        // A later modification time, whatever the clock's grain.
        changed
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(1000))
            .unwrap();
        drop(changed);
        let now = Fingerprint::of(
            "m",
            &scratch.join("m.gguf"),
            &scratch.join("llama-server"),
            &[],
        );
        let fake = Fake::new(|_| Reply::Answer(200, "{}"));
        saves.restore(&now, (fake.port, KEY), ANSWER, false).await;
        assert!(fake.seen().is_empty(), "{path}");
        assert!(files(&slots).is_empty());
    }
}

#[tokio::test]
async fn s10_19_a_failed_restore_is_only_logged_and_the_files_still_go() {
    let scratch = Scratch::new("saves-restore-fails");
    let (slots, stamp) = (scratch.join("slots"), stamp(&scratch, &[]));
    fs::create_dir(&slots).unwrap();
    let saves = Saves::default();
    saves.keep(kept(&slots, "m", &stamp));
    let fake = Fake::new(|seen| {
        if seen.path.starts_with("/slots/0") {
            Reply::Answer(500, "no")
        } else {
            Reply::Hang
        }
    });
    saves.restore(&stamp, (fake.port, KEY), ANSWER, false).await;
    assert_eq!(
        fake.seen().len(),
        2,
        "the next slot is tried after a failure"
    );
    assert!(files(&slots).is_empty());
}

#[test]
fn s10_20_a_new_kept_save_replaces_and_deletes_the_earlier_one() {
    let scratch = Scratch::new("saves-one-kept");
    let (first, second) = (scratch.join("first"), scratch.join("second"));
    fs::create_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    let stamp = stamp(&scratch, &[]);
    let saves = Saves::default();
    saves.keep(kept(&first, "a", &stamp));
    saves.keep(kept(&second, "b", &stamp));
    assert!(files(&first).is_empty());
    assert_eq!(files(&second).len(), 2);
    saves.delete();
    assert!(files(&second).is_empty(), "whichever model it belongs to");
    assert!(!saves.is_kept());
    saves.delete();
}

#[test]
fn s10_20_a_save_made_before_a_delete_is_not_kept_after_it() {
    let scratch = Scratch::new("saves-generation");
    let folder = scratch.join("slots");
    fs::create_dir(&folder).unwrap();
    let stamp = stamp(&scratch, &[]);
    let saves = Saves::default();
    // Nothing happened meanwhile: kept, and it can be withdrawn.
    let since = saves.generation();
    let token = saves.keep_since(kept(&folder, "a", &stamp), since).unwrap();
    assert!(saves.is_kept());
    saves.withdraw(token);
    assert!(!saves.is_kept());
    assert!(files(&folder).is_empty());
    // A delete meanwhile wins: the new save is deleted, not kept.
    let since = saves.generation();
    saves.delete();
    assert!(
        saves
            .keep_since(kept(&folder, "a", &stamp), since)
            .is_none()
    );
    assert!(!saves.is_kept());
    assert!(files(&folder).is_empty());
    // A withdraw with a stale token touches nothing another keep made.
    let since = saves.generation();
    let old = saves.keep_since(kept(&folder, "a", &stamp), since).unwrap();
    saves.delete();
    let since = saves.generation();
    saves.keep_since(kept(&folder, "b", &stamp), since).unwrap();
    saves.withdraw(old);
    assert!(saves.is_kept());
}

#[tokio::test]
async fn s10_19_the_helper_s_load_takes_only_a_save_of_its_own() {
    let scratch = Scratch::new("saves-helper");
    let slots = scratch.join("slots");
    fs::create_dir(&slots).unwrap();
    let stamp = stamp(&scratch, &[]);
    let helper = Fingerprint {
        model: "emb".to_owned(),
        ..stamp.clone()
    };
    // A save of another model is left alone, files and all.
    let saves = Saves::default();
    saves.keep(kept(&slots, "m", &stamp));
    let fake = Fake::new(|_| Reply::Answer(200, "{}"));
    saves.restore(&helper, (fake.port, KEY), ANSWER, true).await;
    assert!(fake.seen().is_empty());
    assert!(saves.is_kept());
    assert_eq!(files(&slots).len(), 2);
    // Its own is restored and deleted as any save is (S-10.19).
    saves.delete();
    saves.keep(kept(&slots, "emb", &helper));
    saves.restore(&helper, (fake.port, KEY), ANSWER, true).await;
    assert_eq!(fake.seen().len(), 2);
    assert!(!saves.is_kept());
    assert!(files(&slots).is_empty());
}

/// The load's own wiring: the loader asks for the helper's restore exactly
/// when the model it loads is the marked helper (S-10.19).
#[test]
fn s10_19_the_loader_gives_only_the_helper_s_load_the_own_save_rule() {
    use crate::library::Library;
    use crate::llama::loads::Loads;
    use crate::llama::models::{Launched, Models};
    use crate::llama::options::{Inputs, LoadOptions};
    use crate::settings::LocalModel;
    let scratch = Scratch::new("saves-wiring");
    let slots = scratch.join("slots");
    fs::create_dir(&slots).unwrap();
    let stamp = stamp(&scratch, &[]);
    let (file, program) = (scratch.join("m.gguf"), scratch.join("llama-server"));
    let models = Models::new(Vec::<String>::new(), 0);
    let library = std::sync::Arc::new(
        Library::new(scratch.join("models"), Vec::new(), models.clone()).unwrap(),
    );
    let loads = Loads::for_tests(models.clone(), library);
    models.mark_helper("emb", 0);
    let launched = || {
        Launched::new(
            &LocalModel::default(),
            Inputs::default(),
            LoadOptions::default(),
            (&file, &program),
        )
    };
    let fake = Fake::new(|_| Reply::Answer(200, "{}"));
    let saves = &loads.loader.saves;
    // A save of another model: the helper's load leaves it, another
    // model's load takes (and deletes) it.
    saves.keep(kept(&slots, "m", &stamp));
    loads
        .loader
        .restore_and_record("emb", launched(), (fake.port, KEY));
    assert!(saves.is_kept());
    assert!(fake.seen().is_empty());
    loads
        .loader
        .restore_and_record("chat", launched(), (fake.port, KEY));
    assert!(!saves.is_kept());
    assert!(files(&slots).is_empty());
    // The helper's own save is restored.
    saves.keep(kept(&slots, "emb", &stamp));
    loads
        .loader
        .restore_and_record("emb", launched(), (fake.port, KEY));
    assert!(!saves.is_kept());
    assert_eq!(fake.seen().len(), 2);
}
