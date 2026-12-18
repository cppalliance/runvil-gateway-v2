//! Every folder and file the Gateway uses, worked out from its environment
//! and, for the folders the settings place, its settings.
//!
//! The contract's layout: the state
//! folder `<home>/.runvil` holds the default `gateway.toml` and its
//! companions, `run` (the discovery file and locks), `logs` (`gateway.log`
//! and one log per model server start) and `runtime`. The cache root
//! `[local] cache_dir` (`<home>/.runvil` by default) holds the program's
//! `llama.cpp`; the models folder is `[local] model_storage_dir`
//! (`<cache_dir>/models` by default). The Hugging Face cache is read only.
//!
//! Files made inside a listed folder (rotated logs, a discovery file before
//! it is renamed into place) are worked out here too, so the safeguard's
//! check of their folder covers them.

use crate::startup::config_file;
use crate::startup::config_file::Candidates;
use std::ffi::OsString;
use std::fmt;
use std::path::Path;
use std::path::PathBuf;
/// The parts of `path` as compared for S-2.20: `.` and `..` worked out
/// from the text, in lower case on Windows.
fn compared_parts(path: &Path) -> Vec<String> {
    gateway_platform::PathPolicy::folded(path)
        .components()
        .map(|part| {
            let text = part.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

/// The variable that names the home folder.
pub(crate) const HOME_VARIABLE: &str = if cfg!(windows) { "USERPROFILE" } else { "HOME" };

/// One place the Gateway would use: what it is, and where.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(debug_assertions),
    expect(dead_code, reason = "only the test safeguard lists the places")
)]
pub(crate) struct Place {
    /// What the place is, in words, for messages.
    pub(crate) name: &'static str,
    /// Where it is, as worked out from the environment.
    pub(crate) path: PathBuf,
}

/// Every folder and file the Gateway uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Places {
    /// `<home>`, from `USERPROFILE` (`HOME` elsewhere).
    pub(crate) home: PathBuf,
    /// `<home>/.runvil`, the state folder.
    pub(crate) state_dir: PathBuf,
    /// `<home>/.runvil/run`, the run folder.
    pub(crate) run_dir: PathBuf,
    /// `<run>/gateway.json`.
    pub(crate) discovery_file: PathBuf,
    /// `<run>/gateway.instance.lock`.
    pub(crate) instance_lock: PathBuf,
    /// `<run>/gateway.json.lock`.
    pub(crate) launch_lock: PathBuf,
    /// `<home>/.runvil/logs`, also the model servers' log files.
    pub(crate) logs_dir: PathBuf,
    /// `<home>/.runvil/logs/gateway.log`.
    pub(crate) log_file: PathBuf,
    /// The settings file: until [`Places::with_settings_file`], the
    /// default `<home>/.runvil/gateway.toml`.
    pub(crate) settings_file: PathBuf,
    /// The places passed over without a look while choosing the settings
    /// file, for the log.
    pub(crate) passed_over: Vec<PathBuf>,
    /// `<home>/.runvil/runtime`; saved conversations go to its
    /// `llama-slots`.
    pub(crate) runtime_dir: PathBuf,
    /// `<cache_dir>/llama.cpp`, the llama.cpp install.
    pub(crate) llama_dir: PathBuf,
    /// `<model_storage_dir>`, the models folder.
    pub(crate) models_dir: PathBuf,
    /// The Hugging Face cache: `[hf] cache_dir`, else
    /// `HF_HUB_CACHE`, else `<HF_HOME>/hub`, else
    /// `<home>/.cache/huggingface/hub`.
    pub(crate) hf_cache: PathBuf,
    /// The scan folders of `[local] scan_dirs`, as the settings
    /// place them; none until [`Places::with_folders`].
    pub(crate) scan_dirs: Vec<PathBuf>,
    /// Other apps' folders: LM Studio's, Ollama's and Hermes' (S-19.10,
    /// S-19.11, S-19.13), only ever read.
    pub(crate) others: Others,
    /// The `--scan-dir` folders of this run as typed.
    pub(crate) scan_dir_args: Vec<String>,
    /// The folder a relative `--scan-dir` folder is read from: the working
    /// folder the Gateway was started in.
    pub(crate) working_dir: PathBuf,
    /// The folders the cache variables name, only ever read:
    /// each one set, in `crate::library::caches::rows::VARIABLES`' order.
    pub(crate) cache_folders: Vec<PathBuf>,
    /// The chat template files the entries name, as written:
    /// only the model servers read them; none until
    /// [`Places::with_template_files`].
    pub(crate) template_files: Vec<PathBuf>,
}

