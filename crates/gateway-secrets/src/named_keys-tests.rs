use super::KeyScope;
use super::NamedKeys;
use super::Revoked;
use super::hex_encode;
use super::sha256;
use super::{Named, Scope};
use crate::scratch::Scratch;
use std::fs;
use time::Duration;
use time::OffsetDateTime;
/// The file in `scratch`.
fn file(scratch: &Scratch) -> std::path::PathBuf {
    scratch.join("api-keys.toml")
}

fn is_lower_hex(text: &str) -> bool {
    text.bytes()
        .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

#[test]
fn s3_16_a_key_is_rvgw_and_48_hex_and_only_its_hash_is_in_the_file() {
    let scratch = Scratch::new("s3_16_only_the_hash");
    let keys = NamedKeys::load(file(&scratch));
    let created = keys.create("Hermes", KeyScope::Admin, None).unwrap();
    let key = created.key.as_str().to_owned();
    let digits = key.strip_prefix("rvgw-").unwrap();
    assert_eq!(digits.len(), 48);
    assert!(is_lower_hex(digits), "{digits}");
    let chars: Vec<char> = key.chars().collect();
    let hint = format!(
        "{}\u{2026}{}",
        chars[..3].iter().collect::<String>(),
        chars[chars.len() - 4..].iter().collect::<String>()
    );
    assert_eq!(created.row.hint, hint);
    assert_eq!(created.row.name, "Hermes");
    assert_eq!(created.row.expires_at, None);
    assert!(!created.row.expired);
    // Ids: 16 hexadecimal digits.
    assert_eq!(created.row.id.len(), 16);
    assert!(is_lower_hex(&created.row.id));
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(!text.contains(&key), "{text}");
    assert!(!text.contains(digits), "{text}");
    assert!(
        text.contains(&hex_encode(&sha256(key.as_bytes()))),
        "{text}"
    );
    assert!(text.contains("Hermes"));
    assert!(text.contains(&created.row.id));
    // Never shown by its debug form either.
    assert!(!format!("{created:?}").contains(digits));
    assert!(!format!("{keys:?}").contains(digits));
}

#[test]
fn s3_16_api_keys_file_is_readable_by_its_owner_only() {
    let scratch = Scratch::new("s3_16_owner_only");
    let keys = NamedKeys::load(file(&scratch));
    let created = keys.create("owner", KeyScope::Admin, None).unwrap();
    assert!(
        gateway_platform::test_support::only_owner(&file(&scratch)).unwrap(),
        "api-keys.toml is readable by its owner only"
    );
    // A file made the ordinary way is not, so the check means something.
    let ordinary = scratch.join("ordinary.txt");
    fs::write(&ordinary, "x").unwrap();
    assert!(!gateway_platform::test_support::only_owner(&ordinary).unwrap());
    // Rewriting it (revoking a key) keeps the owner-only permissions.
    keys.revoke(&created.row.id).unwrap();
    assert!(gateway_platform::test_support::only_owner(&file(&scratch)).unwrap());
}

#[test]
fn s3_16_s3_1_a_key_is_judged_by_its_hash_against_every_stored_one() {
    let scratch = Scratch::new("s3_16_judged_by_hash");
    let keys = NamedKeys::load(file(&scratch));
    let made: Vec<_> = (0..5)
        .map(|n| {
            keys.create(&format!("app {n}"), KeyScope::Admin, None)
                .unwrap()
        })
        .collect();
    for created in &made {
        let Named::Valid(id, Scope::Admin) = keys.judge(created.key.as_str().as_bytes()) else {
            panic!("{} is not valid", created.row.name);
        };
        assert_eq!(id.as_str(), created.row.id);
    }
    let last = made[4].key.as_str();
    let mut changed = last.to_owned();
    changed.pop();
    changed.push(if last.ends_with('0') { '1' } else { '0' });
    for other in [changed.as_str(), "rvgw-", "", "the-key", &last[1..]] {
        assert_eq!(keys.judge(other.as_bytes()), Named::Unknown, "{other}");
    }
    // Names may repeat; ids never do.
    let twin = keys.create("app 0", KeyScope::Admin, None).unwrap();
    assert_ne!(twin.row.id, made[0].row.id);
    let rows = keys.rows();
    assert_eq!(rows.len(), 6);
    // Oldest first.
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(
        names,
        ["app 0", "app 1", "app 2", "app 3", "app 4", "app 0"]
    );
}

#[test]
fn s3_16_a_key_past_its_expiry_is_expired() {
    let scratch = Scratch::new("s3_16_expiry");
    let keys = NamedKeys::load(file(&scratch));
    let now = OffsetDateTime::now_utc();
    let expires = now + Duration::hours(1);
    let created = keys
        .create("short", KeyScope::Admin, Some(expires))
        .unwrap();
    let key = created.key.as_str().as_bytes();
    assert!(matches!(keys.judge_at(key, now), Named::Valid(..)));
    assert_eq!(keys.judge_at(key, expires), Named::Expired);
    assert_eq!(keys.judge_at(key, now + Duration::hours(2)), Named::Expired);
    let later = keys.rows_at(now + Duration::hours(2));
    assert!(later[0].expired);
    assert!(!keys.rows_at(now)[0].expired);
    let written = OffsetDateTime::parse(
        later[0].expires_at.as_deref().unwrap(),
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(written, expires);
}

#[test]
fn s3_16_revoking_takes_effect_at_once_and_leaves_the_others() {
    let scratch = Scratch::new("s3_16_revoke");
    let keys = NamedKeys::load(file(&scratch));
    let gone = keys.create("gone", KeyScope::Admin, None).unwrap();
    let kept = keys.create("kept", KeyScope::Admin, None).unwrap();
    assert_eq!(
        keys.revoke(&gone.row.id).unwrap(),
        Revoked::Done("gone".to_owned(), KeyScope::Admin)
    );
    assert_eq!(keys.judge(gone.key.as_str().as_bytes()), Named::Unknown);
    assert!(matches!(
        keys.judge(kept.key.as_str().as_bytes()),
        Named::Valid(..)
    ));
    assert_eq!(keys.revoke(&gone.row.id).unwrap(), Revoked::NotFound);
    assert_eq!(keys.revoke("nope").unwrap(), Revoked::NotFound);
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(!text.contains(&gone.row.id), "{text}");
    assert!(text.contains(&kept.row.id), "{text}");
}

#[test]
fn s3_16_keys_are_read_back_at_the_next_start() {
    let scratch = Scratch::new("s3_16_read_back");
    let expires = OffsetDateTime::now_utc() + Duration::days(30);
    let (first, rows) = {
        let keys = NamedKeys::load(file(&scratch));
        let first = keys.create("one", KeyScope::Admin, Some(expires)).unwrap();
        keys.create("two", KeyScope::Admin, None).unwrap();
        (first, keys.rows())
    };
    let again = NamedKeys::load(file(&scratch));
    assert_eq!(again.rows(), rows);
    assert!(matches!(
        again.judge(first.key.as_str().as_bytes()),
        Named::Valid(..)
    ));
}

#[test]
fn s3_16_s2_33_a_failed_write_changes_nothing() {
    let scratch = Scratch::new("s3_16_failed_write");
    // A folder that cannot be made: a file has its name.
    fs::write(scratch.join("blocked"), "a file").unwrap();
    let blocked = NamedKeys::load(scratch.join("blocked").join("api-keys.toml"));
    assert!(blocked.create("x", KeyScope::Admin, None).is_err());
    assert!(blocked.rows().is_empty());
    // A revoke that cannot be written keeps the key working.
    let folder = scratch.join("state");
    fs::create_dir(&folder).unwrap();
    let keys = NamedKeys::load(folder.join("api-keys.toml"));
    let created = keys.create("stays", KeyScope::Admin, None).unwrap();
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "a file now").unwrap();
    assert!(keys.revoke(&created.row.id).is_err());
    assert!(matches!(
        keys.judge(created.key.as_str().as_bytes()),
        Named::Valid(..)
    ));
    assert!(keys.create("more", KeyScope::Admin, None).is_err());
    assert_eq!(keys.rows().len(), 1);
}

#[test]
fn s3_16_an_unreadable_file_works_no_key_and_is_never_overwritten() {
    let scratch = Scratch::new("s3_16_unreadable");
    let text = "this is not [ toml";
    fs::write(file(&scratch), text).unwrap();
    let keys = NamedKeys::load(file(&scratch));
    assert!(keys.rows().is_empty());
    let refused = keys.create("x", KeyScope::Admin, None).unwrap_err();
    assert!(refused.to_string().contains("api-keys.toml"), "{refused:?}");
    assert!(keys.revoke("0123456789abcdef").is_err());
    assert_eq!(fs::read_to_string(file(&scratch)).unwrap(), text);
}

#[test]
fn s3_16_two_keys_with_one_id_make_the_file_unreadable() {
    let scratch = Scratch::new("s3_16_twin_ids");
    let made = {
        let keys = NamedKeys::load(file(&scratch));
        keys.create("one", KeyScope::Admin, None).unwrap();
        keys.create("two", KeyScope::Admin, None).unwrap();
        keys.rows()
    };
    // A hand edit gives the second key the first one's id.
    let text = fs::read_to_string(file(&scratch))
        .unwrap()
        .replace(&made[1].id, &made[0].id);
    fs::write(file(&scratch), &text).unwrap();
    let keys = NamedKeys::load(file(&scratch));
    assert!(keys.rows().is_empty());
    let refused = keys.create("three", KeyScope::Admin, None).unwrap_err();
    assert!(refused.to_string().contains(&made[0].id), "{refused:?}");
    assert!(keys.revoke(&made[0].id).is_err());
    assert_eq!(fs::read_to_string(file(&scratch)).unwrap(), text);
}

#[test]
fn e1_17_a_key_keeps_its_scope_and_a_key_written_without_one_is_admin() {
    let scratch = Scratch::new("e1_17_scope_kept");
    let keys = NamedKeys::load(file(&scratch));
    let read = keys.create("reader", KeyScope::Read, None).unwrap();
    let stage = keys.create("agent", KeyScope::Stage, None).unwrap();
    assert_eq!(read.row.scope, KeyScope::Read);
    for (made, scope) in [(&read, Scope::Read), (&stage, Scope::Stage)] {
        let Named::Valid(_, found) = keys.judge(made.key.as_str().as_bytes()) else {
            panic!("{} is not valid", made.row.name);
        };
        assert_eq!(found, scope);
    }
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(text.contains("scope = \"stage\""), "{text}");
    // Read back; a key written before scopes (no scope line) is admin.
    let again = NamedKeys::load(file(&scratch));
    assert_eq!(again.rows(), keys.rows());
    fs::write(
        file(&scratch),
        text.replace(
            "scope = \"read\"
",
            "",
        ),
    )
    .unwrap();
    let old = NamedKeys::load(file(&scratch));
    assert_eq!(old.rows()[0].scope, KeyScope::Admin);
    assert!(matches!(
        old.judge(read.key.as_str().as_bytes()),
        Named::Valid(_, Scope::Admin)
    ));
    // A scope that is not one of the three makes the file unreadable.
    fs::write(
        file(&scratch),
        text.replace("scope = \"read\"", "scope = \"owner\""),
    )
    .unwrap();
    assert!(NamedKeys::load(file(&scratch)).rows().is_empty());
}

#[test]
fn e1_17_when_a_key_was_last_used_is_kept_to_the_minute_and_saved_once_a_minute() {
    let scratch = Scratch::new("e1_17_last_used_saved");
    let keys = NamedKeys::load(file(&scratch));
    let made = keys.create("app", KeyScope::Read, None).unwrap();
    let Named::Valid(id, _) = keys.judge(made.key.as_str().as_bytes()) else {
        panic!("not valid");
    };
    assert_eq!(keys.rows()[0].last_used_at, None);
    let at = OffsetDateTime::parse(
        "2026-11-27T10:15:42Z",
        &time::format_description::well_known::Rfc3339,
    )
    .unwrap();
    assert_eq!(keys.used_at(id, at), (Some("app".to_owned()), true));
    assert_eq!(
        keys.rows()[0].last_used_at.as_deref(),
        Some("2026-11-27T10:15:00Z")
    );
    // The same minute again: nothing to save.
    assert_eq!(
        keys.used_at(id, at + Duration::seconds(10)),
        (Some("app".to_owned()), false)
    );
    assert!(!keys.used_at(id, at + Duration::seconds(17)).1);
    // The next minute: saved again.
    assert!(keys.used_at(id, at + Duration::seconds(30)).1);
    keys.save_uses();
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(
        text.contains("last_used_at = \"2026-11-27T10:16:00Z\""),
        "{text}"
    );
    let again = NamedKeys::load(file(&scratch));
    assert_eq!(
        again.rows()[0].last_used_at.as_deref(),
        Some("2026-11-27T10:16:00Z")
    );
    // A key revoked since: no name, nothing to save.
    keys.revoke(&made.row.id).unwrap();
    assert_eq!(keys.used_at(id, at + Duration::minutes(5)), (None, false));
}

#[test]
fn e1_17_a_failed_save_of_the_last_use_only_warns() {
    let scratch = Scratch::new("e1_17_last_used_unsaved");
    let folder = scratch.join("state");
    fs::create_dir(&folder).unwrap();
    let keys = NamedKeys::load(folder.join("api-keys.toml"));
    let made = keys.create("app", KeyScope::Stage, None).unwrap();
    fs::remove_dir_all(&folder).unwrap();
    fs::write(&folder, "a file now").unwrap();
    let Named::Valid(id, _) = keys.judge(made.key.as_str().as_bytes()) else {
        panic!("not valid");
    };
    let (name, save) = keys.used_at(id, OffsetDateTime::now_utc());
    assert_eq!((name.as_deref(), save), (Some("app"), true));
    keys.save_uses();
    // The key still works and the use is still shown.
    assert!(matches!(
        keys.judge(made.key.as_str().as_bytes()),
        Named::Valid(_, Scope::Stage)
    ));
    assert!(keys.rows()[0].last_used_at.is_some());
}

#[test]
fn e1_17_a_save_of_the_last_use_never_holds_up_a_request() {
    let scratch = Scratch::new("e1_17_save_off_the_path");
    let keys = std::sync::Arc::new(NamedKeys::load(file(&scratch)));
    let made = keys.create("app", KeyScope::Read, None).unwrap();
    let presented = made.key.as_str().as_bytes().to_vec();
    let Named::Valid(id, _) = keys.judge(&presented) else {
        panic!("not valid");
    };
    // A write that takes long (here: the file held by a test) holds up
    // the saves behind it, never a request's judging or its use.
    let writing = keys.writing();
    let saver = {
        let keys = std::sync::Arc::clone(&keys);
        std::thread::spawn(move || keys.save_uses())
    };
    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(matches!(keys.judge(&presented), Named::Valid(..)));
    assert_eq!(
        keys.used_at(id, OffsetDateTime::now_utc()).0.as_deref(),
        Some("app")
    );
    drop(writing);
    saver.join().unwrap();
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(text.contains("last_used_at"), "{text}");
}

#[test]
fn e1_17_s3_16_saves_beside_creates_and_revokes_lose_nothing() {
    let scratch = Scratch::new("e1_17_saves_in_order");
    let keys = std::sync::Arc::new(NamedKeys::load(file(&scratch)));
    let saver = {
        let keys = std::sync::Arc::clone(&keys);
        std::thread::spawn(move || {
            for _ in 0..40 {
                keys.save_uses();
            }
        })
    };
    let mut made = Vec::new();
    for n in 0..20 {
        made.push(
            keys.create(&format!("app {n}"), KeyScope::Admin, None)
                .unwrap(),
        );
    }
    for gone in &made[..5] {
        keys.revoke(&gone.row.id).unwrap();
    }
    saver.join().unwrap();
    keys.save_uses();
    let again = NamedKeys::load(file(&scratch));
    let ids: Vec<String> = again.rows().into_iter().map(|row| row.id).collect();
    let kept: Vec<String> = made[5..].iter().map(|made| made.row.id.clone()).collect();
    assert_eq!(ids, kept);
}

#[test]
fn e1_17_a_background_save_of_the_last_use_can_be_waited_for() {
    let scratch = Scratch::new("e1_17_save_waited_for");
    let keys = std::sync::Arc::new(NamedKeys::load(file(&scratch)));
    let made = keys.create("app", KeyScope::Read, None).unwrap();
    let Named::Valid(id, _) = keys.judge(made.key.as_str().as_bytes()) else {
        panic!("not valid");
    };
    assert!(keys.wait_for_saves(std::time::Duration::ZERO));
    // A save held up (here: the file held by the test) is still pending.
    let writing = keys.writing();
    assert_eq!(keys.note_use(id).as_deref(), Some("app"));
    assert!(!keys.wait_for_saves(std::time::Duration::from_millis(50)));
    drop(writing);
    assert!(keys.wait_for_saves(std::time::Duration::from_secs(10)));
    let text = fs::read_to_string(file(&scratch)).unwrap();
    assert!(text.contains("last_used_at"), "{text}");
}
