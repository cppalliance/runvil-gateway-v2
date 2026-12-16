//! A test's own home for the apply tests, with a settings file in
//! `<home>/.runvil`, staging through the real staging code.

use crate::llama::scratch::Scratch;
use crate::progress::Progress;
use crate::settings::apply as write;
use crate::settings::apply::Applied;
use crate::settings::apply::Flow;
use crate::settings::apply::Job;
use crate::settings::apply::Point;
use crate::settings::apply::Refusal;
use crate::settings::apply::apply;
use crate::settings::stage;
use crate::settings::stage::Place;
use crate::settings::stage::files;
use crate::settings::stage::review;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Pending;
use crate::settings::stage::review::Review;
use crate::startup::places::HOME_VARIABLE;
use crate::startup::places::Places;
use gateway_platform::Secrets;
use gateway_secrets::RawSecret as Raw;
use gateway_secrets::SecretStore as Store;
use serde_json::Value;
use serde_json::json;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
/// A file with a key, a comment and a hand layout.
pub(crate) const BASE: &str = "# The owner's settings.\nconfig-version = 0\n\n[server]\nbind = \"127.0.0.1:0\"   # loopback only\napi_key = \"apply-test-key-0123\"\n\n[local]\nmax_loaded_models = 1 # one at a time\n";

/// A typed Hugging Face token.
pub(crate) const TOKEN: &str = "hf_apply_marker_token_0001";

/// [`BASE`] as `GET /admin/config` shows it, with `max_loaded_models` set
/// to `count`.
pub(crate) fn base(count: u32) -> Value {
    json!({
        "config-version": 0,
        "server": {"bind": "127.0.0.1:0", "api_key": "***"},
        "local": {"max_loaded_models": count}
    })
}

/// The files of a home, to compare states.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Files {
    pub(crate) settings: Option<Vec<u8>>,
    /// The saved keys, none when there is no store.
    pub(crate) store: Result<Vec<Raw>, String>,
    pub(crate) next: Option<Vec<u8>>,
    pub(crate) next_store: Option<Vec<u8>>,
    pub(crate) previous: bool,
}

pub(crate) struct Home {
    pub(crate) scratch: Scratch,
    pub(crate) settings_file: PathBuf,
    pub(crate) store: Store,
    pub(crate) places: Places,
    pub(crate) progress: Progress,
    pub(crate) secrets: Secrets,
}

impl Home {
    pub(crate) fn new(test: &str, written: &str) -> Self {
        let scratch = Scratch::new(&format!("apply-{test}"));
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
            progress: Progress::new(),
            secrets: Secrets::default(),
        }
    }

    /// Stages `config` with the environment `vars`.
    pub(crate) fn stage_with(&self, config: &Value, vars: &[(&str, &str)]) {
        let var = |name: &str| {
            vars.iter()
                .find(|(found, _)| *found == name)
                .map(|(_, value)| (*value).to_owned())
        };
        let var_os = |name: &str| var(name).map(OsString::from);
        let body = serde_json::to_vec(&json!({"config": config})).unwrap();
        stage::stage(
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
        .unwrap();
    }

    pub(crate) fn stage(&self, config: &Value) {
        self.stage_with(config, &[]);
    }

    /// Runs `work` with this home's place, in an empty environment.
    pub(crate) fn with_place<T>(&self, work: impl FnOnce(&Place<'_>) -> T) -> T {
        let var = |_: &str| None;
        let var_os = |_: &str| None;
        work(&Place {
            settings_file: &self.settings_file,
            store: &self.store,
            places: &self.places,
            var: &var,
            var_os: &var_os,
            deadline: None,
        })
    }

    /// Stages `config` for `caller`.
    pub(crate) fn stage_by(
        &self,
        config: &Value,
        caller: &By,
    ) -> Result<Vec<PathBuf>, stage::Refusal> {
        let body = serde_json::to_vec(&json!({"config": config})).unwrap();
        self.with_place(|place| stage::stage_as(place, &body, caller))
    }

    /// Runs `work` with a review of this home, [`BASE`] running with no
    /// profile.
    pub(crate) fn with_review<T>(&self, work: impl FnOnce(&Review<'_>) -> T) -> T {
        let running: toml::Table = BASE.parse().unwrap();
        let settings = std::collections::BTreeMap::new();
        let state_file = self.settings_file.with_file_name("gateway.state.toml");
        work(&Review {
            settings_file: &self.settings_file,
            store: &self.store,
            state_file: &state_file,
            running: &running,
            settings: &settings,
            running_profile: None,
        })
    }

    /// The review now.
    pub(crate) fn review(&self) -> Pending {
        self.with_review(|review| review::pending(review).unwrap())
    }

    /// Applies the staged edit; the settings it gives, saved keys read again.
    pub(crate) fn applied_settings(&self) -> Option<crate::settings::Settings> {
        let var = |_: &str| None;
        let var_os = |_: &str| None;
        let job = Job {
            place: Place {
                settings_file: &self.settings_file,
                store: &self.store,
                places: &self.places,
                var: &var,
                var_os: &var_os,
                deadline: None,
            },
            progress: &self.progress,
            secrets: &self.secrets,
            cancelled: &|| false,
            running: None,
        };
        apply(&job, &write::go).unwrap().settings
    }

    /// Applies with `hook`, `cancelled` and the time limit `deadline`.
    pub(in crate::settings) fn apply_as(
        &self,
        hook: &dyn Fn(Point) -> Flow,
        cancelled: &dyn Fn() -> bool,
        deadline: Option<std::time::Instant>,
    ) -> Result<Applied, Refusal> {
        let var = |_: &str| None;
        let var_os = |_: &str| None;
        apply(
            &Job {
                place: Place {
                    settings_file: &self.settings_file,
                    store: &self.store,
                    places: &self.places,
                    var: &var,
                    var_os: &var_os,
                    deadline,
                },
                progress: &self.progress,
                secrets: &self.secrets,
                cancelled,
                running: None,
            },
            hook,
        )
        .map(|outcome| outcome.applied)
    }

    pub(in crate::settings) fn apply_with(
        &self,
        hook: &dyn Fn(Point) -> Flow,
    ) -> Result<Applied, Refusal> {
        self.apply_as(hook, &|| false, None)
    }

    pub(in crate::settings) fn apply(&self) -> Result<Applied, Refusal> {
        self.apply_with(&write::go)
    }

    pub(crate) fn next(&self) -> PathBuf {
        files::next_file(&self.settings_file)
    }

    pub(crate) fn files(&self) -> Files {
        let read = |path: &PathBuf| fs::read(path).ok();
        Files {
            settings: read(&self.settings_file),
            store: self.store.raw().map_err(|e| e.to_string()),
            next: read(&self.next()),
            next_store: read(&self.store.next_file()),
            previous: self.store.previous_file().exists(),
        }
    }

    /// Places `text` as the staged file by hand, recorded as made from the
    /// settings file as it is now.
    pub(crate) fn place_next(&self, text: &str) {
        fs::write(self.next(), text).unwrap();
        let keys = fs::read(self.store.next_file()).ok();
        let keys = files::keys_digest(keys.as_deref());
        let base = files::base_text((text, &self.text(), &keys), None, None, None);
        fs::write(files::base_file(&self.settings_file), base).unwrap();
    }

    pub(crate) fn text(&self) -> String {
        fs::read_to_string(&self.settings_file).unwrap()
    }
}