/// The environment does not say where the home folder is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NoHome;

impl fmt::Display for NoHome {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "the home folder is unknown: the {HOME_VARIABLE} environment variable is not set"
        )
    }
}

/// The folders the settings place, as the settings give
/// them; `None` for a setting left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Placed {
    /// `[local] cache_dir`.
    pub(crate) cache_dir: Option<PathBuf>,
    /// `[local] model_storage_dir`.
    pub(crate) model_storage_dir: Option<PathBuf>,
    /// `[hf] cache_dir`.
    pub(crate) hf_cache: Option<PathBuf>,
    /// `[local] scan_dirs`' folders, in order.
    pub(crate) scan_dirs: Vec<PathBuf>,
}

/// `path` with `.next` added to its name: a staged edit's file.
fn with_next(path: &Path) -> PathBuf {
    with_ending(path, ".next")
}

/// `path` with `ending` added to its name.
fn with_ending(path: &Path, ending: &str) -> PathBuf {
    let mut name = path.file_name().map_or_else(OsString::new, OsString::from);
    name.push(ending);
    path.with_file_name(name)
}

/// The Hugging Face cache when the settings name none:
/// `HF_HUB_CACHE`, else `<HF_HOME>/hub`, else `<home>/.cache/huggingface/hub`,
/// the variables read through `var` (empty counts as not set).
pub(crate) fn default_hf_cache(home: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> PathBuf {
    let set = |name: &str| {
        var(name)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    };
    set("HF_HUB_CACHE")
        .or_else(|| set("HF_HOME").map(|hf_home| hf_home.join("hub")))
        .unwrap_or_else(|| home.join(".cache").join("huggingface").join("hub"))
}

impl Places {
    /// Works out every place from the environment, read through `var`, with
    /// the settings' folders at their defaults.
    ///
    /// An empty variable counts as not set.
    pub(crate) fn from_env(var: impl Fn(&str) -> Option<OsString>) -> Result<Self, NoHome> {
        let set = |name: &str| {
            var(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let home = set(HOME_VARIABLE).ok_or(NoHome)?;
        let state_dir = home.join(".runvil");
        let run_dir = state_dir.join("run");
        let logs_dir = state_dir.join("logs");
        let hf_cache = default_hf_cache(&home, &var);
        let others = Others::from_env(&home, &var);
        Ok(Self {
            discovery_file: run_dir.join("gateway.json"),
            instance_lock: run_dir.join("gateway.instance.lock"),
            launch_lock: run_dir.join("gateway.json.lock"),
            log_file: logs_dir.join("gateway.log"),
            settings_file: state_dir.join(config_file::FILE_NAME),
            passed_over: Vec::new(),
            runtime_dir: state_dir.join("runtime"),
            llama_dir: state_dir.join("llama.cpp"),
            models_dir: state_dir.join("models"),
            home,
            state_dir,
            run_dir,
            logs_dir,
            hf_cache,
            scan_dirs: Vec::new(),
            others,
            scan_dir_args: Vec::new(),
            working_dir: PathBuf::new(),
            cache_folders: crate::library::caches::measure::VARIABLES
                .iter()
                .filter_map(|name| {
                    var(name)
                        .filter(|value| !value.to_string_lossy().trim().is_empty())
                        .map(PathBuf::from)
                })
                .collect(),
            template_files: Vec::new(),
        })
    }

    /// These places with the chat template files `files`.
    #[must_use]
    pub(crate) fn with_template_files(mut self, files: Vec<PathBuf>) -> Self {
        self.template_files = files;
        self
    }

    /// These places with the `--scan-dir` folders `args` as typed, a
    /// relative one read from `working_dir`.
    #[must_use]
    pub(crate) fn with_scan_dir_args(mut self, args: Vec<String>, working_dir: PathBuf) -> Self {
        self.scan_dir_args = args;
        self.working_dir = working_dir;
        self
    }

    /// The `--scan-dir` folders, each as typed (surrounding spaces removed)
    /// with where it leads (`~` the home folder, a relative one read from
    /// the working folder), or the refusal of S-19.16's steps 1 to 3, judged
    /// before any file call.
    pub(crate) fn command_line_scan_dirs(&self) -> Vec<(String, Result<PathBuf, String>)> {
        use crate::library::disk::scan::COMMAND_LINE;
        use gateway_platform::PathPolicy;
        self.scan_dir_args
            .iter()
            .map(|text| {
                let text = text.trim();
                let leads = PathPolicy::check_scan_dir_early(text, Some(COMMAND_LINE))
                    .map(|()| {
                        PathPolicy::folded(
                            &self
                                .working_dir
                                .join(PathPolicy::expand_tilde(text, &self.home)),
                        )
                    })
                    .map_err(|error| error.to_string());
                (text.to_owned(), leads)
            })
            .collect()
    }

    /// Where C-12.1 looks for the settings file, given `--config`'s value
    /// and the environment.
    pub(crate) fn settings_candidates(
        &self,
        command_line: Option<PathBuf>,
        var: impl Fn(&str) -> Option<OsString>,
    ) -> Candidates {
        Candidates::from_env(
            command_line,
            var,
            self.state_dir.join(config_file::FILE_NAME),
        )
    }

    /// These places with the settings file at `path`.
    #[must_use]
    pub(crate) fn with_settings_file(mut self, path: PathBuf) -> Self {
        self.settings_file = path;
        self
    }

    /// These places with `passed_over`, the places passed over while
    /// choosing the settings file.
    #[must_use]
    pub(crate) fn with_passed_over(mut self, passed_over: Vec<PathBuf>) -> Self {
        self.passed_over = passed_over;
        self
    }

    /// These places with the folders the settings place: the
    /// llama.cpp install in `<cache_dir>/llama.cpp`, the models in
    /// `model_storage_dir` (else `<cache_dir>/models`), and the Hugging Face
    /// cache when `[hf] cache_dir` names one, and the scan folders.
    #[must_use]
    pub(crate) fn with_folders(mut self, placed: &Placed) -> Self {
        let cache_dir = placed
            .cache_dir
            .clone()
            .unwrap_or_else(|| self.state_dir.clone());
        self.llama_dir = cache_dir.join("llama.cpp");
        self.models_dir = placed
            .model_storage_dir
            .clone()
            .unwrap_or_else(|| cache_dir.join("models"));
        if let Some(hf_cache) = &placed.hf_cache {
            self.hf_cache.clone_from(hf_cache);
        }
        self.scan_dirs.clone_from(&placed.scan_dirs);
        self
    }

    /// S-2.20's problems: the models folder or the llama.cpp folder is the
    /// Hugging Face cache, inside it or holds it, compared from the text
    /// (`..` worked out, letter case ignored on Windows); none when the
    /// cache is refused by S-2.18 or S-2.19 (the system's variables read
    /// through `var`), which is then never read.
    pub(crate) fn overlaps(&self, var: &dyn Fn(&str) -> Option<OsString>) -> Vec<String> {
        self.overlapping(var)
            .into_iter()
            .map(|(_, problem)| problem)
            .collect()
    }

    /// [`Places::overlaps`], each problem with the `[local]` key of the
    /// folder that overlaps the cache.
    pub(crate) fn overlapping(
        &self,
        var: &dyn Fn(&str) -> Option<OsString>,
    ) -> Vec<(&'static str, String)> {
        if !crate::library::disk::hf_cache::readable(&self.hf_cache, var) {
            return Vec::new();
        }
        let cache = compared_parts(&self.hf_cache);
        [
            ("model_storage_dir", &self.models_dir),
            ("cache_dir", &self.llama_dir),
        ]
        .into_iter()
        .filter(|(_, folder)| {
            let folder = compared_parts(folder);
            folder.starts_with(&cache) || cache.starts_with(&folder)
        })
        .map(|(key, folder)| {
            let problem = format!(
                "local.{key} ({}) and the Hugging Face cache ({}) overlap; the Gateway deletes files in its own folders, so they must be separate folders",
                folder.display(),
                self.hf_cache.display()
            );
            (key, problem)
        })
        .collect()
    }

    /// Every place, named, in a fixed order: the program's own, the scan
    /// folders (`--scan-dir` ones too), other apps' folders, the folders
    /// the cache variables name, then the chat template files.
    #[cfg_attr(
        not(debug_assertions),
        expect(dead_code, reason = "only the test safeguard lists the places")
    )]
    pub(crate) fn all(&self) -> Vec<Place> {
        let place = |name, path: &PathBuf| Place {
            name,
            path: path.clone(),
        };
        let mut all = vec![
            place("home folder", &self.home),
            place("state folder", &self.state_dir),
            place("run folder", &self.run_dir),
            place("discovery file", &self.discovery_file),
            place("instance lock", &self.instance_lock),
            place("launch lock", &self.launch_lock),
            place("logs folder", &self.logs_dir),
            place("log file", &self.log_file),
            place("settings file", &self.settings_file),
            place("saved keys file", &self.secrets_file()),
            place("secret key file", &self.key_file()),
            place("staged settings file", &with_next(&self.settings_file)),
            place("staged saved keys file", &with_next(&self.secrets_file())),
            place(
                "staged edit's record of the settings file",
                &with_ending(&self.settings_file, ".next.base"),
            ),
            place(
                "saved keys kept while applying",
                &with_ending(&self.secrets_file(), ".previous"),
            ),
            place("change log", &self.config_log()),
            place("named API keys file", &self.api_keys_file()),
            place("cloudflared folder", &self.cloudflared_dir()),
            place("runtime folder", &self.runtime_dir),
            place("llama.cpp folder", &self.llama_dir),
            place("speech runtime folder", &self.whisper_dir()),
            place("models folder", &self.models_dir),
            place("Hugging Face cache", &self.hf_cache),
        ];
        all.extend(self.scan_dirs.iter().map(|path| place("scan folder", path)));
        all.extend(
            self.command_line_scan_dirs()
                .into_iter()
                .filter(|(text, _)| gateway_platform::PathPolicy::check_scan_dir_late(text).is_ok())
                .filter_map(|(_, leads)| leads.ok())
                .map(|path| place("scan folder named with --scan-dir", &path)),
        );
        all.extend(self.others.places());
        all.extend(
            self.cache_folders
                .iter()
                .map(|path| place("cache folder", path)),
        );
        all.extend(
            self.template_files
                .iter()
                .map(|path| place("chat template file", path)),
        );
        all
    }
}

impl Places {
    /// `gateway.log.<n>`, the log of the `n`-th previous run, in
    /// the logs folder.
    pub(crate) fn rotated_log(&self, n: usize) -> PathBuf {
        self.logs_dir.join(format!("gateway.log.{n}"))
    }

    /// `gateway.json.<pid>-<counter>.rv-tmp`, a new discovery file before it
    /// is renamed into place, in the run folder.
    #[cfg(test)]
    pub(crate) fn discovery_temp(&self, pid: u32, counter: u64) -> PathBuf {
        self.run_dir
            .join(format!("gateway.json.{pid}-{counter}.rv-tmp"))
    }

    /// `<settings file>.<pid>.rv-tmp`, a first-run file (the settings or the
    /// saved profile selection) before it is linked into place, beside it.
    pub(crate) fn first_run_temp(path: &Path, pid: u32) -> PathBuf {
        let mut name = path.file_name().map_or_else(OsString::new, OsString::from);
        name.push(format!(".{pid}.rv-tmp"));
        path.with_file_name(name)
    }

    /// `<stem>.state.toml` beside the settings file, the saved profile
    /// selection.
    pub(crate) fn state_file(&self) -> PathBuf {
        let mut name = self
            .settings_file
            .file_stem()
            .map_or_else(OsString::new, OsString::from);
        name.push(".state.toml");
        self.settings_file.with_file_name(name)
    }

    /// `<stem>.secrets.toml` beside the settings file, the keys saved from
    /// the Settings page.
    pub(crate) fn secrets_file(&self) -> PathBuf {
        let mut name = self
            .settings_file
            .file_stem()
            .map_or_else(OsString::new, OsString::from);
        name.push(".secrets.toml");
        self.settings_file.with_file_name(name)
    }

    /// `<home>/.runvil/secret.key`, the key that encrypts the saved keys.
    pub(crate) fn key_file(&self) -> PathBuf {
        self.state_dir.join(gateway_secrets::SECRET_KEY_FILE)
    }

    /// `llama.cpp.<purpose>`, one of the llama.cpp install's three working
    /// folders beside it: `download`, `staging` or `rollback`.
    pub(crate) fn llama_work_dir(&self, purpose: &str) -> PathBuf {
        let mut name = self
            .llama_dir
            .file_name()
            .map_or_else(OsString::new, OsString::from);
        name.push(format!(".{purpose}"));
        self.llama_dir.with_file_name(name)
    }

    /// `test-opened-urls.txt`, where test builds record each URL they would
    /// have opened in a browser instead of opening it, in
    /// the state folder.
    #[cfg(debug_assertions)]
    pub(crate) fn opened_urls(&self) -> PathBuf {
        self.state_dir.join("test-opened-urls.txt")
    }

    /// `test-opened-commands.txt`, where test builds record, for each URL
    /// they would have opened, the program and arguments a release build
    /// would start to open it: a line each, the parts separated by tabs.
    #[cfg(debug_assertions)]
    pub(crate) fn opened_commands(&self) -> PathBuf {
        self.state_dir.join("test-opened-commands.txt")
    }

    /// `test-revealed.txt`, where test builds record, in place of starting
    /// the file manager, its command line: a line each,
    /// the parts separated by tabs.
    #[cfg(debug_assertions)]
    pub(crate) fn revealed(&self) -> PathBuf {
        self.state_dir.join("test-revealed.txt")
    }

    /// `<home>/.runvil/api-keys.toml`, the named API keys' hashes,
    /// in the state folder whatever settings file is used.
    pub(crate) fn api_keys_file(&self) -> PathBuf {
        self.state_dir.join(gateway_secrets::NAMED_KEYS_FILE)
    }

    /// `<home>/.runvil/cloudflared`, the program of the public address,
    /// in the state folder whatever settings file is used.
    pub(crate) fn cloudflared_dir(&self) -> PathBuf {
        self.state_dir.join("cloudflared")
    }

    /// `<cache_dir>/whisper.cpp`, the speech runtime's folder (S-2.16,
    /// S-23.4), beside the llama.cpp folder.
    pub(crate) fn whisper_dir(&self) -> PathBuf {
        self.llama_dir.with_file_name("whisper.cpp")
    }

    /// `<home>/.runvil/config-log.jsonl`, the change log, in the
    /// state folder whatever settings file is used.
    pub(crate) fn config_log(&self) -> PathBuf {
        self.state_dir.join("config-log.jsonl")
    }
}

use std::path::Component;
/// Other apps' folders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Others {
    /// LM Studio's settings file, `~/.lmstudio/settings.json`.
    pub(crate) lm_studio_settings: PathBuf,
    /// LM Studio's models folders, `~/.lmstudio/models` and
    /// `~/.cache/lm-studio/models`.
    pub(crate) lm_studio: Vec<PathBuf>,
    /// Ollama's folders, in order.
    pub(crate) ollama: Vec<PathBuf>,
    /// Hermes' root folder.
    pub(crate) hermes_root: PathBuf,
    /// Hermes' models folders, `<root>/models` then `<home>/models`, once
    /// each.
    pub(crate) hermes_models: Vec<PathBuf>,
}

