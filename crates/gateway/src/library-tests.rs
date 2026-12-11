use super::FOUND_CONTEXT;
use super::Library;
use super::found::tests::download;
use super::gguf::tests::Builder;
use super::gguf::tests::qwen3;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
fn plain_upstream() -> crate::llama::models::Upstream {
    crate::llama::models::Upstream {
        port: 1,
        key: String::new(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

fn entry(name: &str, source: &str, context: Option<u32>) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        context,
        ..LocalModel::default()
    }
}

fn library(models_dir: &Path, entries: Vec<LocalModel>) -> (Arc<Library>, Models) {
    let names: Vec<String> = entries.iter().map(|model| model.name.clone()).collect();
    let models = Models::new(names, 0);
    (
        Arc::new(Library::new(models_dir.to_path_buf(), entries, models.clone()).unwrap()),
        models,
    )
}

async fn rows(library: &Arc<Library>, paths: bool) -> Vec<Value> {
    Arc::clone(library)
        .rows(paths)
        .await
        .unwrap()
        .iter()
        .map(|row| serde_json::to_value(row).unwrap())
        .collect()
}

#[tokio::test]
async fn s9_7_s19_7_s19_14_the_settings_models_then_the_downloads() {
    let scratch = Scratch::new("library-rows");
    let models_dir = scratch.join("models");
    let tiny = download(
        &models_dir,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        Some(("mmproj-f16.gguf", b"eyes")),
        true,
    );
    let (library, _) = library(
        &models_dir,
        vec![entry("Qwen3-4B", "Qwen/Qwen3-4B-GGUF:Q4_K_M", Some(32_768))],
    );
    let listed = rows(&library, true).await;
    assert_eq!(listed.len(), 2);
    assert_eq!(
        listed[0],
        json!({
            "name": "Qwen3-4B", "title": "Qwen3-4B-GGUF", "author": "Qwen",
            "quant": "Q4_K_M", "repo": "Qwen/Qwen3-4B-GGUF:Q4_K_M",
            "downloaded": false, "size_bytes": 0, "location": null,
            "removable": false, "files": null, "added_by": "config",
            "state": "unloaded", "error": null, "loaded": false,
            "reload_required": false, "memory_warning": null
        })
    );
    assert_eq!(
        listed[1],
        json!({
            "name": "acme/Tiny-GGUF:Q8_0", "title": "Tiny-GGUF", "author": "acme",
            "quant": "Q8_0", "repo": "acme/Tiny-GGUF:Q8_0",
            "downloaded": true, "size_bytes": 11, "location": "gateway",
            "removable": true,
            "files": [
                tiny.join("Tiny-Q8_0.gguf").to_string_lossy(),
                tiny.join("mmproj-f16.gguf").to_string_lossy()
            ],
            "added_by": "download", "state": "unloaded", "error": null,
            "loaded": false, "reload_required": false, "memory_warning": null
        })
    );
}

#[tokio::test]
async fn s11_4_s12_37_s9_7_a_loaded_model_below_32768_tokens_carries_the_note() {
    use crate::llama::models::{Fields, Listing};
    use crate::llama::template_check::Thinking;
    let scratch = Scratch::new("library-note");
    let models_dir = scratch.join("models");
    for repo in ["Small-GGUF", "Big-GGUF"] {
        download(
            &models_dir,
            ("acme", repo, "Q8_0"),
            &[("Model-Q8_0.gguf", b"weights")],
            None,
            true,
        );
    }
    let (library, models) = library(&models_dir, Vec::new());
    let warnings = |listed: &[Value]| -> Vec<Value> {
        listed
            .iter()
            .map(|row| row["memory_warning"].clone())
            .collect()
    };
    assert_eq!(
        warnings(&rows(&library, true).await),
        [Value::Null, Value::Null],
        "none while not running (S-12.37)"
    );
    for (name, own_limit) in [
        ("acme/Small-GGUF:Q8_0", Some(8192)),
        ("acme/Big-GGUF:Q8_0", None),
    ] {
        let listing = Listing {
            context: Some(own_limit.unwrap_or(32_768)),
            thinking: Thinking::Never,
            own_limit,
            fields: Fields::default(),
            file: crate::llama::models::FileFacts::default(),
        };
        let upstream = plain_upstream();
        models.ready(name, listing, upstream);
    }
    let listed = rows(&library, true).await;
    let note = "This model's own limit is 8,192 tokens, below the 32,768 that Workshop's chat \
                needs, so Workshop's chat may not accept it.";
    let by_name = |name: &str| {
        listed
            .iter()
            .find(|row| row["name"] == json!(name))
            .unwrap()
            .clone()
    };
    assert_eq!(
        by_name("acme/Small-GGUF:Q8_0")["memory_warning"],
        json!(note)
    );
    assert_eq!(by_name("acme/Big-GGUF:Q8_0")["memory_warning"], Value::Null);
    assert_eq!(
        models.memory_warning("acme/Small-GGUF:Q8_0").as_deref(),
        Some(note)
    );
}

#[tokio::test]
async fn s9_7_a_settings_model_once_downloaded_is_listed_once() {
    let scratch = Scratch::new("library-once");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("Qwen", "Qwen3-4B-GGUF", "Q4_K_M"),
        &[("Qwen3-4B-Q4_K_M.gguf", b"weights")],
        None,
        true,
    );
    let (library, _) = library(
        &models_dir,
        vec![entry("Qwen3-4B", "qwen/qwen3-4b-gguf:q4_k_m", None)],
    );
    let listed = rows(&library, true).await;
    assert_eq!(listed.len(), 1, "{listed:?}");
    assert_eq!(listed[0]["downloaded"], json!(true));
    assert_eq!(listed[0]["size_bytes"], json!(7));
    assert_eq!(listed[0]["removable"], json!(true));
    assert_eq!(listed[0]["location"], json!("gateway"));
}

