//! Stand-in LM Studio and Ollama folders made inside each test's own
//! temporary folder; the real ones are never named.

use super::browse::Folders;
use super::browse::Setup;
use super::browse::tests::real;
use super::disk::ollama::tests::blob_file;
use super::disk::ollama::tests::layer;
use super::disk::ollama::tests::manifest;
use super::disk::ollama::tests::pulled;
use super::disk::others::OtherApps;
use super::is_weights;
use super::suggested;
use crate::scratch::Scratch;
use gateway_platform::test_support::FakeDrives as Fake;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
fn touch(root: &Path, path: &str) {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(place, b"x").unwrap();
}

fn setup(home: &Path, apps: OtherApps) -> Setup {
    Setup {
        folders: Folders {
            home: home.to_path_buf(),
            drives: Fake::here().into_drives(),
            list_drives: false,
        },
        cache: None,
        scan: Vec::new(),
        apps,
    }
}

fn none(_: &str) -> Option<OsString> {
    None
}

#[test]
fn s19_20_only_folders_holding_a_model_suggested() {
    let scratch = Scratch::new("suggested");
    let home = scratch.join("home");
    let lm = home.join(".lmstudio").join("models");
    let older = home.join(".cache").join("lm-studio").join("models");
    let downloads = scratch.join("downloads");
    let ollama = scratch.join("ollama");
    let usual_ollama = home.join(".ollama").join("models");
    touch(&lm, "publisher/model/deep/Tiny-Q4_K_M.gguf");
    // Nothing that counts: plain files, a hidden folder's model, a
    // calibration file, macOS metadata (S-19.45).
    touch(&older, "notes.txt");
    touch(&older, ".hidden/x.gguf");
    touch(&older, "imatrix.gguf");
    touch(&older, "._x.gguf");
    touch(&older, "training_args.bin");
    touch(&downloads, "org/repo/pytorch_model-00001-of-00002.bin");
    let escaped = serde_json::to_string(&downloads.to_string_lossy()).unwrap();
    let settings = home.join(".lmstudio").join("settings.json");
    fs::write(&settings, format!("{{\"downloadsFolder\": {escaped}}}")).unwrap();
    pulled(&ollama, "registry.ollama.ai/library/tiny/latest", b"tiny");
    // A manifest whose model file is missing.
    let missing = layer("model", "sha256:0000");
    manifest(
        &usual_ollama,
        "registry.ollama.ai/library/gone/latest",
        &serde_json::json!({"layers": [missing]}),
    );
    assert!(!blob_file(&usual_ollama, "sha256:0000").exists());
    let apps = OtherApps {
        lm_studio_settings: Some(settings),
        lm_studio: vec![lm.clone(), older, lm.clone()],
        ollama: vec![ollama.clone(), usual_ollama],
        hermes: vec![home.join("hermes-models")],
        links: scratch.join("links"),
    };
    let found = suggested(&setup(&home, apps), &none);
    assert_eq!(found, [real(&downloads), real(&lm), real(&ollama)]);
}

#[test]
fn s19_20_s2_18_s2_19_refused_places_are_never_suggested() {
    let scratch = Scratch::new("suggested-refused");
    let home = scratch.join("home");
    let system = scratch.join("sys");
    let keys = scratch.join(".ssh");
    touch(&system, "x.gguf");
    touch(&keys, "x.gguf");
    let apps = OtherApps {
        lm_studio: vec![system.clone(), keys],
        // Named as text only, never made.
        ollama: vec![
            PathBuf::from(r"\\server\models"),
            scratch.join(".unsloth").join("models"),
        ],
        links: scratch.join("links"),
        ..OtherApps::default()
    };
    let system_real = real(&system);
    let var = |name: &str| (name == "SystemRoot").then(|| OsString::from(&system_real));
    let found = suggested(&setup(&home, apps), &var);
    if cfg!(windows) {
        assert!(found.is_empty());
    } else {
        // SystemRoot does not mark a Unix folder as a system folder.
        assert_eq!(found, [system_real]);
    }
}

#[test]
fn s19_20_weights_names() {
    for name in [
        "Tiny-Q4_K_M.gguf",
        "x.GGUF",
        "model.safetensors",
        "pytorch_model.bin",
        "pytorch_model-00001-of-00002.bin",
        "model.bin",
        "adapter_model.bin",
        "consolidated.00.bin",
    ] {
        assert!(is_weights(name), "{name}");
    }
    for name in [
        "imatrix.gguf",
        "Tiny-imatrix.gguf",
        "training_args.bin",
        "optimizer.bin",
        "._x.gguf",
        "notes.txt",
        "model.pth",
    ] {
        assert!(!is_weights(name), "{name}");
    }
}
