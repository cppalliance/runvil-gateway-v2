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
fn home() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\Users\me")
    } else {
        PathBuf::from("/home/me")
    }
}

fn temp() -> PathBuf {
    if cfg!(windows) {
        PathBuf::from(r"C:\Temp")
    } else {
        PathBuf::from("/tmp")
    }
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
            .map(|(_, value)| OsString::from(value))
    };
    let hf_cache = var("HF_HUB_CACHE")
        .map(PathBuf::from)
        .or_else(|| var("HF_HOME").map(|hf_home| PathBuf::from(hf_home).join("hub")))
        .unwrap_or_else(|| home.join(".cache").join("huggingface").join("hub"));
    let is_folder = |path: &Path| existing.iter().any(|folder| folder == path);
    let temp = temp();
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
            vec![temp().join("torchinductor_unknown_user")],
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
    let set = [
        ("UV_CACHE_DIR", r"D:\c\uv"),
        ("PIP_CACHE_DIR", r"D:\c\pip"),
        ("npm_config_cache", r"D:\c\npm"),
        ("BUN_INSTALL_CACHE_DIR", r"D:\c\bun"),
        ("TORCHINDUCTOR_CACHE_DIR", r"D:\c\inductor"),
        ("TORCH_EXTENSIONS_DIR", r"D:\c\ext"),
        ("TRITON_CACHE_DIR", r"D:\c\triton"),
        ("CUDA_CACHE_PATH", r"D:\c\cuda"),
        ("NUMBA_CACHE_DIR", r"D:\c\numba"),
        ("MPLCONFIGDIR", r"D:\c\mpl"),
        ("VLLM_CACHE_ROOT", r"D:\c\vllm"),
        ("HF_XET_CACHE", r"D:\c\xet"),
        ("HF_ASSETS_CACHE", r"D:\c\assets"),
        ("HF_DATASETS_CACHE", r"D:\c\datasets"),
        ("HF_HUB_CACHE", r"D:\c\hub"),
        ("LOCALAPPDATA", "   "),
    ];
    let rows = rows_with(Os::Windows, &set, &Asked::default(), &[], &[]);
    for (key, folder) in [
        ("uv", r"D:\c\uv"),
        ("pip", r"D:\c\pip"),
        ("bun", r"D:\c\bun"),
        ("torch_inductor", r"D:\c\inductor"),
        ("torch_extensions", r"D:\c\ext"),
        ("triton", r"D:\c\triton"),
        ("cuda", r"D:\c\cuda"),
        ("numba", r"D:\c\numba"),
        ("matplotlib", r"D:\c\mpl"),
        ("vllm", r"D:\c\vllm"),
        ("hf_xet", r"D:\c\xet"),
        ("hf_assets", r"D:\c\assets"),
        ("hf_datasets", r"D:\c\datasets"),
        ("hf_hub", r"D:\c\hub"),
    ] {
        assert_eq!(folders(&rows, key), [PathBuf::from(folder)], "{key}");
    }
    assert_eq!(
        folders(&rows, "npm"),
        [
            PathBuf::from(r"D:\c\npm").join("_cacache"),
            PathBuf::from(r"D:\c\npm").join("_npx")
        ]
    );

    // NPM_CONFIG_CACHE when npm_config_cache is not set; a user name made
    // safe for a folder name.
    let rows = rows_with(
        Os::Windows,
        &[("NPM_CONFIG_CACHE", r"D:\npm"), ("USERNAME", r"a:b*c")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(
        folders(&rows, "npm")[0],
        PathBuf::from(r"D:\npm").join("_cacache")
    );
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [temp().join("torchinductor_a_b_c")]
    );
    let rows = rows_with(Os::Windows, &[("USER", "u")], &Asked::default(), &[], &[]);
    assert_eq!(
        folders(&rows, "torch_inductor"),
        [temp().join("torchinductor_u")]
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
        &[("XDG_CACHE_HOME", r"D:\xdg")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(
        folders(&rows, "numba"),
        [PathBuf::from(r"D:\xdg").join("numba")]
    );
    assert_eq!(
        folders(&rows, "vllm"),
        [PathBuf::from(r"D:\xdg").join("vllm")]
    );
    assert_eq!(folders(&rows, "cuda"), [h.join(".nv").join("ComputeCache")]);
    assert_eq!(
        folders(&rows, "hf_assets"),
        [PathBuf::from(r"D:\xdg").join("huggingface").join("assets")]
    );
}

#[test]
fn s19_35_hugging_face_rows_also_measure_every_known_home() {
    let h = home();
    let default = h.join(".cache").join("huggingface");
    // HF_HUB_CACHE decides: its home is the folder above `hub`; the Xet
    // folder is under HF_HOME, else the default home.
    let earlier_old = h.join("E").join("old");
    let earlier_flat = h.join("E").join("flat");
    let earlier = [earlier_old.join("HUB"), earlier_flat.clone()];
    let hf_hub = h.join("D").join("hf").join("hub");
    let rows = rows_with(
        Os::Windows,
        &[("HF_HUB_CACHE", hf_hub.to_str().unwrap())],
        &Asked::default(),
        &[],
        &earlier,
    );
    let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap().clone();
    assert_eq!(row("hf_xet").folders, [default.join("xet")]);
    let homes = [
        h.join("D").join("hf"),
        earlier_old,
        earlier_flat,
        default.clone(),
    ];
    assert_eq!(
        row("hf_hub").also,
        [
            earlier.to_vec(),
            homes.iter().map(|home| home.join("hub")).collect()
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
    let hf_home = h.join("D").join("hfhome");
    let rows = rows_with(
        Os::Windows,
        &[("HF_HOME", hf_home.to_str().unwrap())],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "hf_xet"), [hf_home.join("xet")]);
    assert_eq!(folders(&rows, "hf_hub"), [hf_home.join("hub")]);
    assert_eq!(folders(&rows, "hf_datasets"), [hf_home.join("datasets")]);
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
        &[("MPLCONFIGDIR", r"D:\mpl")],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!(
        (set.folders, set.patterns),
        (vec![PathBuf::from(r"D:\mpl")], true)
    );
    // Windows: `<home>\.matplotlib` when it is there, else LOCALAPPDATA's.
    let there = row(rows_with(
        Os::Windows,
        &[("LOCALAPPDATA", r"D:\local")],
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
        &[("LOCALAPPDATA", r"D:\local")],
        &Asked::default(),
        &[],
        &[],
    ));
    assert_eq!(
        (not_there.folders, not_there.patterns),
        (vec![PathBuf::from(r"D:\local").join("matplotlib")], true)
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
        pip: Some(PathBuf::from(r"D:\pip-here")),
        npm: Some(PathBuf::from(r"D:\npm-here")),
    };
    // Their answers win over the variables.
    let rows = rows_with(
        Os::Windows,
        &[
            ("PIP_CACHE_DIR", r"D:\pip-var"),
            ("npm_config_cache", r"D:\npm-var"),
        ],
        &asked,
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [PathBuf::from(r"D:\pip-here")]);
    assert_eq!(
        folders(&rows, "npm"),
        [
            PathBuf::from(r"D:\npm-here").join("_cacache"),
            PathBuf::from(r"D:\npm-here").join("_npx")
        ]
    );
    // A program that did not answer leaves the row as S-19.33 places it.
    let rows = rows_with(
        Os::Windows,
        &[("PIP_CACHE_DIR", r"D:\pip-var")],
        &Asked::default(),
        &[],
        &[],
    );
    assert_eq!(folders(&rows, "pip"), [PathBuf::from(r"D:\pip-var")]);
}
