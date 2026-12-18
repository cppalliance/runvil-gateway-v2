//! Part 22f: Remove from disk on the models found on disk (S-19.24 to
//! S-19.28, S-19.43) and the unused companion files (S-19.27), from outside.
//! The Hugging Face cache, LM Studio's, Ollama's and Hermes' folders and the
//! scan folders are stand-ins made inside the test's own folder; each is
//! checked untouched at the end ([`Untouched`]): nothing there is ever
//! deleted. Only files put into the test's own models folder are removed.

use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::{RawResponse, post, request};
use gateway_conformance::{GatewayCommand, NO_HF, TestHome, test_settings_text};
use gateway_fakes::apps::{HfCache, Ollama, Untouched};
use serde_json::{Value, json};

use super::models_folder::{library, page};

/// Writes `bytes` at `path` (with `/`) under `root`; the file.
fn write(root: &Path, path: &str, bytes: &[u8]) -> PathBuf {
    let place = path
        .split('/')
        .fold(root.to_path_buf(), |place, part| place.join(part));
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::write(&place, bytes).unwrap();
    place
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Writes the test's settings file with `[local] scan_dirs = [<folder>]`.
fn settings_scanning(home: &TestHome, folder: &Path) {
    let settings = settings_path(home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let body = format!(
        "{}\n[local]\nscan_dirs = [\"{}\"]\n",
        test_settings_text(NO_HF),
        text(folder).replace('\\', "/")
    );
    fs::write(&settings, body).unwrap();
}

fn remove(found: &Discovery, headers: &[&str], model: &str) -> RawResponse {
    let body = json!({ "model": model }).to_string();
    post(found.port, "/admin/library/remove", headers, &body).unwrap()
}

/// The 409 `not_removable` refusal's message.
fn refused(answer: &RawResponse) -> String {
    assert_eq!(answer.status, 409, "{}", answer.text());
    let error = answer.json().unwrap()["error"].clone();
    assert_eq!(error["code"], "not_removable");
    assert_eq!(error["type"], "invalid_request_error");
    error["message"].as_str().unwrap().to_owned()
}

/// The row named `name` in `rows`.
fn row<'a>(rows: &'a [Value], name: &str) -> &'a Value {
    rows.iter()
        .find(|row| row["name"] == name)
        .unwrap_or_else(|| panic!("{name} is not listed: {rows:?}"))
}

#[test]
fn s19_24_s19_26_s19_28_each_kind_is_refused_with_its_words_and_left_untouched() {
    let home = TestHome::new("s19_24_each_kind_is_refused").unwrap();
    let cache = HfCache::new(&home.root().join("hf-cache")).unwrap();
    cache
        .add(
            "acme/Cached-GGUF",
            "1",
            &[("Cached-Q4_K_M.gguf", b"cached".as_slice())],
        )
        .unwrap();
    let lmstudio = home.home().join(".lmstudio");
    let usual = write(&lmstudio, "models/Usual.gguf", b"usual");
    let hermes = if cfg!(windows) {
        home.home().join("AppData").join("Local").join("hermes")
    } else {
        home.home().join(".hermes")
    };
    let in_hermes = write(&hermes, "models/Home.gguf", b"home");
    let ollama = Ollama::new(&home.root().join("ollama")).unwrap();
    ollama
        .pull(
            "registry.ollama.ai/library/tiny/latest",
            b"tiny",
            None,
            "Q4_K_M",
        )
        .unwrap();
    let chosen = home.root().join("chosen");
    let in_chosen = write(&chosen, "Chosen.gguf", b"chosen");
    settings_scanning(&home, &chosen);
    let folders = [
        cache.root().to_path_buf(),
        lmstudio,
        hermes,
        ollama.root().to_path_buf(),
        chosen,
    ];
    let before: Vec<Untouched> = folders
        .iter()
        .map(|folder| Untouched::record(folder).unwrap())
        .collect();
    let command = GatewayCommand::new(&home)
        .env("HF_HUB_CACHE", cache.root())
        .env("OLLAMA_MODELS", ollama.root());
    let (gateway, found) = start_live(&home, command).unwrap();
    let rows = library(&found);
    let cookie = page(&found);
    let headers: Vec<&str> = cookie.iter().map(String::as_str).collect();
    let app = |name: &str, app: &str| {
        format!(
            "'{name}' was not removed: it belongs to {app}; the Gateway never deletes another app's files"
        )
    };
    let cases = [
        (
            "acme/Cached-GGUF:Q4_K_M".to_owned(),
            "'acme/Cached-GGUF:Q4_K_M' was not removed: it is stored in the Hugging Face cache, outside the Gateway's models folder; it is not removed here".to_owned(),
        ),
        (text(&usual), app(&text(&usual), "LM Studio")),
        ("ollama/tiny:latest".to_owned(), app("ollama/tiny:latest", "Ollama")),
        (text(&in_hermes), app(&text(&in_hermes), "Hermes")),
        (
            text(&in_chosen),
            format!(
                "'{}' was not removed: it is in a folder you chose; the Gateway does not delete files there",
                text(&in_chosen)
            ),
        ),
    ];
    for (name, message) in &cases {
        assert_eq!(row(&rows, name)["removable"], false, "{name}");
        assert_eq!(&refused(&remove(&found, &headers, name)), message);
    }
    // The cache's versions count 0 in the preview (S-19.28).
    let body = json!({"repo": "acme/Cached-GGUF"}).to_string();
    let preview = post(found.port, "/admin/library/remove-preview", &headers, &body).unwrap();
    assert_eq!(preview.status, 200, "{}", preview.text());
    assert_eq!(preview.json().unwrap()["freed_bytes"], 0);
    assert_eq!(library(&found).len(), rows.len(), "nothing left the list");
    gateway.kill().unwrap();
    for (folder, before) in folders.iter().zip(&before) {
        before.check(folder).unwrap();
    }
    home.remove().unwrap();
}

