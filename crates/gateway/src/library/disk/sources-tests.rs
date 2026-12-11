//! Part 22c's places, through the library: files put into the models folder
//! by hand (S-19.8), hidden models (S-19.5), the default cache (S-19.40)
//! and a download's copies in the cache (S-17.18). Every folder is made
//! inside the test's own temporary folder ([`Scratch`]); the real caches
//! are never named.

use super::Sources;
use super::hf_cache::tests::snapshot;
use crate::library::Library;
use crate::library::found::tests::download;
use crate::library::remove::Failure;
use crate::library::remove::Refusal;
use crate::library::remove::remove_now;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::sync::Arc;
fn library(models_dir: &Path, entries: Vec<LocalModel>) -> Library {
    let names: Vec<String> = entries.iter().map(|model| model.name.clone()).collect();
    Library::new(models_dir.to_path_buf(), entries, Models::new(names, 0)).unwrap()
}

async fn rows(library: Library) -> Vec<Value> {
    Arc::new(library)
        .rows(true)
        .await
        .unwrap()
        .iter()
        .map(|row| serde_json::to_value(row).unwrap())
        .collect()
}

fn names(rows: &[Value]) -> Vec<String> {
    rows.iter()
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[tokio::test]
async fn s19_8_s19_14_a_file_put_in_the_models_folder_is_a_row_by_its_path() {
    let scratch = Scratch::new("sources-hand-put");
    let models = scratch.join("models");
    let cache = scratch.join("hub");
    download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"tiny")],
        None,
        true,
    );
    snapshot(
        &cache,
        "models--acme--Cached-GGUF",
        "1",
        &[("Cached-Q4_K_M.gguf", b"c")],
    );
    let file = models.join("My Model.gguf");
    fs::write(&file, b"mine!").unwrap();
    let projector = models.join("mmproj-mine-f16.gguf");
    fs::write(&projector, b"ey").unwrap();
    let listed = rows(library(&models, Vec::new()).with_hf_cache(cache, &|_| None)).await;
    // S-19.1's order: the models folder's downloads and files, then the
    // cache.
    assert_eq!(
        names(&listed),
        [
            "acme/Tiny-GGUF:Q8_0".to_owned(),
            text(&file),
            "acme/Cached-GGUF:Q4_K_M".to_owned()
        ]
    );
    assert_eq!(
        listed[1],
        json!({
            "name": text(&file), "title": "My Model", "author": "local file",
            "quant": "GGUF", "repo": null, "downloaded": true, "size_bytes": 7,
            "location": "gateway", "removable": true,
            "files": [text(&file), text(&projector)],
            "added_by": "models_folder", "state": "unloaded", "error": null,
            "loaded": false, "reload_required": false, "memory_warning": null
        })
    );
}

/// A `[[local_model]]` entry named `name` running `source`.
fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

