//! Which `extra_args` lists get which checks (S-11.16), when a chat
//! template's contents are checked (S-11.21), `env` changed only by hand
//! (S-11.24), and S-11.18's checks at start-up.

use super::check;
use super::env_changes;
use crate::settings::SettingsError;
use crate::settings::parse;
use std::path::Path;
use toml::Table;
/// A document with the `[[local_model]]` entries written `entries`.
fn document(entries: &str) -> Table {
    toml::from_str(entries).unwrap()
}

/// The problems of `staged` compared with `on_disk` (`None`: start-up).
fn problems(staged: &str, on_disk: Option<&str>) -> Vec<String> {
    let on_disk = on_disk.map(document);
    let mut found = crate::settings::problem::Problems::default();
    let kept = crate::settings::problem::Kept::default();
    check(&document(staged), on_disk.as_ref(), &kept, &mut found);
    found.messages()
}

/// A file with one entry `m`, written `lines` after its name and source.
fn file(lines: &str) -> String {
    format!(
        "config-version = 0\n[server]\napi_key = \"k\"\n\
         [[local_model]]\nname = \"m\"\nsource = \"C:/m.gguf\"\n{lines}"
    )
}

/// The start-up problems of [`file`]`(lines)`; empty when it is valid.
fn start_up(lines: &str) -> Vec<String> {
    match parse(Path::new("s.toml"), &file(lines)) {
        Ok(_) => Vec::new(),
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        Err(other) => panic!("{other:?}"),
    }
}

/// An entry `name` with `lines`.
fn entry(name: &str, lines: &str) -> String {
    format!("[[local_model]]\nname = \"{name}\"\nsource = \"C:/m.gguf\"\n{lines}")
}

/// A private-folder path in a file option.
const PRIVATE: &str = "extra_args = [\"--lora\", \"C:/x/.unsloth/a.gguf\"]\n";

/// Its refusal for model `name`.
fn private_problem(name: &str) -> String {
    format!(
        "local_model \"{name}\": llama-server flag '--lora' names a file inside another app's private folder, which the Gateway never reads or writes"
    )
}

#[test]
fn s11_16_a_hand_written_list_at_start_up_gets_only_step_6() {
    // Managed options, bare and attached values stay (S-9.16).
    assert_eq!(
        start_up("extra_args = [\"--embeddings\", \"--port\", \"1\", \"--temp=1\", \"bare\"]\n"),
        Vec::<String>::new()
    );
    assert_eq!(start_up(PRIVATE), [private_problem("m")]);
    // The `--option=value` form too.
    assert_eq!(
        start_up("extra_args = [\"--lora=C:/x/.unsloth/a.gguf\"]\n"),
        [private_problem("m")]
    );
    if cfg!(windows) {
        let found = start_up("extra_args = ['-mm', '\\\\server\\share\\p.gguf']\n");
        assert_eq!(
            found,
            [
                "local_model \"m\": llama-server flag '-mm' names a network or device path ('\\\\server\\share\\p.gguf'); only files on this computer's drives may be given (Windows would contact the computer it names)"
            ]
        );
    }
}

#[test]
fn s11_16_an_unchanged_hand_written_list_gets_only_step_6() {
    let managed = "extra_args = [\"--embeddings\", \"--temp=1\"]\n";
    let disk = entry("m", managed);
    // Left as it is by the staged edit: step 6 only.
    assert_eq!(problems(&disk, Some(&disk)), Vec::<String>::new());
    let disk_private = entry("m", PRIVATE);
    assert_eq!(
        problems(&disk_private, Some(&disk_private)),
        [private_problem("m")]
    );
    // Changed: every check of S-11.15.
    let changed = entry("m", "extra_args = [\"--embeddings\"]\n");
    assert_eq!(
        problems(&changed, Some(&disk)),
        [
            "local_model \"m\": llama-server flag '--embeddings' is managed by the Gateway and cannot be passed as an extra arg"
        ]
    );
    // A new entry's list is checked in full, a list added to an entry too.
    let new = format!("{disk}{}", entry("n", managed));
    assert_eq!(
        problems(&new, Some(&disk)),
        [
            "local_model \"n\": llama-server flag '--embeddings' is managed by the Gateway and cannot be passed as an extra arg"
        ]
    );
    let added = entry("m", managed);
    assert_eq!(problems(&added, Some(&entry("m", ""))).len(), 1);
    // At start-up every list is hand-written.
    assert_eq!(problems(&disk, None), Vec::<String>::new());
}

