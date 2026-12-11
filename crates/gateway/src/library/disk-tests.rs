//! The stand-in Hugging Face caches here are made inside each test's own
//! temporary folder ([`Scratch`]); the real cache is never named.

use super::cached;
use super::hf_cache::tests::snapshot;
use super::hf_cache::versions;
use super::listed;
use crate::library::Library;
use crate::library::download as downloaded;
use crate::library::found;
use crate::library::found::Version;
use crate::library::found::tests::download;
use crate::llama::models::Fields;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::models::Upstream;
use crate::llama::scratch::Scratch;
use crate::llama::template_check::Thinking;
use crate::settings::LocalModel;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

/// The library of `entries`, the downloads in `models_dir` and the
/// Hugging Face cache `cache`.
fn library(models_dir: &Path, cache: &Path, entries: Vec<LocalModel>) -> (Arc<Library>, Models) {
    let names: Vec<String> = entries.iter().map(|model| model.name.clone()).collect();
    let models = Models::new(names, 0);
    let library = Library::new(models_dir.to_path_buf(), entries, models.clone())
        .unwrap()
        .with_hf_cache(cache.to_path_buf(), &|_| None);
    (Arc::new(library), models)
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

fn names(rows: &[Value]) -> Vec<&str> {
    rows.iter()
        .map(|row| row["name"].as_str().unwrap())
        .collect()
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[tokio::test]
async fn s19_14_s9_8_s9_7_a_cache_version_s_row_after_the_downloads() {
    let scratch = Scratch::new("disk-cache-row");
    let models_dir = scratch.join("models");
    let cache = scratch.join("hub");
    download(
        &models_dir,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let place = snapshot(
        &cache,
        "models--Acme--Eyes-GGUF",
        "abc",
        &[
            ("Eyes-Q4_K_M.gguf", b"model"),
            ("mmproj-Eyes-f16.gguf", b"ey"),
        ],
    );
    let (library, _) = library(&models_dir, &cache, vec![entry("Mine", "C:/x.gguf")]);
    let listed = rows(&library, true).await;
    assert_eq!(
        names(&listed),
        ["Mine", "acme/Tiny-GGUF:Q8_0", "Acme/Eyes-GGUF:Q4_K_M"]
    );
    assert_eq!(
        listed[2],
        json!({
            "name": "Acme/Eyes-GGUF:Q4_K_M", "title": "Eyes-GGUF", "author": "Acme",
            "quant": "Q4_K_M", "repo": null, "downloaded": true, "size_bytes": 7,
            "location": "hf_cache", "removable": false,
            "files": [
                path_text(&place.join("Eyes-Q4_K_M.gguf")),
                path_text(&place.join("mmproj-Eyes-f16.gguf"))
            ],
            "added_by": "hf_cache", "state": "unloaded", "error": null,
            "loaded": false, "reload_required": false, "memory_warning": null
        })
    );
    // With the key: the name is not a location, so it stays; no paths.
    let keyed = rows(&library, false).await;
    assert_eq!(keyed[2]["name"], "Acme/Eyes-GGUF:Q4_K_M");
    assert_eq!(keyed[2]["files"], json!(["", ""]));
}

#[tokio::test]
async fn s2_19_s19_6_a_cache_in_a_credential_folder_is_never_read() {
    let scratch = Scratch::new("disk-cache-credential");
    let cache = scratch.join(".config").join("huggingface").join("hub");
    snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[("Tiny-Q8_0.gguf", b"eight")],
    );
    let (library, _) = library(&scratch.join("models"), &cache, Vec::new());
    assert!(rows(&library, true).await.is_empty());
}

#[tokio::test]
async fn s19_3_a_local_model_entry_wins_by_name_path_and_source() {
    let scratch = Scratch::new("disk-one-per-thing");
    let models_dir = scratch.join("models");
    let cache = scratch.join("hub");
    let tiny = snapshot(
        &cache,
        "models--acme--Tiny-GGUF",
        "1",
        &[
            ("Tiny-Q2_K.gguf", b"2"),
            ("Tiny-Q4_K_M.gguf", b"4"),
            ("Tiny-Q6_K.gguf", b"6"),
            ("Tiny-Q8_0.gguf", b"8"),
        ],
    );
    snapshot(
        &cache,
        "models--acme--Both-GGUF",
        "1",
        &[("Both-Q8_0.gguf", b"cached")],
    );
    download(
        &models_dir,
        ("acme", "Both-GGUF", "Q8_0"),
        &[("Both-Q8_0.gguf", b"downloaded")],
        None,
        true,
    );
    // Two downloads of one repo sharing their projector.
    for quant in ["Q4_K_M", "Q8_0"] {
        download(
            &models_dir,
            ("acme", "Shared-GGUF", quant),
            &[(&format!("Shared-{quant}.gguf"), b"weights")],
            Some(("mmproj-Shared-f16.gguf", b"eyes")),
            true,
        );
    }
    let by_path = path_text(&tiny.join("Tiny-Q8_0.gguf"));
    let by_path = if cfg!(windows) {
        by_path.to_uppercase()
    } else {
        by_path
    };
    let (library, _) = library(
        &models_dir,
        &cache,
        vec![
            entry("acme/Tiny-GGUF:Q4_K_M", "some/Other-GGUF:Q4_0"),
            entry("by-path", &by_path),
            entry("by-source", "ACME/tiny-gguf:q2_k"),
            entry("shared-q4", "acme/Shared-GGUF:Q4_K_M"),
        ],
    );
    let listed = rows(&library, true).await;
    assert_eq!(
        names(&listed),
        [
            "acme/Tiny-GGUF:Q4_K_M",
            "by-path",
            "by-source",
            "shared-q4",
            "acme/Both-GGUF:Q8_0",
            "acme/Shared-GGUF:Q8_0",
            "acme/Tiny-GGUF:Q6_K",
        ]
    );
    assert_eq!(listed[0]["added_by"], "config");
    assert_eq!(listed[4]["added_by"], "download");
    assert_eq!(listed[6]["added_by"], "hf_cache");
}

/// A download's version, as the models folder lists it.
fn version(files: Vec<PathBuf>) -> Version {
    Version {
        org: "acme".to_owned(),
        repo: "Here-GGUF".to_owned(),
        quant: "Q8_0".to_owned(),
        files,
        projector: None,
        size: 1,
        in_cache: false,
    }
}

#[test]
fn s19_1_a_file_found_twice_is_listed_where_found_first() {
    let scratch = Scratch::new("disk-found-twice");
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Twice-GGUF",
        "1",
        &[
            ("Twice-Q4_K_M.gguf", b"4"),
            ("Twice-Q8_0.gguf", b"8"),
            ("mmproj-Twice-f16.gguf", b"p"),
        ],
    );
    // The models folder (first in S-19.1's order) lists the Q8_0 file, its
    // path written in another letter case on Windows.
    let first = path_text(&place.join("Twice-Q8_0.gguf"));
    let first = if cfg!(windows) {
        first.to_uppercase()
    } else {
        first
    };
    let mut found = vec![downloaded(&version(vec![PathBuf::from(first)]))];
    found.extend(versions(&cache).iter().map(cached));
    let kept: Vec<String> = listed(&[], &[], found)
        .into_iter()
        .map(|known| known.name)
        .collect();
    // The two cache versions share a projector, which is no reason.
    assert_eq!(kept, ["acme/Here-GGUF:Q8_0", "acme/Twice-GGUF:Q4_K_M"]);
}

fn listing() -> Listing {
    Listing {
        context: Some(4096),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: crate::llama::models::FileFacts::default(),
    }
}

fn upstream() -> Upstream {
    Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

#[tokio::test]
async fn s19_2_a_vanished_model_answering_a_request_stays_until_idle() {
    let scratch = Scratch::new("disk-vanished");
    let models_dir = scratch.join("models");
    let cache = scratch.join("hub");
    let busy = download(
        &models_dir,
        ("acme", "Busy-GGUF", "Q8_0"),
        &[("Busy-Q8_0.gguf", b"busy")],
        None,
        true,
    );
    let idle = download(
        &models_dir,
        ("acme", "Idle-GGUF", "Q8_0"),
        &[("Idle-Q8_0.gguf", b"idle")],
        None,
        true,
    );
    let (library, models) = library(&models_dir, &cache, Vec::new());
    assert_eq!(
        names(&rows(&library, true).await),
        ["acme/Busy-GGUF:Q8_0", "acme/Idle-GGUF:Q8_0"]
    );
    for name in ["acme/Busy-GGUF:Q8_0", "acme/Idle-GGUF:Q8_0"] {
        assert!(models.ready(name, listing(), upstream()));
    }
    let request = models.request("acme/Busy-GGUF:Q8_0");
    fs::remove_dir_all(&busy).unwrap();
    fs::remove_dir_all(&idle).unwrap();
    // The busy one stays, still ready; the idle one is unloaded and gone.
    let listed = rows(&library, true).await;
    assert_eq!(names(&listed), ["acme/Busy-GGUF:Q8_0"]);
    assert_eq!(listed[0]["state"], "ready");
    assert_eq!(
        models.state("acme/Idle-GGUF:Q8_0").map(|(state, _)| state),
        Some(State::Unloaded)
    );
    // A later update, once it answers nothing, unloads and removes it.
    drop(request);
    assert!(rows(&library, true).await.is_empty());
    assert_eq!(
        models.state("acme/Busy-GGUF:Q8_0").map(|(state, _)| state),
        Some(State::Unloaded)
    );
    // Found again, it is added again.
    download(
        &models_dir,
        ("acme", "Idle-GGUF", "Q8_0"),
        &[("Idle-Q8_0.gguf", b"idle")],
        None,
        true,
    );
    assert_eq!(names(&rows(&library, true).await), ["acme/Idle-GGUF:Q8_0"]);
    assert_eq!(found::downloads(&models_dir, None).len(), 1);
}

/// Every entry under `folder`: its path, whether it is a link and where it
/// leads, its size, modified time and, for a file, its bytes.
type Entry = (PathBuf, Option<PathBuf>, u64, SystemTime, Option<Vec<u8>>);

fn every_entry(folder: &Path, out: &mut Vec<Entry>) {
    let mut entries: Vec<PathBuf> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();
    for place in entries {
        let meta = fs::symlink_metadata(&place).unwrap();
        let link = meta
            .file_type()
            .is_symlink()
            .then(|| fs::read_link(&place).unwrap());
        let bytes = meta.is_file().then(|| fs::read(&place).unwrap());
        out.push((
            place.clone(),
            link,
            meta.len(),
            meta.modified().unwrap(),
            bytes,
        ));
        if meta.is_dir() {
            every_entry(&place, out);
        }
    }
}

/// Everything about `cache`, the folder itself included.
fn untouched_check(cache: &Path) -> Vec<Entry> {
    let meta = fs::symlink_metadata(cache).unwrap();
    let mut out = vec![(
        cache.to_path_buf(),
        None,
        meta.len(),
        meta.modified().unwrap(),
        None,
    )];
    every_entry(cache, &mut out);
    out
}

#[tokio::test]
async fn s19_6_an_update_leaves_the_cache_byte_for_byte_unchanged() {
    let scratch = Scratch::new("disk-cache-untouched");
    let models_dir = scratch.join("models");
    let cache = scratch.join("hub");
    let repo = cache.join("models--acme--Kept-GGUF");
    let blobs = repo.join("blobs");
    fs::create_dir_all(&blobs).unwrap();
    let blob = blobs.join("a".repeat(64));
    fs::write(&blob, b"kept model").unwrap();
    let place = snapshot(&cache, "models--acme--Kept-GGUF", "1", &[]);
    let file = place.join("Kept-Q4_K_M.gguf");
    // A link to the blob, as Hugging Face's client makes; else a copy, as it
    // makes where links cannot be made.
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&blob, &file);
    #[cfg(not(windows))]
    let linked = std::os::unix::fs::symlink(&blob, &file);
    if linked.is_err() {
        fs::copy(&blob, &file).unwrap();
    }
    fs::create_dir_all(repo.join("refs")).unwrap();
    fs::write(repo.join("refs").join("main"), b"1").unwrap();
    fs::create_dir_all(cache.join(".locks")).unwrap();
    let before = untouched_check(&cache);
    let (library, _) = library(&models_dir, &cache, Vec::new());
    for _ in 0..2 {
        assert_eq!(
            names(&rows(&library, true).await),
            ["acme/Kept-GGUF:Q4_K_M"]
        );
    }
    let details = Arc::clone(&library)
        .details("acme/Kept-GGUF:Q4_K_M".to_owned())
        .await
        .unwrap();
    assert!(details.is_some());
    assert_eq!(untouched_check(&cache), before);
}
