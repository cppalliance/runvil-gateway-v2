//! Clear (S-19.38) in a stand-in home inside each test's own folder: the
//! Gateway's own folders, a stand-in Ollama folder, scan and remembered
//! folders, all made here; nothing outside the test's folder is named.

use super as ask;
use super::Setup;
use super::measure::Os;
use super::measure::Own;
use crate::ConfiguredModel as LocalModel;
use crate::RuntimeModelState as State;
use crate::browse::Folders;
use crate::disk::others::OtherApps;
use crate::disk::scan::ScanDir;
use crate::found::tests::download;
use crate::remove::tests::link_folder;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
pub(super) type Library = crate::Library<Models>;
use gateway_platform::test_support::FakeDrives as Fake;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
pub(super) fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

/// Every entry below `folder` (links not followed): its path and size.
pub(super) fn snapshot(folder: &Path) -> Vec<(PathBuf, u64)> {
    let mut found = Vec::new();
    let mut pending = vec![folder.to_path_buf()];
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).unwrap().flatten() {
            let meta = fs::symlink_metadata(entry.path()).unwrap();
            if meta.is_dir() && !meta.file_type().is_symlink() {
                pending.push(entry.path());
            }
            found.push((entry.path(), meta.len()));
        }
    }
    found.sort();
    found
}

/// The program's folders of the home in `scratch`.
pub(super) fn own(scratch: &Scratch) -> Own {
    let state = scratch.join("home").join(".runvil");
    Own {
        runtime: state.join("runtime"),
        models: state.join("models"),
        llama: state.join("llama.cpp"),
        logs: state.join("logs"),
        settings: state.join("gateway.toml"),
        state,
    }
}

/// A library of the home in `scratch` with the folders `own`, the entries
/// `entries` and the states `models`, then `more` builders.
pub(super) fn made(
    scratch: &Scratch,
    own: &Own,
    entries: Vec<LocalModel>,
    models: &Models,
    more: impl FnOnce(Library) -> Library,
) -> Arc<Library> {
    let home = scratch.join("home");
    fs::create_dir_all(&home).unwrap();
    let setup = Setup {
        home: home.clone(),
        temp: scratch.join("temp"),
        hf_cache: home.join(".cache").join("huggingface").join("hub"),
        hf_setting: false,
        own: own.clone(),
        var: Arc::new(|_| None),
        ask: ask::nobody(),
        os: Os::current(),
    };
    let library = Library::new(own.models.clone(), entries, models.clone())
        .unwrap()
        .with_folders(Folders {
            home,
            drives: Fake::here().into_drives(),
            list_drives: false,
        })
        .with_caches(setup);
    Arc::new(more(library))
}

pub(super) fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

pub(super) fn clear(library: &Library, keys: &[&str]) -> Vec<Value> {
    let keys: Vec<String> = keys.iter().map(|key| (*key).to_owned()).collect();
    library
        .clear_now(&keys)
        .into_iter()
        .map(|result| serde_json::to_value(result).unwrap())
        .collect()
}