#[test]
fn s19_43_s3_11_a_hand_put_file_is_removed_by_its_location_code() {
    let home = TestHome::new("s19_43_a_hand_put_file_is_removed").unwrap();
    let models = home.home().join(".runvil").join("models");
    let file = write(&models, "Mine-Q4_K_M.gguf", b"mine!");
    let projector = write(&models, "mmproj-Mine-f16.gguf", b"ey");
    let other = write(&models, "sub/Other.gguf", b"other");
    let cache = HfCache::new(&home.root().join("hf-cache")).unwrap();
    cache
        .add(
            "acme/Cached-GGUF",
            "1",
            &[("Cached-Q4_K_M.gguf", b"cached".as_slice())],
        )
        .unwrap();
    let before = Untouched::record(cache.root()).unwrap();
    let command = GatewayCommand::new(&home).env("HF_HUB_CACHE", cache.root());
    let (gateway, found) = start_live(&home, command).unwrap();
    let rows = library(&found);
    assert_eq!(row(&rows, &text(&file))["removable"], true);
    // With the key: its location code, never its public name.
    let key = found.bearer();
    let keyed = request(found.port, "GET", "/admin/library", &[&key]).unwrap();
    let keyed = keyed.json().unwrap()["models"].clone();
    let mine = keyed
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["title"] == "Mine-Q4_K_M")
        .unwrap()
        .clone();
    let code = mine["name"].as_str().unwrap().to_owned();
    assert!(code.starts_with("loc:"), "{code}");
    let answer = remove(&found, &[&key], "Mine-Q4_K_M");
    assert_eq!(answer.status, 404, "{}", answer.text());
    assert_eq!(answer.json().unwrap()["error"]["code"], "model_not_found");
    assert!(file.exists());
    let answer = remove(&found, &[&key], &code);
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(
        answer.json().unwrap(),
        json!({"removed": code, "freed_bytes": 7})
    );
    assert!(!file.exists());
    assert!(!projector.exists(), "no other model uses it");
    assert_eq!(fs::read(&other).unwrap(), b"other");
    let names: Vec<Value> = library(&found)
        .iter()
        .map(|row| row["name"].clone())
        .collect();
    assert!(!names.contains(&json!(text(&file))), "{names:?}");
    gateway.kill().unwrap();
    before.check(cache.root()).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_26_s19_43_a_hand_put_file_in_a_scan_folder_inside_the_models_folder_is_kept() {
    let home = TestHome::new("s19_26_a_scan_folder_inside_the_models_folder").unwrap();
    let models = home.home().join(".runvil").join("models");
    let chosen = models.join("chosen");
    let inside = write(&chosen, "In.gguf", b"in");
    settings_scanning(&home, &chosen);
    let before = Untouched::record(&chosen).unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let rows = library(&found);
    let listed = row(&rows, &text(&inside));
    assert_eq!(listed["added_by"], "models_folder");
    assert_eq!(listed["removable"], false);
    let cookie = page(&found);
    let headers: Vec<&str> = cookie.iter().map(String::as_str).collect();
    assert_eq!(
        refused(&remove(&found, &headers, &text(&inside))),
        format!(
            "'{}' was not removed: it is in a folder you chose; the Gateway does not delete files there",
            text(&inside)
        )
    );
    gateway.kill().unwrap();
    before.check(&chosen).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_27_orphans_is_empty_and_needs_the_key() {
    let home = TestHome::new("s19_27_orphans_is_empty").unwrap();
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let keyless = request(found.port, "GET", "/admin/orphans", &[]).unwrap();
    assert_eq!(keyless.status, 401, "{}", keyless.text());
    let keyed = request(found.port, "GET", "/admin/orphans", &[&found.bearer()]).unwrap();
    assert_eq!(keyed.status, 200, "{}", keyed.text());
    assert_eq!(
        keyed.json().unwrap(),
        json!({"orphans": [], "total_bytes": 0})
    );
    gateway.kill().unwrap();
    home.remove().unwrap();
}