#[tokio::test]
async fn s9_7_s3_9_states_and_errors_come_from_the_models_and_paths_are_hidden_from_the_key() {
    let scratch = Scratch::new("library-states");
    let models_dir = scratch.join("models");
    let file = scratch.join("gguf").join("Mine-Q4_K_M.gguf");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"x").unwrap();
    let location = file.to_string_lossy().into_owned();
    let (library, models) = library(
        &models_dir,
        vec![
            entry(&location, &location, None),
            entry("broken", "Qwen/Qwen3-4B-GGUF:Q4_K_M", None),
        ],
    );
    models.failed(
        "broken",
        &format!("model \"broken\": cannot read {location}"),
    );
    let cookie = rows(&library, true).await;
    assert_eq!(cookie[0]["name"], json!(location));
    assert_eq!(cookie[0]["title"], json!("Mine-Q4_K_M"));
    assert_eq!(cookie[0]["author"], json!("local file"));
    assert_eq!(cookie[0]["quant"], json!("GGUF"));
    assert_eq!(cookie[0]["location"], json!("path"));
    assert_eq!(cookie[0]["removable"], json!(false));
    assert_eq!(cookie[0]["files"], json!([location]));
    assert_eq!(cookie[1]["state"], json!("failed"));
    assert_eq!(
        cookie[1]["error"],
        json!(format!("model \"broken\": cannot read {location}"))
    );
    let key = rows(&library, false).await;
    let code = key[0]["name"].as_str().unwrap();
    assert!(code.starts_with("loc:") && code.len() == 36, "{code}");
    assert_eq!(key[0]["files"], json!([""]));
    assert_eq!(
        key[1]["error"],
        json!("model \"broken\": cannot read <path>")
    );
}

