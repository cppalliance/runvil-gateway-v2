//! The rows are worked out from paths only: the home folder below is never
//! looked at, and "is it a folder" is a stand-in.

use super::Env;
use super::Os;
use super::Own;
use super::Owner;
use super::Row;
use super::rows;
use crate::caches::Asked;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
/// Native absolute fixture paths keep OS-policy cases independent of path syntax.
/// No files are created or read by this test module.
fn fixture_root() -> PathBuf {
    std::env::temp_dir().join("gateway-cache-row-fixtures")
}

fn home() -> PathBuf {
    fixture_root().join("home")
}

fn own(home: &Path) -> Own {
    let state = home.join(".runvil");
    Own {
        runtime: state.join("runtime"),
        models: state.join("models"),
        llama: state.join("llama.cpp"),
        logs: state.join("logs"),
        settings: state.join("gateway.toml"),
        state,
    }
}

/// The rows on `os` with the variables `vars`, pip's and npm's answers
/// `asked`, `existing` the only folders there, `earlier` cache locations.
fn rows_with(
    os: Os,
    vars: &[(&str, OsString)],
    asked: &Asked,
    existing: &[PathBuf],
    earlier: &[PathBuf],
) -> Vec<Row> {
    let home = home();
    let own = own(&home);
    let var = |name: &str| {
        vars.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.clone())
    };
    let hf_cache = var("HF_HUB_CACHE")
        .map(PathBuf::from)
        .or_else(|| var("HF_HOME").map(|hf_home| PathBuf::from(hf_home).join("hub")))
        .unwrap_or_else(|| home.join(".cache").join("huggingface").join("hub"));
    let is_folder = |path: &Path| existing.iter().any(|folder| folder == path);
    let temp = fixture_root().join("temp");
    let env = Env {
        var: &var,
        home: &home,
        temp: &temp,
        os,
        hf_cache: &hf_cache,
        hf_setting: false,
        earlier,
        own: &own,
        asked,
        is_folder: &is_folder,
    };
    rows(&env)
}

fn folders<'a>(rows: &'a [Row], key: &str) -> &'a [PathBuf] {
    &rows.iter().find(|row| row.key == key).unwrap().folders
}

