use super::Made;
use super::resolve;
use crate::llama::scratch::Scratch;
use crate::settings::ApiKey;
use crate::settings::OwnKey;
use crate::settings::Settings;
use crate::settings::SettingsError;
use crate::settings::parse_with;
use gateway_secrets::OWN_KEY;
use gateway_secrets::SecretStore as Store;
use std::cell::Cell;
use std::fs;
use std::path::Path;
/// A store in a test's own folder.
fn store(scratch: &Scratch) -> Store {
    Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("secret.key"),
    )
}

fn read(text: &str, own: OwnKey<'_>) -> Result<Settings, SettingsError> {
    parse_with(Path::new("s.toml"), text, &|_| None, Vec::new(), own)
}

fn is_new_key(key: &ApiKey) -> bool {
    key.as_str().len() == 64
        && key
            .as_str()
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

#[test]
fn s2_15_with_no_key_one_is_made_saved_and_used_again() {
    let scratch = Scratch::new("own-key-new");
    let store = store(&scratch);
    let (key, made) = resolve(&store, &store.read()).unwrap();
    assert_eq!(made, Made::New);
    assert!(is_new_key(&key));
    assert_eq!(store.read().value(OWN_KEY), Some(key.as_str()));
    let (line, warning) = made.line(store.file());
    assert!(!warning);
    assert!(line.contains("generated"), "{line}");
    assert!(line.contains(&store.file().display().to_string()), "{line}");
    assert!(!line.contains(key.as_str()), "{line}");
    // The next start reads it back.
    let (again, made) = resolve(&store, &store.read()).unwrap();
    assert_eq!(made, Made::Saved);
    assert_eq!(again, key);
    assert!(
        !fs::read_to_string(store.file())
            .unwrap()
            .contains(key.as_str())
    );
}

#[test]
fn s2_15_an_unreadable_saved_key_is_made_anew_and_saved_with_a_warning() {
    let scratch = Scratch::new("own-key-remade");
    let store = store(&scratch);
    store.save(OWN_KEY, &"ab".repeat(32)).unwrap();
    store.save("hf.token", "hf_kept").unwrap();
    fs::remove_file(scratch.join("secret.key")).unwrap();
    let (key, made) = resolve(&store, &store.read()).unwrap();
    assert!(
        matches!(&made, Made::Remade(why) if why.contains("missing")),
        "{made:?}"
    );
    assert!(is_new_key(&key));
    assert_ne!(key.as_str(), "ab".repeat(32));
    let saved = store.read();
    assert_eq!(saved.value(OWN_KEY), Some(key.as_str()));
    // The other saved key must still be entered again; the own key is not
    // in that list.
    assert_eq!(saved.reenter(), ["hf.token"]);
    let (line, warning) = made.line(store.file());
    assert!(warning);
    assert!(line.contains("a new key was made"), "{line}");
}

#[test]
fn s2_15_a_key_that_cannot_be_saved_is_for_this_run_only() {
    let scratch = Scratch::new("own-key-run-only");
    let store = store(&scratch);
    fs::write(scratch.join("secret.key"), "damaged").unwrap();
    let (key, made) = resolve(&store, &store.read()).unwrap();
    assert!(is_new_key(&key));
    assert!(
        matches!(&made, Made::ThisRunOnly(why) if why.contains("is damaged")),
        "{made:?}"
    );
    let (line, warning) = made.line(store.file());
    assert!(warning);
    assert!(line.contains("this run only"), "{line}");
    assert_eq!(
        fs::read_to_string(scratch.join("secret.key")).unwrap(),
        "damaged"
    );
    assert!(!store.file().exists());
}

#[test]
fn s2_15_s2_2_only_a_file_with_no_key_at_all_asks_for_the_own_key() {
    let asked = Cell::new(0);
    let mut own = || {
        asked.set(asked.get() + 1);
        Ok(ApiKey::for_tests("own"))
    };
    let settings = read("config-version = 0\n", &mut own).unwrap();
    assert_eq!(settings.api_key.as_str(), "own");
    let settings = read(
        "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\n",
        &mut own,
    )
    .unwrap();
    assert_eq!(settings.api_key.as_str(), "own");
    assert_eq!(asked.get(), 2);
    // A key written in the file wins.
    let settings = read(
        "config-version = 0\n[server]\napi_key = \"mine\"\n",
        &mut own,
    )
    .unwrap();
    assert_eq!(settings.api_key.as_str(), "mine");
    // An empty key is still a problem, and a file with problems never makes
    // a key.
    assert!(read("config-version = 0\n[server]\napi_key = \"\"\n", &mut own).is_err());
    assert!(read("config-version = 0\n[server]\nbind = \"x\"\n", &mut own).is_err());
    assert_eq!(asked.get(), 2);
}

#[test]
fn s2_15_s3_15_the_log_lines_pass_the_masking_unchanged() {
    // The log hides `api_key: value` and the like (S-21.11): the lines must
    // not read as one, or words of them would be hidden.
    for made in [
        Made::Saved,
        Made::New,
        Made::Remade("why".to_owned()),
        Made::ThisRunOnly("why".to_owned()),
    ] {
        let (line, _) = made.line(Path::new("gateway.secrets.toml"));
        assert_eq!(gateway_platform::mask(&line, &[]), line);
    }
}
