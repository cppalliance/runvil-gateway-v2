use super::Place;
use super::Refusal;
use super::files;
use super::review;
use super::review::Review;
use super::stage;
use super::star_keys;
use crate::llama::scratch::Scratch;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use gateway_secrets::SecretStore as Store;
use serde_json::Value;
use serde_json::json;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
/// A test's own home, with a settings file in `<home>/.runvil`.
pub(super) struct Home {
    pub(super) scratch: Scratch,
    pub(super) settings_file: PathBuf,
    pub(super) store: Store,
    pub(super) places: Places,
}

impl Home {
    pub(super) fn new(test: &str, written: &str) -> Self {
        let scratch = Scratch::new(&format!("stage-{test}"));
        let state = scratch.join(".runvil");
        fs::create_dir(&state).unwrap();
        let settings_file = state.join("gateway.toml");
        fs::write(&settings_file, written).unwrap();
        let store = Store::new(state.join("gateway.secrets.toml"), state.join("secret.key"));
        let home: OsString = scratch.path().into();
        let places =
            Places::from_env(|name| (name == HOME_VARIABLE).then(|| home.clone())).unwrap();
        Self {
            scratch,
            settings_file,
            store,
            places,
        }
    }

    /// Stages `config` with the environment `vars`.
    pub(super) fn stage_with(
        &self,
        config: &Value,
        vars: &[(&str, &str)],
    ) -> Result<Vec<PathBuf>, Refusal> {
        let var = |name: &str| {
            vars.iter()
                .find(|(found, _)| *found == name)
                .map(|(_, value)| (*value).to_owned())
        };
        let var_os = |name: &str| var(name).map(OsString::from);
        let body = serde_json::to_vec(&json!({"config": config})).unwrap();
        stage(
            &Place {
                settings_file: &self.settings_file,
                store: &self.store,
                places: &self.places,
                var: &var,
                var_os: &var_os,
                deadline: None,
            },
            &body,
        )
    }

    pub(super) fn stage(&self, config: &Value) -> Result<Vec<PathBuf>, Refusal> {
        self.stage_with(config, &[])
    }

    pub(super) fn next(&self) -> PathBuf {
        files::next_file(&self.settings_file)
    }

    fn file_text(&self) -> String {
        fs::read_to_string(&self.settings_file).unwrap()
    }
}

/// A file with a key and the Hugging Face address that is never reached.
pub(super) const BASE: &str = "config-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"stage-test-key-0123\"\n\n[local]\nmax_loaded_models = 1\n";

/// [`BASE`] as `GET /admin/config` shows it, with `local.max_loaded_models`
/// set to `count`.
pub(super) fn base(count: u32) -> Value {
    json!({
        "config-version": 0,
        "server": {"bind": "127.0.0.1:0", "api_key": "***"},
        "local": {"max_loaded_models": count}
    })
}

/// The message of a 422 `set_by_environment`.
fn by_environment(refusal: Result<Vec<PathBuf>, Refusal>) -> String {
    match refusal {
        Err(Refusal::SetByEnvironment(refused)) => refused.message,
        other => panic!("not set by the environment: {other:?}"),
    }
}

fn rejected(refusal: Result<Vec<PathBuf>, Refusal>) -> String {
    match refusal {
        Err(Refusal::Rejected(refused)) => refused.message,
        other => panic!("not rejected: {other:?}"),
    }
}

#[test]
fn s2_7_a_staged_edit_writes_only_the_staged_file() {
    let home = Home::new("only-next", BASE);
    let staged = home.stage(&base(2)).unwrap();
    assert_eq!(staged, [home.next()]);
    assert_eq!(home.file_text(), BASE);
    let next = fs::read_to_string(home.next()).unwrap();
    assert_eq!(
        next,
        BASE.replace("max_loaded_models = 1", "max_loaded_models = 2")
    );
    assert!(!home.store.next_file().exists());
    assert!(!home.store.file().exists());
    // Staging again replaces it.
    home.stage(&base(3)).unwrap();
    assert!(
        fs::read_to_string(home.next())
            .unwrap()
            .contains("max_loaded_models = 3")
    );
    drop(home.scratch);
}

