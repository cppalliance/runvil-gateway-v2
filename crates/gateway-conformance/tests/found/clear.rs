//! Part 22j: clearing the Gateway's own caches, `POST /admin/caches/clear`
//! (S-19.38, S-19.26, S-19.34), seen from outside. Every folder is inside
//! the test's own home: the Gateway's runtime and models folders, a
//! stand-in Ollama folder and Hugging Face cache, a scan folder; the
//! stand-ins are checked untouched at the end. `PATH` is an empty folder,
//! so no pip or npm is ever found.

use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::{RawResponse, post};
use gateway_conformance::{GatewayCommand, NO_HF, TestHome, test_settings_text};
use gateway_fakes::apps::{Ollama, Untouched};
use serde_json::{Value, json};

use super::models_folder::library;

fn write(path: &Path, bytes: usize) -> PathBuf {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
    path.to_path_buf()
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// A Gateway with no program folder on `PATH`.
fn command(home: &TestHome) -> GatewayCommand<'_> {
    let empty = home.root().join("no-programs");
    fs::create_dir_all(&empty).unwrap();
    GatewayCommand::new(home).env("PATH", empty)
}

/// `POST /admin/caches/clear` with the key and `body`.
fn clear(found: &Discovery, body: &str) -> RawResponse {
    post(found.port, "/admin/caches/clear", &[&found.bearer()], body).unwrap()
}

/// The folder uv keeps its cache in on this computer.
fn uv_cache(home: &TestHome) -> PathBuf {
    if cfg!(windows) {
        home.home()
            .join("AppData")
            .join("Local")
            .join("uv")
            .join("Cache")
    } else {
        home.home().join(".cache").join("uv")
    }
}

fn row<'a>(sizes: &'a Value, key: &str) -> &'a Value {
    sizes["caches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap()
}

