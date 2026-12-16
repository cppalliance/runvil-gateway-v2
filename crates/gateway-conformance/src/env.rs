//! The environment a Gateway under test gets.
//!
//! It starts from nothing: only a few system variables Windows programs need
//! are kept from the test's own environment, every folder variable points
//! into the test folder, and nothing else is passed on. So the variables of
//! REQUIREMENTS R-42 (and any other that could lead to real files) are
//! cleared by construction. GitHub is an address nothing answers at
//! ([`NO_GITHUB`]) unless a test names the fake GitHub. `RUNVIL_NVIDIA_SMI`
//! names a file that is not there ([`NO_NVIDIA_SMI`]) unless a test names
//! the fake graphics tool, so no real `nvidia-smi` ever runs (S-12.3,
//! S-13.5).

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::TestHome;

/// System variables kept from the test's environment.
const KEPT: &[&str] = &[
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ComSpec",
    "PATHEXT",
    "NUMBER_OF_PROCESSORS",
    "PROCESSOR_ARCHITECTURE",
    "OS",
    "RUST_BACKTRACE",
];

/// Variables R-42 says are cleared for every test, with the other variables
/// that name real folders or programs. None is ever passed on unless a test
/// sets it with [`crate::GatewayCommand::env`].
pub const CLEARED: &[&str] = &[
    "RUNVIL_GATEWAY_URL",
    "RUNVIL_GATEWAY_API_KEY",
    "RUNVIL_GATEWAY_CONFIG",
    "RUNVIL_PROFILE",
    "RUNVIL_LLAMA_SERVER",
    "HF_TOKEN",
    "HF_TOKEN_PATH",
    "HF_HOME",
    "HF_HUB_CACHE",
    "HF_XET_CACHE",
    "HF_ASSETS_CACHE",
    "HUGGINGFACE_HUB_CACHE",
    "TRANSFORMERS_CACHE",
    "OLLAMA_MODELS",
    "HERMES_HOME",
    "HOMEDRIVE",
    "HOMEPATH",
    // The cache sizes' variables.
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
    "HF_DATASETS_CACHE",
];

/// The folder variables, each pointed into the test folder.
fn folder_variables(root: &Path, home: &Path) -> Vec<(&'static str, PathBuf)> {
    vec![
        ("USERPROFILE", home.to_path_buf()),
        ("HOME", home.to_path_buf()),
        ("TMP", root.to_path_buf()),
        ("TEMP", root.to_path_buf()),
        ("TMPDIR", root.to_path_buf()),
        ("LOCALAPPDATA", home.join("AppData").join("Local")),
        ("APPDATA", home.join("AppData").join("Roaming")),
        ("XDG_CONFIG_HOME", home.join(".config")),
        ("XDG_CACHE_HOME", home.join(".cache")),
        ("XDG_DATA_HOME", home.join(".local").join("share")),
        ("XDG_STATE_HOME", home.join(".local").join("state")),
    ]
}

/// Where a Gateway under test finds GitHub unless the test starts the fake
/// GitHub: an address no connection can be made to, so its
/// automatic llama.cpp install fails at once and the fast tests
/// never reach the real internet.
pub const NO_GITHUB: &str = "http://127.0.0.1:0";

/// Where `RUNVIL_MODELS_SHEET_URL` points unless a test names its own
/// stand-in: an address no connection can be made to, so a test Gateway
/// never downloads the real cloud model sheet.
pub const NO_SHEET: &str = "http://127.0.0.1:0/cloud-provider-models.json";

/// Where `RUNVIL_NVIDIA_SMI` points unless a test names the fake graphics
/// tool: this file, which is never there, inside the test folder.
pub const NO_NVIDIA_SMI: &str = "no-nvidia-smi.exe";

/// Whether the GitHub address `api` is on this computer: an `http` or
/// `https` address whose host is `127.0.0.1` (or another `127.x` address),
/// `localhost` or `[::1]`. Anything else, an empty text included, could
/// reach the internet.
#[must_use]
pub fn github_is_local(api: &str) -> bool {
    let Some(rest) = api
        .strip_prefix("http://")
        .or_else(|| api.strip_prefix("https://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if authority.contains('@') {
        return false;
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or_default()
    } else {
        authority.split(':').next().unwrap_or_default()
    };
    host.eq_ignore_ascii_case("localhost")
        || host == "::1"
        || host
            .parse::<std::net::Ipv4Addr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// A `PATH` holding only the system's own program folders.
fn system_path() -> OsString {
    match std::env::var_os("SystemRoot") {
        Some(root) => {
            let root = PathBuf::from(root);
            let mut path = root.join("System32").into_os_string();
            path.push(";");
            path.push(root);
            path
        }
        None => OsString::from("/usr/bin:/bin"),
    }
}

/// The whole environment for a Gateway started in `home`.
#[must_use]
pub fn gateway_environment(home: &TestHome) -> Vec<(OsString, OsString)> {
    let mut vars: Vec<(OsString, OsString)> = KEPT
        .iter()
        .filter_map(|name| std::env::var_os(name).map(|value| (OsString::from(name), value)))
        .collect();
    vars.push((OsString::from("PATH"), system_path()));
    vars.push((
        OsString::from("RUNVIL_GITHUB_API_URL"),
        OsString::from(NO_GITHUB),
    ));
    vars.push((
        OsString::from("RUNVIL_MODELS_SHEET_URL"),
        OsString::from(NO_SHEET),
    ));
    vars.push((
        OsString::from("RUNVIL_NVIDIA_SMI"),
        home.root().join(NO_NVIDIA_SMI).into_os_string(),
    ));
    for (name, path) in folder_variables(home.root(), &home.home()) {
        vars.push((OsString::from(name), path.into_os_string()));
    }
    vars
}
