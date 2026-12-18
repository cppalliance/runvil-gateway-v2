//! The folders and files a Gateway would use, worked out from the
//! environment it is given, from the contract and the plan alone (never the
//! Gateway's code): `<home>/.runvil/run` and `logs`, the
//! default settings file, `llama.cpp` and `models`, the Hugging Face
//! cache, other apps' folders (LM Studio, Ollama and Hermes,
//! S-19.10, S-19.11, S-19.13), the folders cache variables name
//! and the temporary folder.

use std::ffi::{OsStr, OsString};
use std::path::{Component, Path, PathBuf};

use crate::HarnessError;

/// The variables naming the folders the cache sizes list measures, or the
/// folders their usual places are made from.
const CACHE_VARIABLES: &[&str] = &[
    "UV_CACHE_DIR",
    "PIP_CACHE_DIR",
    "npm_config_cache",
    "NPM_CONFIG_CACHE",
    "BUN_INSTALL_CACHE_DIR",
    "TORCHINDUCTOR_CACHE_DIR",
    "TORCH_EXTENSIONS_DIR",
    "TRITON_CACHE_DIR",
    "CUDA_CACHE_PATH",
    "NUMBA_CACHE_DIR",
    "MPLCONFIGDIR",
    "VLLM_CACHE_ROOT",
    "HF_XET_CACHE",
    "HF_ASSETS_CACHE",
    "HF_DATASETS_CACHE",
    "HF_HOME",
    "LOCALAPPDATA",
    "APPDATA",
    "XDG_CACHE_HOME",
];

/// One place a Gateway would use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// What it is.
    pub name: &'static str,
    /// Where it is.
    pub path: PathBuf,
    /// Whether it may be the test folder itself (the temporary folder);
    /// every other place must be strictly inside it.
    pub may_be_root: bool,
}

/// The value of `name` in `env` (letter case ignored on Windows); an empty
/// value counts as not set.
fn lookup(env: &[(OsString, OsString)], name: &str) -> Option<PathBuf> {
    let same = |key: &OsStr| {
        if cfg!(windows) {
            key.eq_ignore_ascii_case(name)
        } else {
            key == name
        }
    };
    env.iter()
        .rev()
        .find(|(key, _)| same(key))
        .map(|(_, value)| value)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Every place a Gateway given `env` would use. A missing home or temporary
/// folder variable gives an empty path, which is never inside a test folder.
#[must_use]
pub fn gateway_places(env: &[(OsString, OsString)]) -> Vec<Place> {
    let home_variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let temp_variable = if cfg!(windows) { "TMP" } else { "TMPDIR" };
    let home = lookup(env, home_variable).unwrap_or_default();
    let runvil = home.join(".runvil");
    let run = runvil.join("run");
    let hf_cache = lookup(env, "HF_HUB_CACHE")
        .or_else(|| lookup(env, "HF_HOME").map(|hf_home| hf_home.join("hub")))
        .unwrap_or_else(|| home.join(".cache").join("huggingface").join("hub"));
    let place = |name, path: PathBuf| Place {
        name,
        path,
        may_be_root: false,
    };
    let mut places = vec![Place {
        name: "temporary folder",
        path: lookup(env, temp_variable).unwrap_or_default(),
        may_be_root: true,
    }];
    if cfg!(windows) {
        places.push(Place {
            name: "temporary folder (TEMP)",
            path: lookup(env, "TEMP").unwrap_or_default(),
            may_be_root: true,
        });
    }
    places.extend([
        place("home folder", home.clone()),
        place("state folder", runvil.clone()),
        place("run folder", run.clone()),
        place("discovery file", run.join("gateway.json")),
        place("instance lock", run.join("gateway.instance.lock")),
        place("launch lock", run.join("gateway.json.lock")),
        place("logs folder", runvil.join("logs")),
        place("log file", runvil.join("logs").join("gateway.log")),
        place("settings file", runvil.join("gateway.toml")),
        place("llama.cpp folder", runvil.join("llama.cpp")),
        place("models folder", runvil.join("models")),
        place("runtime folder", runvil.join("runtime")),
        place("Hugging Face cache", hf_cache),
    ]);
    // Other apps' folders: a test only ever
    // gives fake copies inside its own folder.
    let hermes_home = if cfg!(windows) {
        lookup(env, "LOCALAPPDATA")
            .unwrap_or_else(|| home.join("AppData").join("Local"))
            .join("hermes")
    } else {
        home.join(".hermes")
    };
    places.extend([
        place("LM Studio folder", home.join(".lmstudio")),
        place(
            "LM Studio models folder",
            home.join(".cache").join("lm-studio").join("models"),
        ),
        place("Ollama models folder", home.join(".ollama").join("models")),
        place("Hermes folder", hermes_home),
    ]);
    places.extend(system_ollama_places(&home));
    // The folders the cache sizes list measures: each variable
    // naming one, or a folder the usual places are made from, when set.
    for name in CACHE_VARIABLES {
        if let Some(folder) = lookup(env, name) {
            places.push(place("cache folder", folder));
        }
    }
    if let Some(ollama) = lookup(env, "OLLAMA_MODELS") {
        places.push(place("Ollama folder named by OLLAMA_MODELS", ollama));
    }
    if let Some(hermes) = lookup(env, "HERMES_HOME") {
        // `.../profiles/<name>` makes the folder holding `profiles` the root.
        let holder = hermes
            .parent()
            .filter(|parent| {
                parent
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("profiles"))
            })
            .and_then(Path::parent)
            .map(Path::to_path_buf);
        places.push(place("Hermes folder named by HERMES_HOME", hermes));
        if let Some(holder) = holder {
            places.push(place("Hermes root above HERMES_HOME", holder));
        }
    }
    places
}

