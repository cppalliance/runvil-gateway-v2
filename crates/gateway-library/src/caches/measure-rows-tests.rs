//! The rows are worked out from text only: the home folder below is never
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
fn fixture_path(path: &str) -> PathBuf {
    std::env::temp_dir()
        .join("gateway-cache-row-fixtures")
        .join(path.replace(":/", "/"))
}

fn home() -> PathBuf {
    fixture_path(r"C:/Users/me")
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
    vars: &[(&str, &str)],
    asked: &Asked,
    existing: &[PathBuf],
    earlier: &[PathBuf],
) -> Vec<Row> {
    let home = home();
    let own = own(&home);
    let var = |name: &str| {
        vars.iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| {
                if value.get(1..3) == Some(":/") {
                    fixture_path(value).into_os_string()
                } else {
                    OsString::from(value)
                }
            })
    };
    let hf_cache = var("HF_HUB_CACHE")
        .map(PathBuf::from)
        .or_else(|| var("HF_HOME").map(|hf_home| PathBuf::from(hf_home).join("hub")))
        .unwrap_or_else(|| home.join(".cache").join("huggingface").join("hub"));
    let is_folder = |path: &Path| existing.iter().any(|folder| folder == path);
    let temp = fixture_path(r"C:/Temp");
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
            vec![local.join(r"uv/Cache")],
        ),
        (
            "pip",
            "packages",
            false,
            Owner::Other,
            vec![local.join(r"pip/Cache")],
        ),
        (
            "npm",
            "packages",
            false,
            Owner::Other,
            vec![
                local.join(r"npm-cache/_cacache"),
                local.join(r"npm-cache/_npx"),
            ],
        ),
        (
            "bun",
            "packages",
            false,
            Owner::Other,
            vec![h.join(r".bun/install/cache")],
        ),
        (
            "torch_inductor",
            "compile",
            false,
            Owner::Other,
            vec![fixture_path(r"C:/Temp/torchinductor_unknown_user")],
        ),
        (
            "torch_extensions",
            "compile",
            false,
            Owner::Other,
            vec![local.join(r"torch_extensions/torch_extensions/Cache")],
        ),
        (
            "triton",
            "compile",
            false,
            Owner::Other,
            vec![h.join(r".triton/cache")],
        ),
        (
            "cuda",
            "compile",
            false,
            Owner::Other,
            vec![h.join(r"AppData/Roaming/NVIDIA/ComputeCache")],
        ),
        (
            "numba",
            "compile",
            false,
            Owner::Other,
            vec![local.join(r"numba/Cache")],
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
            vec![h.join(r".cache/vllm")],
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
    let set = [
        ("UV_CACHE_DIR", r"D:/c/uv"),
        ("PIP_CACHE_DIR", r"D:/c/pip"),
        ("npm_config_cache", r"D:/c/npm"),
        ("BUN_INSTALL_CACHE_DIR", r"D:/c/bun"),
        ("TORCHINDUCTOR_CACHE_DIR", r"D:/c/inductor"),
        ("TORCH_EXTENSIONS_DIR", r"D:/c/ext"),
        ("TRITON_CACHE_DIR", r"D:/c/triton"),
        ("CUDA_CACHE_PATH", r"D:/c/cuda"),
        ("NUMBA_CACHE_DIR", r"D:/c/numba"),
        ("MPLCONFIGDIR", r"D:/c/mpl"),
        ("VLLM_CACHE_ROOT", r"D:/c/vllm"),
        ("HF_XET_CACHE", r"D:/c/xet"),
        ("HF_ASSETS_CACHE", r"D:/c/assets"),
        ("HF_DATASETS_CACHE", r"D:/c/datasets"),
        ("HF_HUB_CACHE", r"D:/c/hub"),
        ("LOCALAPPDATA", "   "),
    ];
    let rows = rows_with(Os::Windows, &set, &Asked::default(), &[], &[]);
    for (key, folder) in [
        ("uv", r"D:/c/uv"),
        ("pip", r"D:/c/pip"),
        ("bun", r"D:/c/bun"),
        ("torch_inductor", r"D:/c/inductor"),
        ("torch_extensions", r"D:/c/ext"),
        ("triton", r"D:/c/triton"),
        ("cuda", r"D:/c/cuda"),
        ("numba", r"D:/c/numba"),
        ("matplotlib", r"D:/c/mpl"),
        ("vllm", r"D:/c/vllm"),
        ("hf_xet", r"D:/c/xet"),
        ("hf_assets", r"D:/c/assets"),
        ("hf_datasets", r"D:/c/datasets"),
        ("hf_hub", r"D:/c/hub"),
    ] {
        assert_eq!(folders(&rows, key), [fixture_path(folder)], "{key}");
    }
    assert_eq!(
        folders(&rows, "npm"),
        [
            fixture_path(r"D:/c/npm/_cacache"),
            fixture_path(r"D:/c/npm/_npx")
        ]
    );

    // NPM_CONFIG_CACHE when npm_config_cache is not set; a user name made
    // safe for a folder name.
    let rows = rows_with(
        Os::Windows,
        &[("NPM_CONFIG_CACHE", r"D:/npm"), ("USERNAME", r"a:b*c")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "npm")[0], fixture_path(r"D:/npm/_cacache"));
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [fixture_path(r"C:/Temp/torchinductor_a_b_c")]
    );
    let rows = rows_with(Os::Windows, &[("USER", "u")], &Asked::default(), &[], &[]);
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [fixture_path(r"C:/Temp/torchinductor_u")]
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
        &[("XDG_CACHE_HOME", r"D:/xdg")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(
        folders(&rows, "numba"),
        [fixture_path(r"D:/xdg").join("numba")]
    );
    assert_eq!(
        folders(&rows, "vllm"),
        [fixture_path(r"D:/xdg").join("vllm")]
    );
    assert_eq!(folders(&rows, "cuda"), [h.join(".nv").join("ComputeCache")]);
    assert_eq!(
        folders(&rows, "hf_assets"),
        [fixture_path(r"D:/xdg").join("huggingface").join("assets")]
    );
}

