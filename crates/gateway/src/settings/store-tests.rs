use super as cipher;
use super as key_file;
use super::HF_TOKEN;
use super::KEY_LEN;
use super::KeyFile;
use super::NONCE_LEN;
use super::Saved;
use super::Status;
use super::Store;
use super::hex_decode;
use super::hex_encode;
use super::hf_token;
use crate::llama::scratch::Scratch;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use tracing_subscriber::fmt::MakeWriter as _;
/// A store in a test's own folder.
struct Folder {
    scratch: Scratch,
    store: Store,
}

impl Folder {
    fn new(test: &str) -> Self {
        let scratch = Scratch::new(&format!("store-{test}"));
        let store = Store::new(
            scratch.join("gateway.secrets.toml"),
            scratch.join("state").join("secret.key"),
        );
        fs::create_dir(scratch.join("state")).unwrap();
        Self { scratch, store }
    }

    fn key_path(&self) -> PathBuf {
        self.scratch.join("state").join("secret.key")
    }

    fn text(&self) -> String {
        fs::read_to_string(self.store.file()).unwrap()
    }

    fn write_text(&self, text: &str) {
        fs::write(self.store.file(), text).unwrap();
    }

    /// The key in the key file.
    fn key(&self) -> [u8; KEY_LEN] {
        match key_file::read_key_file(&self.key_path()) {
            KeyFile::Key(key) => key.0,
            other => panic!("no key: {other:?}"),
        }
    }

    /// The names in the test's folder and its state folder, sorted.
    fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = [
            self.scratch.path().to_path_buf(),
            self.scratch.join("state"),
        ]
        .iter()
        .flat_map(|folder| fs::read_dir(folder).unwrap())
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
        names.sort();
        names
    }
}

/// One entry's text.
fn entry(setting: &str, version: &str, nonce: &str, sealed: &str) -> String {
    format!(
        "[[key]]\nsetting = \"{setting}\"\nversion = {version}\nnonce = \"{nonce}\"\nsealed = \"{sealed}\"\nsaved = \"2026-11-22T00:00:00Z\"\n\n"
    )
}

/// `plain` sealed for `setting` under `key` and `nonce`, as hexadecimal.
fn sealed(key: &[u8; KEY_LEN], nonce: [u8; NONCE_LEN], setting: &str, plain: &[u8]) -> String {
    hex_encode(&cipher::seal(key, nonce, setting, plain).unwrap())
}

fn reenter(saved: &Saved, setting: &str) -> String {
    match saved.status(setting) {
        Some(Status::Reenter(why)) => why.clone(),
        other => panic!("{setting} is {other:?}"),
    }
}

#[test]
fn s2_13_a_saved_key_reads_back_and_is_never_written_in_plain_text() {
    let folder = Folder::new("round-trip");
    folder.store.save(HF_TOKEN, "hf_marker_token_4242").unwrap();
    folder
        .store
        .save("tools.web_search.api_key", "web-marker-9999")
        .unwrap();
    let saved = folder.store.read();
    assert_eq!(saved.value(HF_TOKEN), Some("hf_marker_token_4242"));
    assert_eq!(
        saved.value("tools.web_search.api_key"),
        Some("web-marker-9999")
    );
    assert!(saved.reenter().is_empty());
    assert!(saved.warnings().is_empty(), "{:?}", saved.warnings());
    let text = folder.text();
    assert!(!text.contains("marker"), "{text}");
    assert!(text.contains("setting = \"hf.token\""), "{text}");
    assert!(text.contains("version = 1"), "{text}");
    assert!(text.contains("saved = \"20"), "{text}");
    // Saving again replaces that setting's entry only.
    folder.store.save(HF_TOKEN, "hf_second_token").unwrap();
    let saved = folder.store.read();
    assert_eq!(saved.value(HF_TOKEN), Some("hf_second_token"));
    assert_eq!(
        saved.value("tools.web_search.api_key"),
        Some("web-marker-9999")
    );
    assert_eq!(folder.text().matches("[[key]]").count(), 2);
    assert_eq!(
        folder.names(),
        ["gateway.secrets.toml", "secret.key", "state"]
    );
}

#[test]
fn s2_13_a_value_moved_to_another_setting_does_not_decrypt() {
    let folder = Folder::new("moved");
    folder.store.save(HF_TOKEN, "hf_moved_token").unwrap();
    let moved = folder.text().replace(
        "setting = \"hf.token\"",
        "setting = \"tools.web_search.api_key\"",
    );
    folder.write_text(&moved);
    let saved = folder.store.read();
    assert_eq!(saved.value("tools.web_search.api_key"), None);
    assert!(reenter(&saved, "tools.web_search.api_key").contains("does not decrypt"));
    assert_eq!(saved.reenter(), ["tools.web_search.api_key"]);
}

