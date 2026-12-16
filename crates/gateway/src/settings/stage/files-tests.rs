use super::INCOMPLETE;
use super::StagePoint;
use super::base_file;
use super::next_file;
use super::read_next;
use super::revert;
use super::revert_stopping;
use super::staged_edit;
use super::staged_from;
use super::write;
use super::write_stopping;
use crate::llama::scratch::Scratch;
use gateway_secrets::SecretStore as Store;
use std::fs;
use std::path::PathBuf;
/// A temporary folder with a settings file holding `DISK`.
struct Folder {
    _scratch: Scratch,
    settings_file: PathBuf,
    store: Store,
}

const DISK: &str = "config-version = 0\n";

fn folder(test: &str) -> Folder {
    let scratch = Scratch::new(&format!("files-{test}"));
    let settings_file = scratch.join("gateway.toml");
    fs::write(&settings_file, DISK).unwrap();
    let store = Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("secret.key"),
    );
    Folder {
        _scratch: scratch,
        settings_file,
        store,
    }
}

#[test]
fn s2_7_a_stop_between_the_record_and_the_staged_file_keeps_the_older_edit_appliable() {
    let folder = folder("stop-between");
    let (older, newer) = ("# older edit\n", "# newer edit\n");
    write(&folder.settings_file, &folder.store, (older, DISK), None).unwrap();
    // Staging again stops after the record is written, before the staged
    // file is: the older staged edit is still there, and still recorded as
    // made from the settings file on disk.
    let stopped = write_stopping(
        &folder.settings_file,
        &folder.store,
        (newer, DISK),
        None,
        (None, Some(StagePoint::StagedFile)),
    );
    assert_eq!(stopped, Ok(None));
    assert_eq!(read_next(&folder.settings_file), Ok(Some(older.to_owned())));
    assert_eq!(staged_from(&folder.settings_file, older, DISK), Ok(true));
    // Staging it again in full records the newer edit.
    write(&folder.settings_file, &folder.store, (newer, DISK), None).unwrap();
    assert_eq!(staged_from(&folder.settings_file, newer, DISK), Ok(true));
    // A hand edit since is still told apart.
    assert_eq!(
        staged_from(&folder.settings_file, newer, "# by hand\n"),
        Ok(false)
    );
}

#[test]
fn s2_7_the_record_keeps_at_most_two_edits() {
    let folder = folder("two-pairs");
    for text in ["# one\n", "# two\n", "# three\n"] {
        write(&folder.settings_file, &folder.store, (text, DISK), None).unwrap();
    }
    let record = fs::read_to_string(base_file(&folder.settings_file)).unwrap();
    assert_eq!(record.matches("[[edit]]").count(), 2, "{record}");
    assert_eq!(
        staged_from(&folder.settings_file, "# one\n", DISK),
        Ok(false)
    );
}

#[test]
fn s2_10_a_staged_file_that_cannot_be_deleted_keeps_its_record() {
    let folder = folder("revert-kept");
    write(
        &folder.settings_file,
        &folder.store,
        ("# edit\n", DISK),
        None,
    )
    .unwrap();
    let next = next_file(&folder.settings_file);
    let base = base_file(&folder.settings_file);
    // A folder where the staged file is cannot be deleted as a file.
    fs::remove_file(&next).unwrap();
    fs::create_dir(&next).unwrap();
    let reverted = revert(&folder.settings_file, &folder.store);
    let why = reverted.unwrap_err();
    assert!(why.contains("gateway.toml.next"), "{why}");
    assert!(base.exists(), "the record was deleted");
    fs::remove_dir(&next).unwrap();
}

#[test]
fn s2_10_with_the_staged_file_gone_the_record_goes_too() {
    let folder = folder("revert-gone");
    write(
        &folder.settings_file,
        &folder.store,
        ("# edit\n", DISK),
        None,
    )
    .unwrap();
    let reverted = revert(&folder.settings_file, &folder.store).unwrap();
    assert_eq!(reverted, vec![next_file(&folder.settings_file)]);
    assert!(!base_file(&folder.settings_file).exists());
}

/// The staged keys of `folder` with the token `value`.
fn token(folder: &Folder, value: &str) -> Vec<gateway_secrets::RawSecret> {
    vec![folder.store.seal("hf.token", value).unwrap()]
}