/// The two Linux system Ollama folders (S-19.11). `gateway-conformance`
/// always runs a test Gateway (the `dev` profile with debug assertions), so
/// its system folders are always rooted inside its home folder.
fn system_ollama_places(home: &Path) -> Vec<Place> {
    if cfg!(windows) {
        return Vec::new();
    }
    let system_root = home.join("system-root");
    let place = |path: PathBuf| Place {
        name: "Linux system Ollama models folder",
        path,
        may_be_root: false,
    };
    vec![
        place(
            system_root
                .join("usr")
                .join("share")
                .join("ollama")
                .join(".ollama")
                .join("models"),
        ),
        place(
            system_root
                .join("var")
                .join("lib")
                .join("ollama")
                .join(".ollama")
                .join("models"),
        ),
    ]
}

/// The parts of an absolute path after `.` and `..` are worked out and the
/// `\\?\` prefix removed, in lower case on Windows; `None` for a relative
/// path.
fn parts(path: &Path) -> Option<Vec<String>> {
    let text = path.to_string_lossy();
    let text = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let path = Path::new(text);
    if !path.is_absolute() {
        return None;
    }
    let mut parts: Vec<String> = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                parts.pop();
            }
            Component::Prefix(_) | Component::RootDir | Component::Normal(_) => {
                let text = part.as_os_str().to_string_lossy();
                parts.push(if cfg!(windows) {
                    text.to_lowercase()
                } else {
                    text.into_owned()
                });
            }
        }
    }
    Some(parts)
}

/// Checks that every place is inside `root` (or is `root`, where allowed).
///
/// # Errors
///
/// [`HarnessError::Outside`] for the first place that is not.
pub(crate) fn check_inside(root: &Path, places: &[Place]) -> Result<(), HarnessError> {
    let root_parts = parts(root);
    for place in places {
        let inside = match (&root_parts, parts(&place.path)) {
            (Some(root_parts), Some(place_parts)) => {
                place_parts.starts_with(root_parts)
                    && (place.may_be_root || place_parts.len() > root_parts.len())
            }
            _ => false,
        };
        if !inside {
            return Err(HarnessError::Outside {
                name: place.name,
                path: place.path.clone(),
                root: root.to_path_buf(),
            });
        }
    }
    Ok(())
}