pub(super) fn in_use(path: &Path) -> Value {
    Value::String(format!(
        "{} is in use",
        fs::canonicalize(path)
            .unwrap()
            .to_string_lossy()
            .trim_start_matches(r"\\?\")
    ))
}

pub(super) async fn row(library: &Arc<Library>, key: &str) -> Value {
    let sizes = serde_json::to_value(Arc::clone(library).cache_sizes(true).await.unwrap()).unwrap();
    sizes["caches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap()
        .clone()
}

/// The stand-in Ollama folder in `scratch` with the tags `tiny` and
/// `other`, beside the link folder of `own`.
fn ollama(scratch: &Scratch, own: &Own) -> OtherApps {
    use crate::disk::ollama::tests::pulled;
    let folder = scratch.join("ollama");
    pulled(
        &folder,
        "registry.ollama.ai/library/tiny/latest",
        b"tiny weights",
    );
    pulled(
        &folder,
        "registry.ollama.ai/library/other/latest",
        b"other weights",
    );
    OtherApps {
        lm_studio_settings: None,
        lm_studio: Vec::new(),
        ollama: vec![folder],
        hermes: Vec::new(),
        links: crate::links::folder(&own.runtime),
    }
}

#[tokio::test]
async fn s19_38_runtime_cleared_except_in_use_links_and_copies() {
    let scratch = Scratch::new("clear-runtime");
    let own = own(&scratch);
    let runtime = &own.runtime;
    write(&runtime.join("work").join("a.bin"), 5);
    write(&runtime.join("llama-slots").join("resume-1-slot0.bin"), 3);
    // A copy whose owner runs (this test), and a leftover whose owner
    // does not. Unix conservatively treats an uninspectable PID as running.
    let used_copy = runtime.join("llama-cpu-0123456789abcdef");
    write(&used_copy.join("llama-server.exe"), 4);
    fs::write(
        used_copy.join("runvil-gateway-owner.pid"),
        std::process::id().to_string(),
    )
    .unwrap();
    let old_copy = runtime.join("llama-cpu-fedcba9876543210");
    write(&old_copy.join("llama-server.exe"), 6);
    fs::write(old_copy.join("runvil-gateway-owner.pid"), "4294967295").unwrap();
    // Links to two Ollama tags; `tiny` is loading.
    let apps = ollama(&scratch, &own);
    let probe = made(
        &scratch,
        &own,
        Vec::new(),
        &Models::new(Vec::<String>::new(), 0),
        {
            let apps = apps.clone();
            move |library| library.with_other_apps(apps)
        },
    );
    let known = crate::scan(&own.models, &probe.sources, &[]);
    let mut names = Vec::new();
    let mut tag_folders = Vec::new();
    for model in known.iter().filter(|model| model.ollama.is_some()) {
        let tag = model.ollama.as_ref().unwrap();
        let files = model.files.as_ref().unwrap();
        crate::links::make(&apps.links, tag, &files[0], None).unwrap();
        names.push(model.name.clone());
        tag_folders.push(crate::links::tag_folder(&apps.links, tag));
    }
    assert_eq!(names.len(), 2, "{names:?}");
    let ollama_before = snapshot(&scratch.join("ollama"));
    let models = Models::new(names.clone(), 0);
    let loading = names.iter().position(|name| name.contains("tiny")).unwrap();
    assert!(models.try_begin(&names[loading], State::Loading));
    let library = made(&scratch, &own, Vec::new(), &models, move |library| {
        library.with_other_apps(apps)
    });
    // The work file and saved conversation go; links free nothing.
    // The leftover copy goes only when its owner's exit can be established.
    let before = row(&library, "gateway_runtime").await;
    let freed = if cfg!(windows) { 5 + 3 + 6 + 10 } else { 5 + 3 };
    let removed = if cfg!(windows) { 2 } else { 1 };
    assert_eq!(before["clear_size_bytes"], freed, "{before}");
    assert_eq!(before["clear_entry_count"], removed, "{before}");
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(results.len(), 1);
    let result = &results[0];
    assert_eq!(result["key"], "gateway_runtime");
    assert_eq!(result["freed_bytes"], freed, "{result}");
    assert_eq!(result["removed_entries"], removed, "{result}");
    let mut errors: Vec<Value> = result["errors"].as_array().unwrap().clone();
    errors.sort_by_key(ToString::to_string);
    let mut expected = vec![in_use(&used_copy), in_use(&tag_folders[loading])];
    if !cfg!(windows) {
        expected.push(in_use(&old_copy));
    }
    expected.sort_by_key(ToString::to_string);
    assert_eq!(errors, expected);
    assert!(!runtime.join("work").exists());
    assert_eq!(old_copy.exists(), !cfg!(windows));
    // The save folder stays while a model starts, emptied.
    assert_eq!(
        fs::read_dir(runtime.join("llama-slots")).unwrap().count(),
        0
    );
    assert!(used_copy.join("llama-server.exe").is_file());
    assert!(tag_folders[loading].is_dir());
    assert!(
        !tag_folders[1 - loading].exists(),
        "the unused tag's links go"
    );
    // Ollama's own files are never touched.
    assert_eq!(snapshot(&scratch.join("ollama")), ollama_before);
}

#[tokio::test]
async fn s19_38_models_folder_cleared_except_scan_and_remembered_folders_and_in_use() {
    let scratch = Scratch::new("clear-models");
    let own = own(&scratch);
    let models_dir = &own.models;
    download(
        models_dir,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let busy = download(
        models_dir,
        ("acme", "Busy-GGUF", "Q8_0"),
        &[("Busy-Q8_0.gguf", b"busy weights")],
        None,
        true,
    );
    write(&models_dir.join("hand.gguf"), 9);
    let scan = models_dir.join("scan");
    write(&scan.join("s.gguf"), 4);
    let chosen = models_dir.join("chosen");
    write(&chosen.join("rev").join("c.gguf"), 4);
    let remembered = format!(
        "folders = [{}]\n",
        serde_json::to_string(&chosen.to_string_lossy()).unwrap()
    );
    fs::create_dir_all(&own.state).unwrap();
    fs::write(own.state.join("download-folders.toml"), remembered).unwrap();
    let scan_before = snapshot(&scan);
    let chosen_before = snapshot(&chosen);
    let models = Models::new(["acme/Busy-GGUF:Q8_0".to_owned()], 0);
    assert!(models.try_begin("acme/Busy-GGUF:Q8_0", State::Loading));
    let dirs = vec![ScanDir::in_file(&scan, false)];
    let library = made(&scratch, &own, Vec::new(), &models, move |library| {
        library.with_scan_dirs(dirs)
    });
    // Not named: the models folder is never touched.
    let untouched = snapshot(models_dir);
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(results[0]["errors"], serde_json::json!([]));
    assert_eq!(snapshot(models_dir), untouched);
    let tiny = files_size(&models_dir.join("acme").join("Tiny-GGUF"));
    let results = clear(&library, &["gateway_models"]);
    let result = &results[0];
    assert!(scan.is_dir(), "{result}");
    assert_eq!(snapshot(&scan), scan_before);
    assert!(chosen.is_dir(), "{result}");
    assert_eq!(snapshot(&chosen), chosen_before);
    assert!(models_dir.is_dir(), "the folder itself stays");
    assert_eq!(result["freed_bytes"], tiny + 9, "{result}");
    // Directly in the folder only `hand.gguf` goes: `acme` holds the repo
    // in use, and the scan and remembered folders stay.
    assert_eq!(result["removed_entries"], 1, "{result}");
    assert_eq!(result["errors"], serde_json::json!([in_use(&busy)]));
    assert!(!models_dir.join("acme").join("Tiny-GGUF").exists());
    assert!(!models_dir.join("hand.gguf").exists());
    assert!(busy.join("Busy-Q8_0.gguf").is_file());
}

/// The bytes of every file below `folder`.
fn files_size(folder: &Path) -> u64 {
    snapshot(folder)
        .iter()
        .filter(|(path, _)| path.is_file())
        .map(|(_, size)| size)
        .sum()
}

#[tokio::test]
async fn s19_26_s19_38_clear_keeps_files_local_model_entries_name_by_path() {
    let scratch = Scratch::new("clear-entries");
    let own = own(&scratch);
    let models_dir = &own.models;
    download(
        models_dir,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let mine = models_dir.join("mine").join("Mine.gguf");
    write(&mine, 11);
    let entries = vec![
        entry("mine", &mine.to_string_lossy()),
        entry("tiny", "acme/Tiny-GGUF:Q8_0"),
    ];
    let models = Models::new(["mine".to_owned(), "tiny".to_owned()], 0);
    let library = made(&scratch, &own, entries, &models, |library| library);
    let before = row(&library, "gateway_models").await;
    let whole = before["size_bytes"].as_u64().unwrap();
    assert_eq!(before["clear_size_bytes"], whole - 11, "{before}");
    assert_eq!(before["clear_entry_count"], 1, "{before}");
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["errors"], serde_json::json!([]));
    assert_eq!(results[0]["freed_bytes"], whole - 11);
    assert_eq!(fs::read(&mine).unwrap().len(), 11);
    assert!(!models_dir.join("acme").exists());
    // The download an entry names by `org/repo:QUANT` is cleared: the entry
    // stays listed, not downloaded (decision 224).
    let rows = Arc::clone(&library).rows(true).await.unwrap();
    let rows = serde_json::to_value(rows).unwrap();
    let tiny = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "tiny")
        .unwrap();
    assert_eq!(tiny["downloaded"], false);
    let mine_row = rows
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["name"] == "mine")
        .unwrap();
    assert_eq!(mine_row["downloaded"], true);
}

#[tokio::test]
async fn s19_38_a_link_or_junction_is_removed_never_followed() {
    let scratch = Scratch::new("clear-junction");
    let own = own(&scratch);
    let outside = scratch.join("outside");
    write(&outside.join("keep.gguf"), 8);
    fs::create_dir_all(&own.runtime).unwrap();
    link_folder(&outside, &own.runtime.join("leads-out"));
    let models = Models::new(Vec::<String>::new(), 0);
    let library = made(&scratch, &own, Vec::new(), &models, |library| library);
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(results[0]["errors"], serde_json::json!([]));
    assert_eq!(results[0]["freed_bytes"], 0);
    assert_eq!(results[0]["removed_entries"], 1);
    assert!(fs::symlink_metadata(own.runtime.join("leads-out")).is_err());
    assert_eq!(fs::read(outside.join("keep.gguf")).unwrap().len(), 8);
}

#[tokio::test]
async fn s19_38_other_keys_refused_with_blocked_reason() {
    let scratch = Scratch::new("clear-refused");
    let own = own(&scratch);
    let home = scratch.join("home");
    write(&home.join(r"AppData\Local\uv\Cache\a"), 3);
    write(
        &home.join(r".cache\huggingface\hub\models--a--b\blobs\x"),
        3,
    );
    write(&own.llama.join("llama-server.exe"), 3);
    write(&own.logs.join("gateway.log"), 3);
    // The runtime folder is a junction: its check refuses it.
    let elsewhere = scratch.join("elsewhere");
    write(&elsewhere.join("work.bin"), 3);
    fs::create_dir_all(&own.state).unwrap();
    link_folder(&elsewhere, &own.runtime);
    let before = snapshot(&scratch.join("home"));
    let elsewhere_before = snapshot(&elsewhere);
    let models = Models::new(Vec::<String>::new(), 0);
    let library = made(&scratch, &own, Vec::new(), &models, |library| library);
    let results = clear(
        &library,
        &[
            "uv",
            "hf_hub",
            "gateway_llama_cpp",
            "gateway_logs",
            "gateway_runtime",
        ],
    );
    let errors: Vec<(&str, &Value, &Value)> = results
        .iter()
        .map(|result| {
            (
                result["key"].as_str().unwrap(),
                &result["errors"][0],
                &result["freed_bytes"],
            )
        })
        .collect();
    assert_eq!(
        errors,
        [
            (
                "uv",
                &Value::from(
                    "This cache belongs to another program; the Gateway only clears its own."
                ),
                &Value::from(0)
            ),
            (
                "hf_hub",
                &Value::from("The Gateway never deletes from the Hugging Face cache."),
                &Value::from(0)
            ),
            (
                "gateway_llama_cpp",
                &Value::from("The Gateway never clears its llama.cpp install."),
                &Value::from(0)
            ),
            (
                "gateway_logs",
                &Value::from("The Gateway never clears its logs."),
                &Value::from(0)
            ),
            (
                "gateway_runtime",
                &Value::from(format!(
                    "Cache root is a symlink: {}",
                    own.runtime.display()
                )),
                &Value::from(0)
            ),
        ]
    );
    assert_eq!(snapshot(&scratch.join("home")), before);
    assert_eq!(snapshot(&elsewhere), elsewhere_before);
}

#[tokio::test]
async fn s19_38_s19_34_the_program_s_other_folders_and_settings_are_kept() {
    let scratch = Scratch::new("clear-program");
    let mut own = own(&scratch);
    // The models folder inside the runtime folder, the settings beside its
    // files: clearing the runtime never empties the models folder, and
    // clearing the models folder never the settings.
    own.models = own.runtime.join("models");
    own.settings = own.models.join("my.toml");
    write(&own.models.join("acme").join("x.gguf"), 2);
    for name in ["my.toml", "my.secrets.toml", "my.toml.next", ".env"] {
        write(&own.models.join(name), 1);
    }
    write(&own.runtime.join("work.bin"), 3);
    let models = Models::new(Vec::<String>::new(), 0);
    let library = made(&scratch, &own, Vec::new(), &models, |library| library);
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(results[0]["freed_bytes"], 3);
    assert!(own.models.join("acme").join("x.gguf").is_file());
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 2);
    for name in ["my.toml", "my.secrets.toml", "my.toml.next", ".env"] {
        assert!(own.models.join(name).is_file(), "{name}");
    }
    // A models folder that is the state folder keeps everything in it.
    let mut own_state = self::own(&scratch);
    own_state.models = own_state.state.clone();
    write(&own_state.state.join("secret.key"), 1);
    write(&own_state.state.join("acme").join("y.gguf"), 1);
    let library = made(&scratch, &own_state, Vec::new(), &models, |library| library);
    let before = snapshot(&own_state.state);
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 0);
    assert_eq!(snapshot(&own_state.state), before);
}