/// A staged edit's text and its keys' marks.
type Used = (String, Option<Vec<String>>);

/// What a staged edit gives an apply now: its text and keys, or why not.
fn used(folder: &Folder) -> Result<Option<Used>, String> {
    staged_edit(&folder.settings_file, &folder.store).map(|edit| {
        edit.map(|(text, keys)| {
            let marks =
                keys.map(|keys| keys.iter().map(gateway_secrets::RawSecret::mark).collect());
            (text, marks)
        })
    })
}

#[test]
fn s2_7_s2_9_a_stop_anywhere_while_staging_never_leaves_an_edit_without_its_keys() {
    let (older, newer) = ("# older\n", "# newer\n");
    for point in [StagePoint::Record, StagePoint::StagedFile] {
        for (older_keys, newer_keys) in [(true, true), (true, false), (false, true)] {
            let folder = folder(&format!("stop-{point:?}-{older_keys}-{newer_keys}"));
            let a = older_keys.then(|| token(&folder, "hf_older_token_0001"));
            let b = newer_keys.then(|| token(&folder, "hf_newer_token_0002"));
            write(
                &folder.settings_file,
                &folder.store,
                (older, DISK),
                a.as_deref(),
            )
            .unwrap();
            let whole = used(&folder).unwrap();
            let stopped = write_stopping(
                &folder.settings_file,
                &folder.store,
                (newer, DISK),
                b.as_deref(),
                (None, Some(point)),
            );
            assert_eq!(stopped, Ok(None));
            // Either the older edit, whole with its own keys, or incomplete.
            match used(&folder) {
                Ok(edit) => assert_eq!(edit, whole, "{point:?} {older_keys} {newer_keys}"),
                Err(why) => assert_eq!(why, INCOMPLETE, "{point:?}"),
            }
        }
    }
}

#[test]
fn s2_10_a_revert_cut_short_never_leaves_an_edit_without_its_keys() {
    let folder = folder("revert-stop");
    let keys = token(&folder, "hf_reverted_token_01");
    write(
        &folder.settings_file,
        &folder.store,
        ("# edit\n", DISK),
        Some(&keys),
    )
    .unwrap();
    // The staged file cannot go: its keys and record stay with it.
    let next = next_file(&folder.settings_file);
    let text = fs::read(&next).unwrap();
    fs::remove_file(&next).unwrap();
    fs::create_dir(&next).unwrap();
    assert!(revert(&folder.settings_file, &folder.store).is_err());
    fs::remove_dir(&next).unwrap();
    fs::write(&next, text).unwrap();
    assert!(folder.store.next_file().exists());
    let edit = used(&folder).unwrap().unwrap();
    assert_eq!(edit.1.map(|marks| marks.len()), Some(1));
    // A stop once the staged file is gone leaves nothing to apply.
    revert_stopping(&folder.settings_file, &folder.store, true).unwrap();
    assert_eq!(used(&folder), Ok(None));
}

#[test]
fn s2_9_a_keys_file_not_named_by_the_record_is_incomplete() {
    let folder = folder("keys-mismatch");
    let keys = token(&folder, "hf_recorded_token_01");
    write(
        &folder.settings_file,
        &folder.store,
        ("# edit\n", DISK),
        Some(&keys),
    )
    .unwrap();
    // The keys file goes (a revert cut short in an older build).
    fs::remove_file(folder.store.next_file()).unwrap();
    assert_eq!(used(&folder), Err(INCOMPLETE.to_owned()));
    assert!(next_file(&folder.settings_file).exists());
}

#[test]
fn s2_8_dirty_answers_for_a_staged_edit_whose_record_is_older() {
    let folder = folder("dirty-old-record");
    write(
        &folder.settings_file,
        &folder.store,
        ("# edit\n", DISK),
        None,
    )
    .unwrap();
    // A record in 13.5's form, with no keys named.
    fs::write(
        base_file(&folder.settings_file),
        "staged = \"0\"\nfrom = \"0\"\n",
    )
    .unwrap();
    let dirty = crate::settings::stage::review::dirty(&folder.settings_file, &folder.store);
    assert!(dirty.unwrap().dirty);
    // A review or an apply still refuses it: revert and stage again.
    assert_eq!(used(&folder), Err(INCOMPLETE.to_owned()));
}