#[tokio::test]
async fn s19_5_hidden_models_are_left_out_of_every_place_never_an_entry() {
    let scratch = Scratch::new("sources-hidden");
    let models = scratch.join("models");
    let cache = scratch.join("hub");
    for (org, repo, file) in [
        ("ggml-org", "models", "tiny-Q8_0.gguf"),
        ("acme", "Embed-GGUF", "Embed-Q8_0.gguf"),
        ("acme", "Kept-GGUF", "Kept-Q8_0.gguf"),
    ] {
        download(&models, (org, repo, "Q8_0"), &[(file, b"x")], None, true);
    }
    let stories = models.join("stories260k.gguf");
    fs::write(&stories, b"s").unwrap();
    fs::write(models.join("bge-small-en-v1.5-f16.gguf"), b"b").unwrap();
    snapshot(
        &cache,
        "models--ggml-org--models",
        "1",
        &[("m-Q4_K_M.gguf", b"m")],
    );
    let speech = snapshot(
        &cache,
        "models--acme--Speech-GGUF",
        "1",
        &[("Speech-Q8_0.gguf", b"s")],
    );
    fs::write(speech.join("config.json"), r#"{"model_type": "whisper"}"#).unwrap();
    snapshot(
        &cache,
        "models--acme--Chat-GGUF",
        "1",
        &[("Chat-Q8_0.gguf", b"c")],
    );
    // An entry naming a hidden file is never hidden.
    let entries = vec![entry("tiny", &text(&stories))];
    let listed = rows(
        library(&models, entries)
            .with_hf_cache(cache, &|_| None)
            .with_embedding_model(Some("acme/Embed:Q8_0")),
    )
    .await;
    assert_eq!(
        names(&listed),
        ["tiny", "acme/Kept-GGUF:Q8_0", "acme/Chat-GGUF:Q8_0"]
    );
}

#[tokio::test]
async fn s19_40_the_default_cache_is_listed_after_the_one_in_use() {
    let scratch = Scratch::new("sources-default-cache");
    let models = scratch.join("models");
    let in_use = scratch.join("hub");
    let default = scratch
        .join("home")
        .join(".cache")
        .join("huggingface")
        .join("hub");
    snapshot(
        &in_use,
        "models--acme--Now-GGUF",
        "1",
        &[("Now-Q8_0.gguf", b"n")],
    );
    snapshot(
        &default,
        "models--acme--Old-GGUF",
        "1",
        &[("Old-Q8_0.gguf", b"o")],
    );
    // The same repo in both: listed where it was found first (S-19.3).
    snapshot(
        &in_use,
        "models--acme--Both-GGUF",
        "1",
        &[("Both-Q8_0.gguf", b"1")],
    );
    snapshot(
        &default,
        "models--acme--Both-GGUF",
        "1",
        &[("Both-Q8_0.gguf", b"2")],
    );
    let both = library(&models, Vec::new())
        .with_hf_cache(in_use.clone(), &|_| None)
        .with_default_hf_cache(default.clone(), &|_| None);
    let listed = rows(both).await;
    assert_eq!(
        names(&listed),
        [
            "acme/Both-GGUF:Q8_0",
            "acme/Now-GGUF:Q8_0",
            "acme/Old-GGUF:Q8_0"
        ]
    );
    assert!(
        listed[0]["files"][0]
            .as_str()
            .unwrap()
            .starts_with(&text(&in_use))
    );
    assert_eq!(listed[2]["added_by"], "hf_cache");
    assert_eq!(listed[2]["removable"], false);
    // The default cache when it is the one in use: once.
    let same = library(&models, Vec::new())
        .with_hf_cache(default.clone(), &|_| None)
        .with_default_hf_cache(default.join("."), &|_| None);
    assert_eq!(rows(same).await.len(), 2);
}

#[tokio::test]
async fn s17_18_s19_14_a_download_with_a_file_in_the_cache_is_not_removable() {
    let scratch = Scratch::new("sources-cache-copy");
    let models = scratch.join("models");
    let cache = scratch.join("hub");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    fs::remove_file(repo_dir.join("Tiny-Q8_0.gguf")).unwrap();
    let place = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[("Tiny-Q8_0.gguf", b"weights")],
    );
    let listed = rows(library(&models, Vec::new()).with_hf_cache(cache.clone(), &|_| None)).await;
    assert_eq!(names(&listed), ["acme/Tiny-GGUF:Q8_0"], "listed once");
    assert_eq!(listed[0]["added_by"], "download");
    assert_eq!(listed[0]["location"], "hf_cache");
    assert_eq!(listed[0]["removable"], false);
    assert_eq!(
        listed[0]["files"],
        json!([text(&place.join("Tiny-Q8_0.gguf"))])
    );
    let sources = Sources {
        cache: Some(cache),
        ..Sources::default()
    };
    let refused = remove_now(&models, &sources, &[], "acme/Tiny-GGUF:Q8_0").unwrap_err();
    assert!(
        matches!(refused, Failure::Refused(Refusal::InHfCache(_))),
        "{refused:?}"
    );
    assert_eq!(fs::read(place.join("Tiny-Q8_0.gguf")).unwrap(), b"weights");
}

#[test]
fn s19_24_s17_18_an_entry_whose_download_is_a_cache_copy_gets_the_cache_text() {
    let scratch = Scratch::new("sources-entry-cache-copy");
    let models = scratch.join("models");
    let cache = scratch.join("hub");
    let repo_dir = download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    fs::remove_file(repo_dir.join("Tiny-Q8_0.gguf")).unwrap();
    let place = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[("Tiny-Q8_0.gguf", b"weights")],
    );
    let local = vec![entry("mine", "acme/Tiny-GGUF:Q8_0")];
    let sources = Sources {
        cache: Some(cache),
        ..Sources::default()
    };
    let refused = remove_now(&models, &sources, &local, "mine").unwrap_err();
    assert!(
        matches!(&refused, Failure::Refused(Refusal::InHfCache(name)) if name == "mine"),
        "{refused:?}"
    );
    assert_eq!(fs::read(place.join("Tiny-Q8_0.gguf")).unwrap(), b"weights");
}

#[tokio::test]
async fn s19_7_s18_17_a_folder_a_download_is_writing_lists_no_unrecorded_version() {
    use crate::download::pick::parse_source;
    use crate::downloads::Jobs;
    let scratch = Scratch::new("sources-busy");
    let models = scratch.join("models");
    // Finished: recorded. Being written: its model file is there, its
    // record not yet (the record is written last).
    download(
        &models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"eight")],
        None,
        true,
    );
    fs::write(
        models
            .join("acme")
            .join("Tiny-GGUF")
            .join("Tiny-Q4_K_M.gguf"),
        b"four",
    )
    .unwrap();
    let jobs = Jobs::default();
    let source = "acme/Tiny-GGUF:Q4_K_M";
    let job = jobs
        .table()
        .add(source.to_owned(), parse_source(source).unwrap());
    let listed = rows(library(&models, Vec::new()).with_jobs(jobs.clone())).await;
    assert_eq!(
        names(&listed),
        ["acme/Tiny-GGUF:Q8_0"],
        "the finished version stays; the one being written is not listed"
    );
    job.finished();
    let listed = rows(library(&models, Vec::new()).with_jobs(jobs)).await;
    assert_eq!(
        names(&listed),
        ["acme/Tiny-GGUF:Q8_0", "acme/Tiny-GGUF:Q4_K_M"]
    );
}