#[test]
fn s2_13_a_typed_key_is_staged_encrypted_and_readable_once_applied() {
    let home = Home::new("typed-key", BASE);
    let mut config = base(1);
    config["hf"] = json!({"token": "hf_typed_marker_token_0001"});
    let staged = home.stage(&config).unwrap();
    assert_eq!(staged, [home.next(), home.store.next_file()]);
    let next = fs::read_to_string(home.next()).unwrap();
    assert!(!next.contains("hf_typed_marker"), "{next}");
    let sealed = fs::read_to_string(home.store.next_file()).unwrap();
    assert!(!sealed.contains("hf_typed_marker"), "{sealed}");
    // Read as a store, the staged one gives the key back (S-2.9 a moves it).
    let as_store = Store::new(home.store.next_file(), home.places.key_file());
    assert_eq!(
        as_store.read().value("hf.token"),
        Some("hf_typed_marker_token_0001")
    );
    // Staged again with "***", the staged key is kept; reverted, both go.
    config["hf"]["token"] = json!("***");
    home.stage(&config).unwrap();
    let as_store = Store::new(home.store.next_file(), home.places.key_file());
    assert_eq!(
        as_store.read().value("hf.token"),
        Some("hf_typed_marker_token_0001")
    );
    let reverted = files::revert(&home.settings_file, &home.store).unwrap();
    assert_eq!(reverted, [home.next(), home.store.next_file()]);
    assert!(!home.next().exists() && !home.store.next_file().exists());
    assert_eq!(
        files::revert(&home.settings_file, &home.store).unwrap(),
        Vec::<PathBuf>::new()
    );
    drop(home.scratch);
}

#[test]
fn s2_7_refusals_come_in_the_spec_order() {
    let home = Home::new("order", BASE);
    let mut config = base(0);
    config["local"]["max_loaded_models"] = json!(-1);
    config["server"]["bind"] = json!("0.0.0.0:1");
    config["hf"] = json!({"cache_dir": "C:/elsewhere", "token": "hf_new_token_here"});
    config["active_profile"] = json!("default");
    let env = [("HF_HOME", "C:/hf-home"), ("HF_TOKEN", "hf_from_variable")];
    let message = rejected(home.stage_with(&config, &env));
    assert!(message.ends_with("1 problem(s): active_profile is not a setting: the profile is chosen with POST /admin/switch-profile"), "{message}");
    config.as_object_mut().unwrap().remove("active_profile");
    assert_eq!(
        rejected(home.stage_with(&config, &env)),
        "these settings can only be changed by editing gateway.toml: server.bind"
    );
    config["server"]["bind"] = json!("127.0.0.1:0");
    assert_eq!(
        by_environment(home.stage_with(&config, &env)),
        "The Hugging Face cache location is set by the environment variable HF_HOME."
    );
    config["hf"].as_object_mut().unwrap().remove("cache_dir");
    assert_eq!(
        by_environment(home.stage_with(&config, &env)),
        "The Hugging Face token is set by the environment variable HF_TOKEN."
    );
    config["hf"].as_object_mut().unwrap().remove("token");
    let message = rejected(home.stage_with(&config, &env));
    assert!(message.starts_with("in config file "), "{message}");
    assert!(message.contains("local.max_loaded_models"), "{message}");
    // Nothing was staged by any refusal.
    assert!(!home.next().exists() && !home.store.next_file().exists());
    drop(home.scratch);
}

#[test]
fn s2_4_every_problem_is_in_one_refusal() {
    let home = Home::new("every", BASE);
    let mut config = base(1);
    config["timeouts"] = json!({"load_stall_seconds": 0, "keepalive_seconds": 0});
    config["endpoint"] = json!([{"id": "e", "protocol": "openai", "base_url": "https://x.example", "api_key": "***"}]);
    let message = rejected(home.stage(&config));
    assert!(message.contains("3 problem(s)"), "{message}");
    assert!(
        message.contains("timeouts.load_stall_seconds must be at least 1"),
        "{message}"
    );
    assert!(
        message.contains("timeouts.keepalive_seconds must be at least 1"),
        "{message}"
    );
    assert!(
        message.contains("endpoint.e.api_key: there is no saved key to keep"),
        "{message}"
    );
    drop(home.scratch);
}

#[test]
fn s11_16_a_changed_list_reports_a_path_problem_once() {
    if !cfg!(windows) {
        // Only Windows reads `//server/share` as another computer.
        return;
    }
    let home = Home::new("once", BASE);
    let mut config = base(1);
    config["local_model"] = json!([{
        "name": "m",
        "source": home.scratch.join("m.gguf").to_string_lossy(),
        "extra_args": ["--lora", "//server/share/a.gguf"]
    }]);
    let message = rejected(home.stage(&config));
    assert!(message.contains("1 problem(s)"), "{message}");
    drop(home.scratch);
}