#[test]
fn s11_21_a_staged_template_added_or_changed_is_checked() {
    let bad = "chat_template = \"x\\n{% include 'a' %}\"\n";
    let refusal = "local_model \"m\": Chat template can't be used: Line 2: 'include' can't be used: llama-server's template engine doesn't support it (only set, if, for, macro, call, filter, break, continue, and generation).";
    // Added, changed, or in a new entry.
    assert_eq!(problems(&entry("m", bad), Some(&entry("m", ""))), [refusal]);
    assert_eq!(
        problems(
            &entry("m", bad),
            Some(&entry("m", "chat_template = \"{{ x }}\"\n"))
        ),
        [refusal]
    );
    assert_eq!(problems(&entry("m", bad), Some("")), [refusal]);
    // Left as written by hand, or at start-up: not checked (S-11.21).
    assert_eq!(
        problems(&entry("m", bad), Some(&entry("m", bad))),
        Vec::<String>::new()
    );
    assert_eq!(problems(&entry("m", bad), None), Vec::<String>::new());
    assert_eq!(start_up(bad), Vec::<String>::new());
    // A syntax error.
    assert_eq!(
        problems(&entry("m", "chat_template = \"{% endif %}\"\n"), Some("")),
        [
            "local_model \"m\": Chat template can't be used: Line 1: syntax error: unknown statement endif"
        ]
    );
    // Over S-11.18's limit: refused by its size alone, never parsed.
    let over = format!(
        "chat_template = \"{{% include 'a' %}}{}\"\n",
        "a".repeat(524_288)
    );
    assert_eq!(problems(&entry("m", &over), Some("")), Vec::<String>::new());
}

#[test]
fn s11_18_blank_is_not_set_and_the_size_limit() {
    // Blank: not set, so nothing is checked, staged or not.
    for blank in ["\"\"", "\"   \""] {
        let lines = format!("chat_template = {blank}\n");
        assert_eq!(start_up(&lines), Vec::<String>::new(), "{blank}");
        assert_eq!(
            problems(&entry("m", &lines), Some("")),
            Vec::<String>::new()
        );
    }
    // Not text.
    for value in ["5", "true", "[\"a\"]"] {
        assert_eq!(
            start_up(&format!("chat_template = {value}\n")),
            ["local_model \"m\": `chat_template` must be a string"],
            "{value}"
        );
    }
    // At most 524,288 bytes of UTF-8.
    let at_limit = "a".repeat(524_288);
    assert_eq!(
        start_up(&format!("chat_template = \"{at_limit}\"\n")),
        Vec::<String>::new()
    );
    let over = format!("{}é", "a".repeat(524_287));
    assert_eq!(
        start_up(&format!("chat_template = \"{over}\"\n")),
        ["local_model \"m\": Chat template exceeds the 524288-byte limit."]
    );
}

#[test]
fn s11_24_a_changed_env_is_refused_a_new_entry_may_have_none() {
    let env = "env = { A = \"1\" }\n";
    let disk = document(&format!("{}{}", entry("m", env), entry("k", "")));
    let changes = |staged: &str| -> Vec<String> {
        env_changes(&document(staged), &disk)
            .into_iter()
            .map(|(_, name)| name)
            .collect()
    };
    // Unchanged.
    assert!(changes(&format!("{}{}", entry("m", env), entry("k", ""))).is_empty());
    // Changed, removed, added.
    assert_eq!(
        changes(&format!(
            "{}{}",
            entry("m", "env = { A = \"2\" }\n"),
            entry("k", env)
        )),
        ["m", "k"]
    );
    assert_eq!(changes(&entry("m", "")), ["m"]);
    // A new entry may have none (an empty table is none).
    assert!(changes(&format!("{}{}", entry("m", env), entry("n", ""))).is_empty());
    assert!(changes(&format!("{}{}", entry("m", env), entry("n", "env = {}\n"))).is_empty());
    assert_eq!(
        changes(&format!("{}{}", entry("m", env), entry("n", env))),
        ["n"]
    );
    // A whole entry removed takes its `env` with it.
    assert!(changes(&entry("k", "")).is_empty());
}