#[tokio::test]
async fn s9_17_s9_16_details_read_the_header() {
    let scratch = Scratch::new("library-details");
    let models_dir = scratch.join("models");
    let header = qwen3().bytes();
    download(
        &models_dir,
        ("acme", "Vision-GGUF", "Q4_K_M"),
        &[("Vision-Q4_K_M.gguf", &header)],
        Some(("mmproj-f16.gguf", b"eyes")),
        true,
    );
    let size = header.len() as u64 + 4;
    let (library, _) = library(&models_dir, Vec::new());
    let details = Arc::clone(&library)
        .details("acme/Vision-GGUF:Q4_K_M".to_owned())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::to_value(&details).unwrap(),
        json!({
            "model": "acme/Vision-GGUF:Q4_K_M", "name": "acme/Vision-GGUF:Q4_K_M",
            "vision": true, "embedding": false, "gguf": true, "quant": "Q4_K_M",
            "native_context": 40_960, "size_bytes": size, "downloaded": true,
            "loaded": false,
            "load_settings": {
                "context": FOUND_CONTEXT, "gpu_layers": "auto", "parallel": null,
                "extra_args": [], "gpus": null, "tensor_split": null
            }
        })
    );
    // The repo's plain name is its preferred quant's (S-9.22, S-9.11).
    let plain = Arc::clone(&library)
        .details("acme/Vision-GGUF".to_owned())
        .await
        .unwrap()
        .unwrap();
    let plain = serde_json::to_value(&plain).unwrap();
    assert_eq!(plain["model"], "acme/Vision-GGUF");
    assert_eq!(plain["name"], "acme/Vision-GGUF:Q4_K_M");
    assert!(
        Arc::clone(&library)
            .details("nothing".to_owned())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn s9_17_a_file_named_by_its_path_by_its_public_name_with_the_headers_file_type() {
    let scratch = Scratch::new("library-path");
    let file = scratch.join("Small-Embedding.gguf");
    let header = Builder::new()
        .string("general.architecture", "llama")
        .u32("general.file_type", 7)
        .u32("llama.context_length", 2_048)
        .bytes();
    fs::write(&file, &header).unwrap();
    let location = file.to_string_lossy().into_owned();
    let (library, _) = library(
        &scratch.join("models"),
        vec![entry(&location, &location, Some(4_096))],
    );
    let details = Arc::clone(&library)
        .details("Small-Embedding".to_owned())
        .await
        .unwrap()
        .unwrap();
    let details = serde_json::to_value(&details).unwrap();
    assert_eq!(details["name"], json!("Small-Embedding"));
    assert_eq!(details["quant"], json!("Q8_0"));
    assert_eq!(details["embedding"], json!(true));
    assert_eq!(details["vision"], json!(false));
    assert_eq!(details["native_context"], json!(2_048));
    assert_eq!(details["load_settings"]["context"], json!(4_096));
}

#[tokio::test]
async fn s9_17_a_bad_or_missing_file_leaves_the_values_unknown() {
    let scratch = Scratch::new("library-bad");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("acme", "Bad-GGUF", "Q4_0"),
        &[("Bad-Q4_0.gguf", b"GGUF\x03\x00\x00\x00garbage")],
        None,
        true,
    );
    let (library, _) = library(
        &models_dir,
        vec![entry("missing", "Qwen/Qwen3-4B-GGUF:Q4_K_M", Some(8_192))],
    );
    let bad = Arc::clone(&library)
        .details("acme/Bad-GGUF:Q4_0".to_owned())
        .await
        .unwrap()
        .unwrap();
    let bad = serde_json::to_value(&bad).unwrap();
    assert_eq!(bad["native_context"], json!(null));
    assert_eq!(bad["quant"], json!("Q4_0"));
    // An unknown maximum: 32,768, as S-11.4 reads (OVERNIGHT-DECISIONS.md 162).
    assert_eq!(bad["load_settings"]["context"], json!(32_768));
    let missing = Arc::clone(&library)
        .details("missing".to_owned())
        .await
        .unwrap()
        .unwrap();
    let missing = serde_json::to_value(&missing).unwrap();
    assert_eq!(missing["downloaded"], json!(false));
    assert_eq!(missing["size_bytes"], json!(null));
    assert_eq!(missing["native_context"], json!(null));
    assert_eq!(missing["load_settings"]["context"], json!(8_192));
}

#[test]
fn s9_16_a_header_is_read_again_once_the_file_changes() {
    let scratch = Scratch::new("library-remembered");
    let file = scratch.join("m.gguf");
    fs::write(&file, qwen3().bytes()).unwrap();
    let (library, _) = library(&scratch.join("models"), Vec::new());
    let read = || {
        library
            .header(&file)
            .and_then(|header| header.context_length)
    };
    assert_eq!(read(), Some(40_960));
    // The same size and modification time: the header remembered is used.
    let modified = fs::metadata(&file).unwrap().modified().unwrap();
    let mut same_size = qwen3().bytes();
    let key = b"qwen3.context_length";
    let at = same_size.windows(key.len()).position(|w| w == key).unwrap() + key.len() + 4;
    same_size[at..at + 4].copy_from_slice(&12_345u32.to_le_bytes());
    fs::write(&file, &same_size).unwrap();
    fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(modified)
        .unwrap();
    assert_eq!(read(), Some(40_960), "remembered, not read again");
    let changed = Builder::new()
        .string("general.architecture", "qwen3")
        .u32("qwen3.context_length", 1_024)
        .bytes();
    fs::write(&file, &changed).unwrap();
    assert_eq!(read(), Some(1_024));
    fs::remove_file(&file).unwrap();
    assert_eq!(read(), None);
}