#[test]
fn s2_17_a_changed_cache_gets_the_staged_checks_only() {
    let home = Home::new("cache", BASE);
    let mut config = base(1);
    config["hf"] = json!({"cache_dir": "relative/hub"});
    assert_eq!(
        rejected(home.stage(&config)),
        format!(
            "in config file {}: 1 problem(s): The Hugging Face cache folder must be an absolute path.",
            home.settings_file.display()
        )
    );
    // Inside the models folder (the default under `<home>/.runvil`): S-2.20.
    let inside = home.scratch.join(".runvil").join("models");
    fs::create_dir(&inside).unwrap();
    config["hf"]["cache_dir"] = json!(inside.join("hub").to_string_lossy());
    let message = rejected(home.stage(&config));
    assert!(message.contains("local.model_storage_dir ("), "{message}");
    assert!(message.contains("overlap"), "{message}");
    drop(home.scratch);
}

#[test]
fn s10_32_a_staged_profile_over_the_limit_is_accepted() {
    let home = Home::new("profile", BASE);
    let mut config = base(1);
    let source = |name: &str| home.scratch.join(name).to_string_lossy().into_owned();
    config["local_model"] = json!([
        {"name": "a", "source": source("a.gguf")},
        {"name": "b", "source": source("b.gguf")}
    ]);
    config["profile"] = json!([{"name": "both", "models": ["a", "b"]}]);
    home.stage(&config).unwrap();
    drop(home.scratch);
}

#[test]
fn s2_7_a_failed_write_keeps_the_earlier_staged_edit() {
    let home = Home::new("failed-write", BASE);
    fs::write(home.store.next_file(), "# the earlier staged keys\n").unwrap();
    // A folder where the staged file goes: it cannot be replaced.
    fs::create_dir(home.next()).unwrap();
    let mut config = base(1);
    config["hf"] = json!({"token": "hf_typed_but_not_staged"});
    assert!(matches!(home.stage(&config), Err(Refusal::NotWritten(_))));
    assert_eq!(
        fs::read_to_string(home.store.next_file()).unwrap(),
        "# the earlier staged keys\n"
    );
    fs::remove_dir(home.next()).unwrap();
    drop(home.scratch);
}

#[test]
fn s2_8_review_and_dirty_after_staging() {
    let home = Home::new("review", BASE);
    let state_file = home.scratch.join(".runvil").join("gateway.state.toml");
    fs::write(&state_file, "active_profile = \"default\"\n").unwrap();
    let running: toml::Table = BASE.parse().unwrap();
    let settings = std::collections::BTreeMap::new();
    let review = || {
        review::pending(&Review {
            settings_file: &home.settings_file,
            store: &home.store,
            state_file: &state_file,
            running: &running,
            settings: &settings,
            running_profile: None,
        })
        .unwrap()
    };
    let nothing = review();
    assert!(!nothing.pending && nothing.config.is_none() && nothing.changes.is_empty());
    assert_eq!(nothing.profile.active_profile.as_deref(), Some("default"));
    let clean = review::dirty(&home.settings_file, &home.store).unwrap();
    assert!(!clean.dirty && clean.files.is_empty() && clean.sections.is_empty());
    let mut config = base(2);
    config["hf"] = json!({"token": "hf_typed_review_token"});
    home.stage(&config).unwrap();
    let staged = review();
    // The token is used from the next request (S-2.25); the other change
    // waits for the next load.
    assert!(staged.pending && !staged.restart_required);
    let shown = serde_json::to_string(&staged).unwrap();
    assert!(!shown.contains("hf_typed_review_token"), "{shown}");
    assert_eq!(staged.config.as_ref().unwrap()["hf"]["token"], "***");
    let paths: Vec<&str> = staged.changes.iter().map(|row| row.path.as_str()).collect();
    assert_eq!(paths, ["local.max_loaded_models", "hf.token"]);
    let dirty = review::dirty(&home.settings_file, &home.store).unwrap();
    assert!(dirty.dirty);
    assert_eq!(
        dirty.files,
        [
            home.settings_file.display().to_string(),
            home.store.file().display().to_string()
        ]
    );
    assert_eq!(dirty.sections, ["hf", "local"]);
    // A staged file that is not TOML cannot be read.
    fs::write(home.next(), "not = [toml").unwrap();
    assert!(review::dirty(&home.settings_file, &home.store).is_err());
    drop(home.scratch);
}

#[test]
fn s2_7_malformed_bodies_are_refused() {
    let home = Home::new("malformed", BASE);
    let var = |_: &str| None;
    let var_os = |_: &str| None;
    let place = Place {
        settings_file: &home.settings_file,
        store: &home.store,
        places: &home.places,
        var: &var,
        var_os: &var_os,
        deadline: None,
    };
    for body in [&b"not json"[..], b"[1]", b"{}", b"{\"config\": 1}"] {
        assert!(matches!(stage(&place, body), Err(Refusal::Malformed(_))));
    }
    drop(home.scratch);
}