#[test]
fn s2_13_every_write_uses_a_fresh_nonce() {
    let folder = Folder::new("nonce");
    folder.store.save(HF_TOKEN, "same").unwrap();
    let first = folder.text();
    folder.store.save(HF_TOKEN, "same").unwrap();
    let second = folder.text();
    let field = |text: &str, name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(&format!("{name} = \"")))
            .map(|rest| rest.trim_end_matches('"').to_owned())
            .unwrap()
    };
    assert_eq!(field(&first, "nonce").len(), NONCE_LEN * 2);
    assert_ne!(field(&first, "nonce"), field(&second, "nonce"));
    assert_ne!(field(&first, "sealed"), field(&second, "sealed"));
}

#[test]
fn s2_13_the_key_file_is_64_hex_and_never_replaced() {
    let folder = Folder::new("key-file");
    assert!(!folder.key_path().exists());
    folder.store.save(HF_TOKEN, "one").unwrap();
    let written = fs::read_to_string(folder.key_path()).unwrap();
    let hex = written.trim_end();
    assert_eq!(hex.len(), 64, "{written:?}");
    assert!(
        hex.bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
    );
    folder.store.save(HF_TOKEN, "two").unwrap();
    assert_eq!(fs::read_to_string(folder.key_path()).unwrap(), written);
    // Spaces and line ends around the key are allowed.
    fs::write(folder.key_path(), format!("  {hex}\r\n\n")).unwrap();
    assert_eq!(folder.store.read().value(HF_TOKEN), Some("two"));
    // Upper-case or short keys are damaged.
    for damaged in [hex.to_uppercase(), hex[..63].to_owned()] {
        fs::write(folder.key_path(), &damaged).unwrap();
        assert_eq!(
            key_file::read_key_file(&folder.key_path()),
            KeyFile::Damaged
        );
    }
}

#[test]
fn s2_13_a_damaged_key_file_refuses_the_save_and_is_kept() {
    let folder = Folder::new("damaged");
    folder.store.save(HF_TOKEN, "kept").unwrap();
    let store_before = folder.text();
    fs::write(folder.key_path(), "not a key\n").unwrap();
    let refused = folder
        .store
        .save("tools.web_search.api_key", "new")
        .unwrap_err();
    assert_eq!(
        refused,
        format!(
            "{} is damaged (it should hold 64 hex characters)",
            folder.key_path().display()
        )
    );
    assert_eq!(
        fs::read_to_string(folder.key_path()).unwrap(),
        "not a key\n"
    );
    assert_eq!(folder.text(), store_before);
    assert_eq!(
        folder.names(),
        ["gateway.secrets.toml", "secret.key", "state"]
    );
    assert!(reenter(&folder.store.read(), HF_TOKEN).contains("is damaged"));
}

#[test]
fn s2_13_the_key_file_is_readable_by_its_owner_only() {
    let folder = Folder::new("owner-only");
    folder.store.save(HF_TOKEN, "private").unwrap();
    assert!(crate::settings::owner_only::only_owner(&folder.key_path()).unwrap());
    // A file made the ordinary way is not, so the check means something.
    let ordinary = folder.scratch.join("ordinary.txt");
    fs::write(&ordinary, "x").unwrap();
    assert!(!crate::settings::owner_only::only_owner(&ordinary).unwrap());
}

#[test]
fn s2_14_each_unreadable_case_reads_reenter() {
    let folder = Folder::new("unreadable");
    folder.store.save("endpoint.good.api_key", "fine").unwrap();
    let key = folder.key();
    let nonce = [7u8; NONCE_LEN];
    let nonce_hex = hex_encode(&nonce);
    let good = sealed(&key, nonce, "endpoint.v.api_key", b"v");
    let mut text = folder.text();
    text.push_str(&entry("endpoint.v.api_key", "2", &nonce_hex, &good));
    let short = sealed(&key, nonce, "endpoint.n.api_key", b"n");
    text.push_str(&entry("endpoint.n.api_key", "1", "0707", &short));
    let mut tampered = cipher::seal(&key, nonce, "endpoint.t.api_key", b"t").unwrap();
    if let Some(last) = tampered.last_mut() {
        *last ^= 1;
    }
    text.push_str(&entry(
        "endpoint.t.api_key",
        "1",
        &nonce_hex,
        &hex_encode(&tampered),
    ));
    let not_text = sealed(&key, nonce, "endpoint.u.api_key", &[0xff, 0xfe]);
    text.push_str(&entry("endpoint.u.api_key", "1", &nonce_hex, &not_text));
    folder.write_text(&text);
    let saved = folder.store.read();
    assert_eq!(saved.value("endpoint.good.api_key"), Some("fine"));
    assert!(reenter(&saved, "endpoint.v.api_key").contains("format version"));
    assert!(reenter(&saved, "endpoint.n.api_key").contains("nonce"));
    assert!(reenter(&saved, "endpoint.t.api_key").contains("does not decrypt"));
    assert!(reenter(&saved, "endpoint.u.api_key").contains("UTF-8"));
    assert_eq!(
        saved.reenter(),
        [
            "endpoint.v.api_key",
            "endpoint.n.api_key",
            "endpoint.t.api_key",
            "endpoint.u.api_key"
        ]
    );
    // A warning each, naming the key plainly.
    let warnings = saved.warnings();
    assert_eq!(warnings.len(), 4, "{warnings:?}");
    for (warning, setting) in warnings.iter().zip(saved.reenter()) {
        assert!(warning.contains(setting), "{warning}");
        assert!(warning.contains("must be entered again"), "{warning}");
    }
    // With the key file missing, every key must be entered again.
    fs::remove_file(folder.key_path()).unwrap();
    let saved = folder.store.read();
    assert!(reenter(&saved, "endpoint.good.api_key").contains("missing"));
    assert_eq!(saved.warnings().len(), 5);
}