impl Others {
    /// Works out the folders from `home` and the variables read through
    /// `var`; an empty variable counts as not set.
    ///
    /// On non-Windows systems the system Ollama folders are rooted at an
    /// isolated folder under `home` in debug builds, so the test safeguard
    /// never checks the host's `/usr/share` or `/var/lib`; release builds
    /// use `/`.
    pub(crate) fn from_env(home: &Path, var: &dyn Fn(&str) -> Option<OsString>) -> Self {
        let system_root = if cfg!(debug_assertions) {
            home.join("system-root")
        } else {
            PathBuf::from("/")
        };
        Self::from_env_with_system_root(home, var, &system_root)
    }

    /// Works out the folders from `home`, the variables read through `var`
    /// and the root `system_root` of the non-Windows system Ollama folders
    /// (`<system_root>/usr/share/ollama/.ollama/models` and
    /// `<system_root>/var/lib/ollama/.ollama/models`); an empty variable
    /// counts as not set.
    pub(crate) fn from_env_with_system_root(
        home: &Path,
        var: &dyn Fn(&str) -> Option<OsString>,
        system_root: &Path,
    ) -> Self {
        let set = |name: &str| {
            var(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let lm_studio_home = home.join(".lmstudio");
        let mut ollama: Vec<PathBuf> = set("OLLAMA_MODELS").into_iter().collect();
        ollama.push(home.join(".ollama").join("models"));
        if !cfg!(windows) {
            ollama.push(
                system_root
                    .join("usr")
                    .join("share")
                    .join("ollama")
                    .join(".ollama")
                    .join("models"),
            );
            ollama.push(
                system_root
                    .join("var")
                    .join("lib")
                    .join("ollama")
                    .join(".ollama")
                    .join("models"),
            );
        }
        let hermes_home = if cfg!(windows) {
            set("LOCALAPPDATA")
                .unwrap_or_else(|| home.join("AppData").join("Local"))
                .join("hermes")
        } else {
            home.join(".hermes")
        };
        let hermes_root = hermes_root(&hermes_home, set("HERMES_HOME"));
        let mut hermes_models = vec![hermes_root.join("models")];
        let home_models = hermes_home.join("models");
        if !hermes_models.contains(&home_models) {
            hermes_models.push(home_models);
        }
        Self {
            lm_studio_settings: lm_studio_home.join("settings.json"),
            lm_studio: vec![
                lm_studio_home.join("models"),
                home.join(".cache").join("lm-studio").join("models"),
            ],
            ollama,
            hermes_root,
            hermes_models,
        }
    }

    /// Each folder and file, named, for the test safeguard.
    #[cfg_attr(
        not(debug_assertions),
        expect(dead_code, reason = "only the test safeguard lists the places")
    )]
    pub(crate) fn places(&self) -> Vec<Place> {
        let place = |name, path: &PathBuf| Place {
            name,
            path: path.clone(),
        };
        let mut places = vec![place("LM Studio settings file", &self.lm_studio_settings)];
        places.extend(
            self.lm_studio
                .iter()
                .map(|path| place("LM Studio models folder", path)),
        );
        places.extend(
            self.ollama
                .iter()
                .map(|path| place("Ollama models folder", path)),
        );
        places.push(place("Hermes root folder", &self.hermes_root));
        places.extend(
            self.hermes_models
                .iter()
                .map(|path| place("Hermes models folder", path)),
        );
        places
    }
}