#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the table lists every row's folders, one entry each"
)]
fn s19_33_each_row_from_its_variable_else_usual_folder() {
    let root = fixture_root();
    let h = home();
    let local = h.join("AppData").join("Local");
    let hf = h.join(".cache").join("huggingface");
    let state = h.join(".runvil");
    let rows = rows_with(Os::Windows, &[], &Asked::default(), &[], &[]);
    let expected: Vec<(&str, &str, bool, Owner, Vec<PathBuf>)> = vec![
        (
            "uv",
            "packages",
            false,
            Owner::Other,
            vec![local.join("uv").join("Cache")],
        ),
        (
            "pip",
            "packages",
            false,
            Owner::Other,
            vec![local.join("pip").join("Cache")],
        ),
        (
            "npm",
            "packages",
            false,
            Owner::Other,
            vec![
                local.join("npm-cache").join("_cacache"),
                local.join("npm-cache").join("_npx"),
            ],
        ),
        (
            "bun",
            "packages",
            false,
            Owner::Other,
            vec![h.join(".bun").join("install").join("cache")],
        ),
        (
            "torch_inductor",
            "compile",
            false,
            Owner::Other,
            vec![root.join("temp").join("torchinductor_unknown_user")],
        ),
        (
            "torch_extensions",
            "compile",
            false,
            Owner::Other,
            vec![
                local
                    .join("torch_extensions")
                    .join("torch_extensions")
                    .join("Cache"),
            ],
        ),
        (
            "triton",
            "compile",
            false,
            Owner::Other,
            vec![h.join(".triton").join("cache")],
        ),
        (
            "cuda",
            "compile",
            false,
            Owner::Other,
            vec![
                h.join("AppData")
                    .join("Roaming")
                    .join("NVIDIA")
                    .join("ComputeCache"),
            ],
        ),
        (
            "numba",
            "compile",
            false,
            Owner::Other,
            vec![local.join("numba").join("Cache")],
        ),
        (
            "matplotlib",
            "compile",
            false,
            Owner::Other,
            vec![h.join(".matplotlib")],
        ),
        (
            "vllm",
            "compile",
            false,
            Owner::Other,
            vec![h.join(".cache").join("vllm")],
        ),
        (
            "hf_xet",
            "models",
            false,
            Owner::HuggingFace,
            vec![hf.join("xet")],
        ),
        (
            "hf_assets",
            "models",
            false,
            Owner::HuggingFace,
            vec![hf.join("assets")],
        ),
        (
            "hf_datasets",
            "models",
            true,
            Owner::HuggingFace,
            vec![hf.join("datasets")],
        ),
        (
            "hf_hub",
            "models",
            true,
            Owner::HuggingFace,
            vec![hf.join("hub")],
        ),
        (
            "gateway_models",
            "gateway",
            true,
            Owner::OwnCache,
            vec![state.join("models")],
        ),
        (
            "gateway_runtime",
            "gateway",
            false,
            Owner::OwnCache,
            vec![state.join("runtime")],
        ),
        (
            "gateway_llama_cpp",
            "gateway",
            true,
            Owner::OwnKept("The Gateway never clears its llama.cpp install."),
            vec![state.join("llama.cpp")],
        ),
        (
            "gateway_logs",
            "gateway",
            true,
            Owner::OwnKept("The Gateway never clears its logs."),
            vec![state.join("logs")],
        ),
    ];
    let found: Vec<(&str, &str, bool, Owner, Vec<PathBuf>)> = rows
        .iter()
        .map(|row| {
            (
                row.key,
                row.group,
                row.opt_in,
                row.owner,
                row.folders.clone(),
            )
        })
        .collect();
    assert_eq!(found, expected);

    // Every variable set (blank ones do not count).
    let cache = root.join("cache");
    let set = [
        ("UV_CACHE_DIR", cache.join("uv").into_os_string()),
        ("PIP_CACHE_DIR", cache.join("pip").into_os_string()),
        ("npm_config_cache", cache.join("npm").into_os_string()),
        ("BUN_INSTALL_CACHE_DIR", cache.join("bun").into_os_string()),
        (
            "TORCHINDUCTOR_CACHE_DIR",
            cache.join("inductor").into_os_string(),
        ),
        ("TORCH_EXTENSIONS_DIR", cache.join("ext").into_os_string()),
        ("TRITON_CACHE_DIR", cache.join("triton").into_os_string()),
        ("CUDA_CACHE_PATH", cache.join("cuda").into_os_string()),
        ("NUMBA_CACHE_DIR", cache.join("numba").into_os_string()),
        ("MPLCONFIGDIR", cache.join("mpl").into_os_string()),
        ("VLLM_CACHE_ROOT", cache.join("vllm").into_os_string()),
        ("HF_XET_CACHE", cache.join("xet").into_os_string()),
        ("HF_ASSETS_CACHE", cache.join("assets").into_os_string()),
        ("HF_DATASETS_CACHE", cache.join("datasets").into_os_string()),
        ("HF_HUB_CACHE", cache.join("hub").into_os_string()),
        ("LOCALAPPDATA", OsString::from("   ")),
    ];
    let rows = rows_with(Os::Windows, &set, &Asked::default(), &[], &[]);
    for (key, folder) in [
        ("uv", cache.join("uv")),
        ("pip", cache.join("pip")),
        ("bun", cache.join("bun")),
        ("torch_inductor", cache.join("inductor")),
        ("torch_extensions", cache.join("ext")),
        ("triton", cache.join("triton")),
        ("cuda", cache.join("cuda")),
        ("numba", cache.join("numba")),
        ("matplotlib", cache.join("mpl")),
        ("vllm", cache.join("vllm")),
        ("hf_xet", cache.join("xet")),
        ("hf_assets", cache.join("assets")),
        ("hf_datasets", cache.join("datasets")),
        ("hf_hub", cache.join("hub")),
    ] {
        assert_eq!(folders(&rows, key), [folder], "{key}");
    }
    assert_eq!(
        folders(&rows, "npm"),
        [
            cache.join("npm").join("_cacache"),
            cache.join("npm").join("_npx")
        ]
    );

    // NPM_CONFIG_CACHE when npm_config_cache is not set; a user name made
    // safe for a folder name.
    let rows = rows_with(
        Os::Windows,
        &[
            ("NPM_CONFIG_CACHE", root.join("npm").into_os_string()),
            ("USERNAME", OsString::from("a:b*c")),
        ],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "npm")[0], root.join("npm").join("_cacache"));
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [root.join("temp").join("torchinductor_a_b_c")]
    );
    let rows = rows_with(
        Os::Windows,
        &[("USER", OsString::from("u"))],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [root.join("temp").join("torchinductor_u")]
    );

    // macOS and the other systems.
    let rows = rows_with(Os::Mac, &[], &Asked::default(), &[], &[]);
    assert_eq!(
        folders(&rows, "uv"),
        [h.join("Library").join("Caches").join("uv")]
    );
    assert_eq!(
        folders(&rows, "cuda"),
        [h.join("Library")
            .join("Application Support")
            .join("NVIDIA")
            .join("ComputeCache")]
    );
    assert_eq!(folders(&rows, "npm")[0], h.join(".npm").join("_cacache"));
    let rows = rows_with(
        Os::Other,
        &[("XDG_CACHE_HOME", root.join("xdg").into_os_string())],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "numba"), [root.join("xdg").join("numba")]);
    assert_eq!(folders(&rows, "vllm"), [root.join("xdg").join("vllm")]);
    assert_eq!(folders(&rows, "cuda"), [h.join(".nv").join("ComputeCache")]);
    assert_eq!(
        folders(&rows, "hf_assets"),
        [root.join("xdg").join("huggingface").join("assets")]
    );
}