#[test]
fn s19_38_clear_runtime_frees_and_reports_sizes() {
    let home = TestHome::new("s19_38_clear_runtime_frees_and_reports_sizes").unwrap();
    let h = home.home();
    let runtime = h.join(".runvil").join("runtime");
    write(&runtime.join("work").join("a.bin"), 10);
    // A link the Gateway made to a stand-in Ollama blob: only the link goes.
    let ollama = Ollama::new(&h.join(".ollama").join("models")).unwrap();
    let (_, blob) = ollama.blob(b"ollama weights").unwrap();
    let link = runtime
        .join("ollama-links")
        .join("0123456789abcdef")
        .join("fedcba9876543210")
        .join("tiny-latest.gguf");
    fs::create_dir_all(link.parent().unwrap()).unwrap();
    fs::hard_link(&blob, &link).unwrap();
    let ollama_before = Untouched::record(ollama.root()).unwrap();
    let models_before = write(&h.join(".runvil").join("models").join("hand.gguf"), 4);
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let answer = clear(
        &found,
        r#"{"keys": ["gateway_runtime", "gateway_runtime"]}"#,
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let cleared = answer.json().unwrap();
    assert_eq!(
        cleared["results"],
        json!([{
            "key": "gateway_runtime",
            "freed_bytes": 10,
            "removed_entries": 2,
            "errors": []
        }])
    );
    assert_eq!(cleared["freed_bytes"], 10);
    let runtime_row = row(&cleared["sizes"], "gateway_runtime");
    assert_eq!(runtime_row["size_bytes"], 0, "{runtime_row}");
    assert_eq!(runtime_row["clear_size_bytes"], 0, "{runtime_row}");
    assert!(runtime.is_dir(), "the folder itself stays");
    assert_eq!(fs::read_dir(&runtime).unwrap().count(), 0);
    // The models folder was not named: untouched.
    assert!(models_before.is_file());
    gateway.kill().unwrap();
    ollama_before.check(ollama.root()).unwrap();
    assert_eq!(fs::read(&blob).unwrap(), b"ollama weights");
    home.remove().unwrap();
}

#[test]
fn s19_38_hf_hub_named_is_refused_cache_untouched() {
    let home = TestHome::new("s19_38_hf_hub_named_is_refused_cache_untouched").unwrap();
    let h = home.home();
    let hf = h.join(".cache").join("huggingface");
    write(
        &hf.join("hub").join("models--a--b").join("blobs").join("x"),
        20,
    );
    let uv = uv_cache(&home);
    write(&uv.join("wheel"), 5);
    let hf_before = Untouched::record(&hf).unwrap();
    let uv_before = Untouched::record(&uv).unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let logs = h.join(".runvil").join("logs");
    let logs_count = fs::read_dir(&logs).unwrap().count();
    let answer = clear(
        &found,
        r#"{"keys": ["hf_hub", "uv", "gateway_logs", "gateway_llama_cpp", "hf_hub"]}"#,
    );
    assert_eq!(answer.status, 200, "{}", answer.text());
    let cleared = answer.json().unwrap();
    let refused = |key: &str, reason: &str| json!({"key": key, "freed_bytes": 0, "removed_entries": 0, "errors": [reason]});
    assert_eq!(
        cleared["results"],
        json!([
            refused(
                "hf_hub",
                "The Gateway never deletes from the Hugging Face cache."
            ),
            refused(
                "uv",
                "This cache belongs to another program; the Gateway only clears its own."
            ),
            refused("gateway_logs", "The Gateway never clears its logs."),
            refused(
                "gateway_llama_cpp",
                "The Gateway never clears its llama.cpp install."
            ),
        ])
    );
    assert_eq!(cleared["freed_bytes"], 0);
    assert_eq!(row(&cleared["sizes"], "hf_hub")["size_bytes"], 20);
    assert!(fs::read_dir(&logs).unwrap().count() >= logs_count);
    gateway.kill().unwrap();
    hf_before.check(&hf).unwrap();
    uv_before.check(&uv).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_38_bad_key_lists_are_400() {
    let home = TestHome::new("s19_38_bad_key_lists_are_400").unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let many = vec!["\"uv\""; 20].join(",");
    for (body, message) in [
        (
            r#"{"keys": "gateway_runtime"}"#.to_owned(),
            "expected {\"keys\": [\"<key>\", ...]}: `keys` is not a list of text",
        ),
        (
            r#"{"keys": []}"#.to_owned(),
            "`keys` must name 1 to 19 caches",
        ),
        (
            format!("{{\"keys\": [{many}]}}"),
            "`keys` must name 1 to 19 caches",
        ),
        (
            r#"{"keys": ["gateway_runtime", "everything"]}"#.to_owned(),
            "Unknown cache key: 'everything'",
        ),
    ] {
        let answer = clear(&found, &body);
        assert_eq!(answer.status, 400, "{body}: {}", answer.text());
        let error = &answer.json().unwrap()["error"];
        assert_eq!(error["code"], "malformed_request", "{body}");
        assert_eq!(error["message"], message, "{body}");
    }
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_26_s19_38_models_named_clears_but_keeps_scan_folders_and_entry_files() {
    let home = TestHome::new("s19_26_s19_38_models_named_clears_but_keeps").unwrap();
    let h = home.home();
    let models = h.join(".runvil").join("models");
    write(&models.join("hand.gguf"), 6);
    let mine = write(&models.join("mine").join("Mine.gguf"), 7);
    let scan = models.join("scan");
    write(&scan.join("s.gguf"), 8);
    let settings = settings_path(&home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let body = format!(
        "{}\n[local]\nscan_dirs = [\"{}\"]\n\n[[local_model]]\nname = \"mine\"\nsource = \"{}\"\n",
        test_settings_text(NO_HF),
        text(&scan).replace('\\', "/"),
        text(&mine).replace('\\', "/")
    );
    fs::write(&settings, body).unwrap();
    let scan_before = Untouched::record(&scan).unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let answer = clear(&found, r#"{"keys": ["gateway_models"]}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let cleared = answer.json().unwrap();
    assert_eq!(
        cleared["results"],
        json!([{"key": "gateway_models", "freed_bytes": 6, "removed_entries": 1, "errors": []}])
    );
    assert!(!models.join("hand.gguf").exists());
    assert_eq!(fs::read(&mine).unwrap().len(), 7);
    let rows = library(&found);
    let mine_row = rows.iter().find(|row| row["name"] == "mine").unwrap();
    assert_eq!(mine_row["downloaded"], true, "{mine_row}");
    gateway.kill().unwrap();
    scan_before.check(&scan).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_26_s19_38_an_ollama_folder_that_is_the_models_folder_is_not_cleared() {
    let home = TestHome::new("s19_26_s19_38_an_ollama_folder_that_is_the_models").unwrap();
    let h = home.home();
    let models = h.join(".runvil").join("models");
    let ollama = Ollama::new(&models).unwrap();
    ollama.blob(b"ollama weights").unwrap();
    write(&models.join("hand.gguf"), 6);
    let before = Untouched::record(&models).unwrap();
    let (gateway, found) = start_live(&home, command(&home).env("OLLAMA_MODELS", &models)).unwrap();
    let answer = clear(&found, r#"{"keys": ["gateway_models"]}"#);
    assert_eq!(answer.status, 200, "{}", answer.text());
    let cleared = answer.json().unwrap();
    let reason = format!(
        "{} is or lies inside Ollama's models folder; it is not cleared",
        text(&models)
    );
    assert_eq!(
        cleared["results"],
        json!([{"key": "gateway_models", "freed_bytes": 0, "removed_entries": 0, "errors": [reason]}])
    );
    assert_eq!(
        row(&cleared["sizes"], "gateway_models")["clear_size_bytes"],
        0
    );
    gateway.kill().unwrap();
    before.check(&models).unwrap();
    home.remove().unwrap();
}
