//! Other apps' folders through the library. Every stand-in folder (LM
//! Studio, Ollama, Hermes) is made inside the test's own temporary folder
//! ([`Scratch`]); the real ones are never named. A place outside the
//! temporary folder or inside a private folder is only named as text.

use super::OtherApps;
use super::existing;
use crate::library::Library;
use crate::library::disk::ollama::tests::blob;
use crate::library::disk::ollama::tests::blob_file;
use crate::library::disk::ollama::tests::layer;
use crate::library::disk::ollama::tests::manifest;
use crate::library::disk::ollama::tests::pulled;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use serde_json::Value;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::SystemTime;
/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

/// The rows of a library over an empty models folder and `apps`.
async fn rows(scratch: &Scratch, apps: OtherApps) -> Vec<Value> {
    let library = Library::new(
        scratch.join("models"),
        Vec::new(),
        Models::new(Vec::new(), 0),
    )
    .unwrap()
    .with_other_apps(apps);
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

/// Stand-ins for the three apps under `root`: LM Studio's models folder,
/// an Ollama folder and a Hermes models folder.
fn apps(root: &Path) -> OtherApps {
    OtherApps {
        lm_studio_settings: Some(root.join("lmstudio").join("settings.json")),
        lm_studio: vec![root.join("lmstudio").join("models")],
        ollama: vec![root.join("ollama")],
        hermes: vec![root.join("hermes").join("models")],
        links: root.join("runtime").join("ollama-links"),
    }
}

#[tokio::test]
async fn s19_10_s19_11_s19_13_s19_14_rows_of_other_apps_in_order() {
    let scratch = Scratch::new("others-rows");
    let apps = apps(scratch.path());
    let downloads = scratch.join("lm-downloads");
    let lm = write(&downloads, "pub/m/Lm-Q4.gguf", b"lmstudio");
    let escaped = serde_json::to_string(&text(&downloads)).unwrap();
    write(
        scratch.path(),
        "lmstudio/settings.json",
        format!("{{\"downloadsFolder\": {escaped}}}").as_bytes(),
    );
    let lm_usual = write(&apps.lm_studio[0], "Usual.gguf", b"usual");
    let folder = &apps.ollama[0];
    let model = blob(folder, b"ollama!");
    let eyes = blob(folder, b"eyes");
    let config = blob(folder, br#"{"file_type": "Q8_0"}"#);
    manifest(
        folder,
        "registry.ollama.ai/library/tiny/latest",
        &json!({"config": {"digest": config}, "layers": [layer("model", &model), layer("projector", &eyes)]}),
    );
    let hermes = write(&apps.hermes[0], "Big-00001-of-00002.gguf", b"one");
    let second = write(&apps.hermes[0], "Big-00002-of-00002.gguf", b"two");
    let rows = rows(&scratch, apps.clone()).await;
    let row = |name: String,
               title: &str,
               author: &str,
               quant: &str,
               size: u64,
               files: Vec<String>,
               added_by: &str| {
        json!({
            "name": name, "title": title, "author": author, "quant": quant, "repo": null,
            "downloaded": true, "size_bytes": size, "location": "path", "removable": false,
            "files": files, "added_by": added_by, "state": "unloaded", "error": null,
            "loaded": false, "reload_required": false, "memory_warning": null
        })
    };
    assert_eq!(
        rows,
        [
            row(
                text(&lm),
                "Lm-Q4",
                "local file",
                "GGUF",
                8,
                vec![text(&lm)],
                "lmstudio"
            ),
            row(
                text(&lm_usual),
                "Usual",
                "local file",
                "GGUF",
                5,
                vec![text(&lm_usual)],
                "lmstudio"
            ),
            row(
                "ollama/tiny:latest".to_owned(),
                "tiny:latest",
                "ollama",
                "Q8_0",
                11,
                vec![
                    text(&blob_file(folder, &model)),
                    text(&blob_file(folder, &eyes))
                ],
                "ollama"
            ),
            row(
                text(&hermes),
                "Big",
                "local file",
                "GGUF",
                6,
                vec![text(&hermes), text(&second)],
                "hermes"
            ),
        ]
    );
}

#[tokio::test]
async fn s19_1_two_ollama_tags_sharing_a_file_are_two_models_other_files_once() {
    let scratch = Scratch::new("others-twice");
    let mut apps = apps(scratch.path());
    let folder = apps.ollama[0].clone();
    let model = blob(&folder, b"shared");
    for tag in ["latest", "q4"] {
        manifest(
            &folder,
            &format!("registry.ollama.ai/library/tiny/{tag}"),
            &json!({"layers": [layer("model", &model)]}),
        );
    }
    // Hermes' folder is LM Studio's too: its file is listed once, where it
    // was found first.
    let file = write(&apps.lm_studio[0], "Both.gguf", b"both");
    apps.hermes = vec![apps.lm_studio[0].clone()];
    let rows = rows(&scratch, apps).await;
    assert_eq!(
        names(&rows),
        [
            text(&file),
            "ollama/tiny:latest".to_owned(),
            "ollama/tiny:q4".to_owned()
        ]
    );
    assert_eq!(rows[0]["added_by"], "lmstudio");
}

#[tokio::test]
async fn s19_5_hidden_models_are_left_out_of_other_apps_folders() {
    let scratch = Scratch::new("others-hidden");
    let apps = apps(scratch.path());
    write(&apps.lm_studio[0], "tiny/stories260k.gguf", b"tiny");
    write(&apps.lm_studio[0], "ggml-org/models/Test.gguf", b"test");
    let kept = write(&apps.lm_studio[0], "Kept.gguf", b"kept");
    pulled(&apps.ollama[0], "hf.co/ggml-org/models/latest", b"hidden");
    write(&apps.hermes[0], "bge-small-en-v1.5-q8_0.gguf", b"bge");
    let rows = rows(&scratch, apps).await;
    assert_eq!(names(&rows), [text(&kept)]);
}

/// One entry as [`recorded`] records it.
type Recorded = (PathBuf, bool, u64, Option<SystemTime>, Option<Vec<u8>>);

/// Every entry under `root` (links not followed): path, kind, size,
/// modified time and a file's bytes.
fn recorded(root: &Path) -> Vec<Recorded> {
    let mut entries = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(place) = pending.pop() {
        let meta = fs::symlink_metadata(&place).unwrap();
        let is_folder = meta.is_dir() && !meta.file_type().is_symlink();
        let bytes = meta.is_file().then(|| fs::read(&place).unwrap());
        entries.push((
            place.clone(),
            is_folder,
            meta.len(),
            meta.modified().ok(),
            bytes,
        ));
        if is_folder {
            let mut inner: Vec<PathBuf> = fs::read_dir(&place)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .collect();
            inner.sort();
            pending.extend(inner);
        }
    }
    entries
}

#[tokio::test]
async fn s19_1_listing_leaves_each_app_folder_untouched() {
    let scratch = Scratch::new("others-untouched");
    let apps = apps(scratch.path());
    write(&apps.lm_studio[0], "pub/m/Lm.gguf", b"lm");
    write(scratch.path(), "lmstudio/settings.json", b"{}");
    pulled(
        &apps.ollama[0],
        "registry.ollama.ai/library/tiny/latest",
        b"tiny",
    );
    write(&apps.hermes[0], "Hermes.gguf", b"hermes");
    let roots = [
        scratch.join("lmstudio"),
        scratch.join("ollama"),
        scratch.join("hermes"),
    ];
    let before: Vec<_> = roots.iter().map(|root| recorded(root)).collect();
    std::thread::sleep(std::time::Duration::from_millis(20));
    let rows = rows(&scratch, apps).await;
    assert_eq!(rows.len(), 3);
    let after: Vec<_> = roots.iter().map(|root| recorded(root)).collect();
    assert_eq!(before, after);
}

#[test]
fn s19_1_each_list_keeps_folders_that_exist_once_each() {
    let scratch = Scratch::new("others-existing");
    let links = scratch.join("links");
    let one = scratch.join("one");
    let two = scratch.join("two");
    fs::create_dir_all(&one).unwrap();
    fs::create_dir_all(&two).unwrap();
    fs::create_dir_all(&links).unwrap();
    fs::write(scratch.join("file"), b"").unwrap();
    let again = scratch.join("two").join("..").join("one");
    // Named as text only, never made or looked at.
    let network = PathBuf::from(r"\\server\share\models");
    let private = scratch.join(".unsloth").join("models");
    let listed = existing(
        &[
            one.clone(),
            scratch.join("missing"),
            again,
            scratch.join("file"),
            network,
            private,
            links.clone(),
            two.clone(),
        ],
        &links,
    );
    assert_eq!(listed, [one, two]);
}

#[tokio::test]
#[cfg(windows)]
async fn s2_18_s19_11_an_ollama_folder_on_another_computer_s_drive_is_never_read() {
    use crate::library::browse::{Fake, StandIn};
    use crate::library::remove::tests::link_folder;
    let scratch = Scratch::new("others-mapped-drive");
    let far = scratch.join("far");
    pulled(&far, "registry.ollama.ai/library/tiny/latest", b"tiny");
    let linked = scratch.join("ollama-link");
    link_folder(&far, &linked);
    let only = |ollama: &Path| OtherApps {
        ollama: vec![ollama.to_path_buf()],
        links: scratch.join("links"),
        ..OtherApps::default()
    };
    assert_eq!(
        names(&rows(&scratch, only(&linked)).await),
        ["ollama/tiny:latest"]
    );
    // Windows makes no junction to a drive that is not there: the stand-in
    // table puts the real local folder `far` on another computer's drive.
    let mut fake = Fake::here();
    fake.remote_folders.push(far.clone());
    let _stand_in = StandIn::put(Arc::new(fake));
    for ollama in [&linked, &far] {
        assert!(rows(&scratch, only(ollama)).await.is_empty(), "{ollama:?}");
    }
}