#[test]
fn s19_35_hugging_face_rows_also_measure_every_known_home() {
    let root = fixture_root();
    let h = home();
    let default = h.join(".cache").join("huggingface");
    // HF_HUB_CACHE decides: its home is the folder above `hub`; the Xet
    // folder is under HF_HOME, else the default home.
    let earlier = [
        root.join("earlier").join("old").join("HUB"),
        root.join("earlier").join("flat"),
    ];
    let rows = rows_with(
        Os::Windows,
        &[("HF_HUB_CACHE", root.join("hf").join("hub").into_os_string())],
        &Asked::default(),
        &[],
        &earlier,
    );
    let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap().clone();
    assert_eq!(row("hf_xet").folders, [default.join("xet")]);
    let homes = [
        root.join("hf"),
        root.join("earlier").join("old"),
        root.join("earlier").join("flat"),
        default.clone(),
    ];
    assert_eq!(
        row("hf_hub").also,
        [
            vec![
                root.join("earlier").join("old").join("HUB"),
                root.join("earlier").join("flat")
            ],
            homes.iter().map(|home| home.join("hub")).collect(),
        ]
        .concat()
    );
    assert_eq!(
        row("hf_assets").also,
        homes
            .iter()
            .map(|home| home.join("assets"))
            .collect::<Vec<_>>()
    );
    assert!(row("uv").also.is_empty());
    // HF_HOME decides: it is the home; the Xet folder is in it.
    let rows = rows_with(
        Os::Windows,
        &[("HF_HOME", root.join("hfhome").into_os_string())],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "hf_xet"), [root.join("hfhome").join("xet")]);
    assert_eq!(folders(&rows, "hf_hub"), [root.join("hfhome").join("hub")]);
    assert_eq!(
        folders(&rows, "hf_datasets"),
        [root.join("hfhome").join("datasets")]
    );
}

#[test]
fn s19_33_matplotlib_patterns_only() {
    let root = fixture_root();
    let h = home();
    let row = |rows: Vec<Row>| {
        rows.into_iter()
            .find(|row| row.key == "matplotlib")
            .unwrap()
    };
    // A set MPLCONFIGDIR also holds settings.
    let set = row(rows_with(
        Os::Other,
        &[("MPLCONFIGDIR", root.join("mpl").into_os_string())],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!((set.folders, set.patterns), (vec![root.join("mpl")], true));
    // Windows: `<home>\.matplotlib` when it is there, else LOCALAPPDATA's.
    let there = row(rows_with(
        Os::Windows,
        &[("LOCALAPPDATA", root.join("local").into_os_string())],
        &Asked::default(),
        &[h.join(".matplotlib")],
        &[],
    ));
    assert_eq!(
        (there.folders, there.patterns),
        (vec![h.join(".matplotlib")], true)
    );
    let not_there = row(rows_with(
        Os::Windows,
        &[("LOCALAPPDATA", root.join("local").into_os_string())],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!(
        (not_there.folders, not_there.patterns),
        (vec![root.join("local").join("matplotlib")], true)
    );
    let mac = row(rows_with(Os::Mac, &[], &Asked::default(), &[], &[]));
    assert_eq!(
        (mac.folders, mac.patterns),
        (vec![h.join(".matplotlib")], true)
    );
    // Elsewhere the cache folder holds no settings: everything counts.
    let other = row(rows_with(Os::Other, &[], &Asked::default(), &[], &[]));
    assert_eq!(
        (other.folders, other.patterns),
        (vec![h.join(".cache").join("matplotlib")], false)
    );
    // No other row is pattern-limited.
    assert!(
        rows_with(Os::Windows, &[], &Asked::default(), &[], &[])
            .iter()
            .all(|row| row.patterns == (row.key == "matplotlib"))
    );
}

#[test]
fn s19_48_pip_s_and_npm_s_answers_place_their_rows() {
    let root = fixture_root();
    let asked = Asked {
        pip: Some(root.join("pip-here")),
        npm: Some(root.join("npm-here")),
    };
    // Their answers win over the variables.
    let rows = rows_with(
        Os::Windows,
        &[
            ("PIP_CACHE_DIR", root.join("pip-var").into_os_string()),
            ("npm_config_cache", root.join("npm-var").into_os_string()),
        ],
        &asked,
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [root.join("pip-here")]);
    assert_eq!(
        folders(&rows, "npm"),
        [
            root.join("npm-here").join("_cacache"),
            root.join("npm-here").join("_npx")
        ]
    );
    // A program that did not answer leaves the row as S-19.33 places it.
    let rows = rows_with(
        Os::Windows,
        &[("PIP_CACHE_DIR", root.join("pip-var").into_os_string())],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [root.join("pip-var")]);
}