#[test]
fn s2_14_with_the_key_file_missing_the_next_save_makes_a_new_one() {
    let folder = Folder::new("new-key");
    folder.store.save("endpoint.old.api_key", "old").unwrap();
    let first = fs::read_to_string(folder.key_path()).unwrap();
    fs::remove_file(folder.key_path()).unwrap();
    folder.store.save(HF_TOKEN, "new").unwrap();
    assert_ne!(fs::read_to_string(folder.key_path()).unwrap(), first);
    let saved = folder.store.read();
    assert_eq!(saved.value(HF_TOKEN), Some("new"));
    // Keys saved under the lost one stay unreadable until entered again.
    assert!(reenter(&saved, "endpoint.old.api_key").contains("does not decrypt"));
}

#[test]
fn s2_14_a_store_that_cannot_be_read_is_kept_and_named_in_a_warning() {
    let folder = Folder::new("not-toml");
    folder.write_text("this is [not toml\n");
    let saved = folder.store.read();
    assert!(saved.reenter().is_empty());
    let warnings = saved.warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains(&folder.store.file().display().to_string()),
        "{warnings:?}"
    );
    assert!(folder.store.save(HF_TOKEN, "x").is_err());
    assert_eq!(folder.text(), "this is [not toml\n");
    // No store at all is no saved key and no warning.
    fs::remove_file(folder.store.file()).unwrap();
    assert_eq!(folder.store.read(), Saved::default());
    assert!(folder.store.read().warnings().is_empty());
}

#[test]
fn s3_15_a_saved_key_never_reaches_the_log() {
    let folder = Folder::new("log");
    folder.store.save(HF_TOKEN, "hf_logged_marker").unwrap();
    let home = folder.scratch.join("home").into_os_string();
    let places = Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone())).unwrap();
    let sink = crate::log::Sink::before_logging();
    assert!(sink.start(&places).is_empty());
    folder.store.read().hide(&sink.secrets());
    sink.make_writer()
        .write_all(b"the token is hf_logged_marker\n")
        .unwrap();
    drop(sink);
    let logged = fs::read_to_string(&places.log_file).unwrap();
    assert_eq!(logged, "the token is <redacted>\n");
}

#[test]
fn s2_2_hf_token_from_the_file_then_the_variable_then_the_saved_one() {
    let folder = Folder::new("hf-order");
    folder.store.save(HF_TOKEN, "saved-token").unwrap();
    let saved = folder.store.read();
    assert_eq!(
        hf_token(Some(" file "), Some("var"), &saved).as_deref(),
        Some("file")
    );
    assert_eq!(
        hf_token(Some("  "), Some("var"), &saved).as_deref(),
        Some("var")
    );
    assert_eq!(
        hf_token(None, Some(""), &saved).as_deref(),
        Some("saved-token")
    );
    assert_eq!(hf_token(None, None, &Saved::default()), None);
}

#[test]
fn s2_13_hexadecimal_round_trips() {
    assert_eq!(hex_encode(&[0x00, 0xab, 0x7f]), "00ab7f");
    assert_eq!(hex_decode("00ab7f"), Some(vec![0x00, 0xab, 0x7f]));
    assert_eq!(hex_decode("00AB"), Some(vec![0x00, 0xab]));
    assert_eq!(hex_decode("abc"), None);
    assert_eq!(hex_decode("zz"), None);
}

#[test]
#[cfg(windows)]
fn s2_13_a_key_file_is_owner_only_and_unshared_from_its_creation() {
    let folder = Folder::new("from-start");
    let path = folder.scratch.join("new.key");
    let file = crate::settings::owner_only::create(&path).unwrap();
    // Locked to the owner from the moment it exists, and no one else (this
    // process included) can open it while it is being written.
    assert!(crate::settings::owner_only::only_owner_file(&file).unwrap());
    assert!(fs::File::open(&path).is_err(), "shared while being written");
    drop(file);
    assert!(crate::settings::owner_only::only_owner(&path).unwrap());
    // A file already there is never opened or followed.
    assert!(crate::settings::owner_only::create(&path).is_err());
}