#[test]
fn s19_35_hugging_face_rows_also_measure_every_known_home() {
    let h = home();
    let default = h.join(".cache").join("huggingface");
    // HF_HUB_CACHE decides: its home is the folder above `hub`; the Xet
    // folder is under HF_HOME, else the default home.
    let earlier = [fixture_path(r"E:/old/HUB"), fixture_path(r"E:/flat")];
    let rows = rows_with(
        Os::Windows,
        &[("HF_HUB_CACHE", r"D:/hf/hub")],
        &Asked::default(),
        &[],
        &earlier,
    );
    let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap().clone();
    assert_eq!(row("hf_xet").folders, [default.join("xet")]);
    let homes = [
        fixture_path(r"D:/hf"),
        fixture_path(r"E:/old"),
        fixture_path(r"E:/flat"),
        default.clone(),
    ];
    assert_eq!(
        row("hf_hub").also,
        [
            vec![fixture_path(r"E:/old/HUB"), fixture_path(r"E:/flat")],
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
        &[("HF_HOME", r"D:/hfhome")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "hf_xet"), [fixture_path(r"D:/hfhome/xet")]);
    assert_eq!(folders(&rows, "hf_hub"), [fixture_path(r"D:/hfhome/hub")]);
    assert_eq!(
        folders(&rows, "hf_datasets"),
        [fixture_path(r"D:/hfhome/datasets")]
    );
}

#[test]
fn s19_33_matplotlib_patterns_only() {
    let h = home();
    let row = |rows: Vec<Row>| {
        rows.into_iter()
            .find(|row| row.key == "matplotlib")
            .unwrap()
    };
    // A set MPLCONFIGDIR also holds settings.
    let set = row(rows_with(
        Os::Other,
        &[("MPLCONFIGDIR", r"D:/mpl")],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!(
        (set.folders, set.patterns),
        (vec![fixture_path(r"D:/mpl")], true)
    );
    // Windows: `<home>\.matplotlib` when it is there, else LOCALAPPDATA's.
    let there = row(rows_with(
        Os::Windows,
        &[("LOCALAPPDATA", r"D:/local")],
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
        &[("LOCALAPPDATA", r"D:/local")],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!(
        (not_there.folders, not_there.patterns),
        (vec![fixture_path(r"D:/local/matplotlib")], true)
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
    let asked = Asked {
        pip: Some(fixture_path(r"D:/pip-here")),
        npm: Some(fixture_path(r"D:/npm-here")),
    };
    // Their answers win over the variables.
    let rows = rows_with(
        Os::Windows,
        &[
            ("PIP_CACHE_DIR", r"D:/pip-var"),
            ("npm_config_cache", r"D:/npm-var"),
        ],
        &asked,
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [fixture_path(r"D:/pip-here")]);
    assert_eq!(
        folders(&rows, "npm"),
        [
            fixture_path(r"D:/npm-here/_cacache"),
            fixture_path(r"D:/npm-here/_npx")
        ]
    );
    // A program that did not answer leaves the row as S-19.33 places it.
    let rows = rows_with(
        Os::Windows,
        &[("PIP_CACHE_DIR", r"D:/pip-var")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [fixture_path(r"D:/pip-var")]);
}