#[tokio::test]
async fn s19_3_a_settings_file_spelled_another_way_is_listed_once() {
    let scratch = Scratch::new("library-same-file");
    let models_dir = scratch.join("models");
    let repo_dir = download(
        &models_dir,
        ("acme", "R-GGUF", "Q4_0"),
        &[("R-Q4_0.gguf", b"weights")],
        None,
        true,
    );
    let spelled = format!(
        "{}/./sub/../R-Q4_0.gguf",
        repo_dir.to_string_lossy().replace('\\', "/")
    );
    fs::create_dir_all(repo_dir.join("sub")).unwrap();
    let (library, _) = library(&models_dir, vec![entry("mine", &spelled, None)]);
    let listed = rows(&library, true).await;
    let names: Vec<&str> = listed
        .iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["mine"], "the download runs the same file (S-19.3)");
}

#[tokio::test]
async fn s9_10_a_public_name_finds_the_loaded_model_first() {
    use crate::llama::models::{Fields, Listing};
    use crate::llama::template_check::Thinking;
    let scratch = Scratch::new("library-public");
    let first = scratch.join("a").join("Same.gguf");
    let second = scratch.join("b").join("Same.gguf");
    for file in [&first, &second] {
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, b"x").unwrap();
    }
    let (first, second) = (
        first.to_string_lossy().into_owned(),
        second.to_string_lossy().into_owned(),
    );
    let (library, models) = library(
        &scratch.join("models"),
        vec![
            entry(&first, &first, Some(1)),
            entry(&second, &second, Some(2)),
        ],
    );
    let ask = || Arc::clone(&library).details("Same".to_owned());
    let found = ask().await.unwrap().unwrap();
    assert_eq!(
        found.load_settings.as_ref().unwrap().context,
        Some(1),
        "none loaded: the first"
    );
    let listing = Listing {
        context: Some(2),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: crate::llama::models::FileFacts::default(),
    };
    let upstream = plain_upstream();
    models.ready(&second, listing, upstream);
    let found = ask().await.unwrap().unwrap();
    assert_eq!(
        found.load_settings.as_ref().unwrap().context,
        Some(2),
        "the loaded one"
    );
    assert!(found.loaded);
}

#[tokio::test]
async fn s9_7_s9_17_a_hung_disk_is_waited_for_only_so_long() {
    let scratch = Scratch::new("library-hung");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("Qwen", "Qwen3-4B-GGUF", "Q4_K_M"),
        &[("Qwen3-4B-Q4_K_M.gguf", b"weights")],
        None,
        true,
    );
    let entries = vec![entry("Qwen3-4B", "Qwen/Qwen3-4B-GGUF:Q4_K_M", Some(9))];
    let models = Models::new(["Qwen3-4B".to_owned()], 0);
    let library = Arc::new(
        Library::new(models_dir, entries, models)
            .unwrap()
            .with_wait(Duration::from_millis(200)),
    );
    // A scan stuck on the disk.
    let (release, held) = std::sync::mpsc::channel::<()>();
    let stuck = Arc::clone(&library);
    let blocked = tokio::spawn(async move {
        stuck
            .scans
            .run((), Duration::from_secs(30), move || {
                let _ = held.recv();
                Vec::new()
            })
            .await
    });
    while !library.scans.running(&()) {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let started = Instant::now();
    let listed = rows(&library, true).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0]["name"], json!("Qwen3-4B"));
    assert_eq!(listed[0]["downloaded"], json!(false), "not known yet");
    let details = Arc::clone(&library)
        .details("Qwen3-4B".to_owned())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(details.load_settings.as_ref().unwrap().context, Some(9));
    release.send(()).unwrap();
    blocked.await.unwrap();
    let listed = rows(&library, true).await;
    assert_eq!(
        listed[0]["downloaded"],
        json!(true),
        "read once the disk answers"
    );
}