/// Hermes' root folder, given its home folder and `HERMES_HOME`.
fn hermes_root(hermes_home: &Path, variable: Option<PathBuf>) -> PathBuf {
    let Some(named) = variable else {
        return hermes_home.to_path_buf();
    };
    if parts(&named).starts_with(&parts(hermes_home)) {
        return hermes_home.to_path_buf();
    }
    let holder = named.parent().filter(|parent| {
        named.file_name().is_some()
            && parent
                .file_name()
                .is_some_and(|name| same_name(&name.to_string_lossy(), "profiles"))
    });
    match holder.and_then(Path::parent) {
        Some(root) => root.to_path_buf(),
        None => named,
    }
}

/// The parts of `path` after `.` and `..` are worked out, in lower case on
/// Windows, where letter case is ignored.
fn parts(path: &Path) -> Vec<String> {
    gateway_platform::PathPolicy::folded(path)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .map(|part| {
            let text = part.as_os_str().to_string_lossy();
            if cfg!(windows) {
                text.to_lowercase()
            } else {
                text.into_owned()
            }
        })
        .collect()
}

/// Whether the names `a` and `b` are the same (letter case ignored on
/// Windows).
fn same_name(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

#[cfg(test)]
#[path = "places-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "places-others-tests.rs"]
mod others_tests;