#[test]
fn s2_7_a_read_sent_back_unchanged_stages_the_same_file() {
    // A saved token and no `[hf]` in the file: `GET /admin/config` shows
    // `hf.token` as "***"; sent back as it is, the staged file is the file
    // on disk (no empty `[hf]`), with no keys staged and no changes.
    let home = Home::new("unchanged", BASE);
    home.store.save("hf.token", "hf_saved_token_0123").unwrap();
    let mut config = base(1);
    config["hf"] = json!({"token": "***"});
    fs::write(
        home.next(),
        BASE.replace("max_loaded_models = 1", "max_loaded_models = 5"),
    )
    .unwrap();
    assert_eq!(home.stage(&config).unwrap(), [home.next()]);
    assert_eq!(fs::read_to_string(home.next()).unwrap(), BASE);
    assert!(!home.store.next_file().exists());
    let running: toml::Table = BASE.parse().unwrap();
    let settings = std::collections::BTreeMap::new();
    let state_file = home.scratch.join(".runvil").join("gateway.state.toml");
    let pending = review::pending(&Review {
        settings_file: &home.settings_file,
        store: &home.store,
        state_file: &state_file,
        running: &running,
        settings: &settings,
        running_profile: None,
    })
    .unwrap();
    assert!(pending.pending && pending.changes.is_empty(), "{pending:?}");
    drop(home.scratch);
}

#[test]
fn s2_20_an_overlap_is_reported_with_other_problems() {
    let home = Home::new("overlap-and-more", BASE);
    let mut config = base(1);
    let cache = home.scratch.join(".runvil").join("models").join("hub");
    fs::create_dir_all(cache.parent().unwrap()).unwrap();
    config["hf"] = json!({"cache_dir": cache.to_string_lossy()});
    config["timeouts"] = json!({"load_stall_seconds": 0});
    let message = rejected(home.stage(&config));
    assert!(message.contains("2 problem(s)"), "{message}");
    assert!(message.contains("overlap"), "{message}");
    assert!(
        message.contains("timeouts.load_stall_seconds must be at least 1"),
        "{message}"
    );
    drop(home.scratch);
}

#[test]
fn s2_7_a_request_past_its_time_limit_stages_nothing() {
    let home = Home::new("late", BASE);
    let var = |_: &str| None;
    let var_os = |_: &str| None;
    let body = serde_json::to_vec(&json!({"config": base(2)})).unwrap();
    let place = Place {
        settings_file: &home.settings_file,
        store: &home.store,
        places: &home.places,
        var: &var,
        var_os: &var_os,
        deadline: Some(std::time::Instant::now()),
    };
    assert_eq!(stage(&place, &body), Err(Refusal::Late));
    assert!(!home.next().exists());
    drop(home.scratch);
}

#[test]
fn s2_7_staged_keys_without_their_staged_file_are_stale() {
    let home = Home::new("stale-keys", BASE);
    let mut config = base(2);
    config["hf"] = json!({"token": "hf_typed_stale_check"});
    home.stage(&config).unwrap();
    // The settings edit staged again by hand-made mischief: the record no
    // longer names it, so it is incomplete; dirty still says so (it checks
    // nothing, S-2.8), and nothing is deleted.
    fs::write(home.next(), BASE.replace('1', "3")).unwrap();
    let dirty = review::dirty(&home.settings_file, &home.store).unwrap();
    assert_eq!(dirty.files, [home.settings_file.display().to_string()]);
    assert!(home.store.next_file().exists());
    // Alone, they are not staged at all, and a review removes them.
    fs::remove_file(home.next()).unwrap();
    let dirty = review::dirty(&home.settings_file, &home.store).unwrap();
    assert!(!dirty.dirty, "{dirty:?}");
    assert!(home.store.next_file().exists());
    let running: toml::Table = BASE.parse().unwrap();
    let settings = std::collections::BTreeMap::new();
    let state_file = home.scratch.join(".runvil").join("gateway.state.toml");
    let pending = review::pending(&Review {
        settings_file: &home.settings_file,
        store: &home.store,
        state_file: &state_file,
        running: &running,
        settings: &settings,
        running_profile: None,
    })
    .unwrap();
    assert!(!pending.pending);
    assert!(!home.store.next_file().exists());
    drop(home.scratch);
}

#[test]
fn s2_7_stars_are_never_written_as_a_key() {
    let staged: toml::Table = "[hf]
token = \"***\"
[[endpoint]]
id = \"e\"
api_key = \"***\"
[server]
api_key = \"real\"
"
    .parse()
    .unwrap();
    assert_eq!(
        star_keys(&staged).messages(),
        [
            "endpoint.e.api_key: \"***\" stands for a key and is never written as one; send the key itself, or \"***\" only where a key is kept",
            "hf.token: \"***\" stands for a key and is never written as one; send the key itself, or \"***\" only where a key is kept",
        ]
    );
}
