//! Part 22i: cache sizes, `GET /admin/caches` (S-19.36), and one Hugging
//! Face cache in detail, `GET /admin/caches/{key}` (S-19.37), seen from
//! outside. Every cache measured is a stand-in inside the test's own home
//! (no cache variable is passed on, so every row lands there), checked
//! untouched at the end. `PATH` is an empty folder in the test's own
//! folder, so no pip or npm is ever found, let alone run (S-19.48).

use std::fs;
use std::path::Path;

use gateway_conformance::discovery::{Discovery, start_live};
use gateway_conformance::http::{RawResponse, request};
use gateway_conformance::{GatewayCommand, TestHome};
use gateway_fakes::apps::Untouched;
use serde_json::Value;

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn uv_cache(home: &TestHome) -> std::path::PathBuf {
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

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

/// A Gateway with no program folder on `PATH`.
fn command(home: &TestHome) -> GatewayCommand<'_> {
    let empty = home.root().join("no-programs");
    fs::create_dir_all(&empty).unwrap();
    GatewayCommand::new(home).env("PATH", empty)
}

/// `GET <path>` with the key.
fn get(found: &Discovery, path: &str) -> RawResponse {
    request(found.port, "GET", path, &[&found.bearer()]).unwrap()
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
fn s19_36_rows_and_sizes_in_the_temp_home() {
    let home = TestHome::new("s19_36_rows_and_sizes_in_the_temp_home").unwrap();
    let h = home.home();
    let uv = uv_cache(&home);
    let hf = h.join(".cache").join("huggingface");
    write(&uv.join("wheels").join("a"), 10);
    write(
        &hf.join("hub").join("models--a--b").join("blobs").join("x"),
        20,
    );
    let hf_before = Untouched::record(&hf).unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let answer = get(&found, "/admin/caches");
    assert_eq!(answer.status, 200, "{}", answer.text());
    let sizes = answer.json().unwrap();
    let keys: Vec<&str> = sizes["caches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect();
    assert_eq!(
        keys,
        [
            "uv",
            "pip",
            "npm",
            "bun",
            "torch_inductor",
            "torch_extensions",
            "triton",
            "cuda",
            "numba",
            "matplotlib",
            "vllm",
            "hf_xet",
            "hf_assets",
            "hf_datasets",
            "hf_hub",
            "gateway_models",
            "gateway_runtime",
            "gateway_llama_cpp",
            "gateway_logs",
        ]
    );
    let uv_row = row(&sizes, "uv");
    assert_eq!(uv_row["paths"], serde_json::json!([text(&uv)]));
    assert_eq!(uv_row["size_bytes"], 10);
    assert_eq!(uv_row["entry_count"], 1);
    assert_eq!(uv_row["clearable"], false);
    assert_eq!(
        uv_row["blocked_reason"],
        "This cache belongs to another program; the Gateway only clears its own."
    );
    assert_eq!(row(&sizes, "pip")["present"], false);
    let hub = row(&sizes, "hf_hub");
    assert_eq!(hub["size_bytes"], 20);
    assert_eq!(hub["paths"], serde_json::json!([text(&hf.join("hub"))]));
    // Windows compares drive letters against the system's `SystemDrive`;
    // Unix compares the device against `/`.
    #[cfg(windows)]
    let on_system = {
        let system = std::env::var("SystemDrive").unwrap_or_default();
        h.to_string_lossy()
            .get(..2)
            .is_some_and(|drive| drive.eq_ignore_ascii_case(&system))
    };
    #[cfg(unix)]
    let on_system = {
        use std::os::unix::fs::MetadataExt as _;
        let device = |path: &Path| fs::metadata(path).ok().map(|meta| meta.dev());
        device(&h).is_some() && device(&h) == device(Path::new("/"))
    };
    assert_eq!(hub["system_disk_bytes"], if on_system { 20 } else { 0 });
    assert_eq!(
        hub["blocked_reason"],
        "The Gateway never deletes from the Hugging Face cache."
    );
    let runtime = row(&sizes, "gateway_runtime");
    assert_eq!(runtime["clearable"], true);
    assert_eq!(runtime["blocked_reason"], Value::Null);
    assert_eq!(
        row(&sizes, "gateway_logs")["blocked_reason"],
        "The Gateway never clears its logs."
    );
    #[cfg(any(windows, target_os = "linux"))]
    {
        assert!(sizes["free_bytes"].is_u64(), "{sizes}");
        assert!(sizes["total_disk_bytes"].is_u64(), "{sizes}");
    }
    assert_eq!(sizes["refreshing"], false);
    // Kept a minute; `refresh` measures again.
    write(&uv.join("b"), 5);
    let uv_before = Untouched::record(&uv).unwrap();
    let kept = get(&found, "/admin/caches").json().unwrap();
    assert_eq!(row(&kept, "uv")["size_bytes"], 10);
    let fresh = get(&found, "/admin/caches?refresh=Yes").json().unwrap();
    assert_eq!(row(&fresh, "uv")["size_bytes"], 15);
    gateway.kill().unwrap();
    hf_before.check(&hf).unwrap();
    uv_before.check(&uv).unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_36_bad_refresh_word_is_400() {
    let home = TestHome::new("s19_36_bad_refresh_word_is_400").unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    for word in ["maybe", "2", ""] {
        let answer = get(&found, &format!("/admin/caches?refresh={word}"));
        assert_eq!(answer.status, 400, "{word}: {}", answer.text());
        let error = &answer.json().unwrap()["error"];
        assert_eq!(error["code"], "malformed_request");
        assert_eq!(
            error["message"],
            "refresh must be one of 1, true, yes, on, t, y, 0, false, no, off, f or n"
        );
    }
    gateway.kill().unwrap();
    home.remove().unwrap();
}

#[test]
fn s19_37_hf_hub_entries_largest_first_and_other_keys_400() {
    let home = TestHome::new("s19_37_hf_hub_entries_largest_first").unwrap();
    let hub = home.home().join(".cache").join("huggingface").join("hub");
    write(&hub.join("models--a--small").join("blobs").join("x"), 7);
    write(&hub.join("models--b--big").join("blobs").join("x"), 20);
    write(&hub.join("models--b--big").join("refs").join("main"), 3);
    write(&hub.join("version.txt"), 1);
    let before = Untouched::record(&hub).unwrap();
    let (gateway, found) = start_live(&home, command(&home)).unwrap();
    let answer = get(&found, "/admin/caches/hf_hub");
    assert_eq!(answer.status, 200, "{}", answer.text());
    assert_eq!(answer.json().unwrap()["truncated"], false);
    let entries: Vec<(String, String, u64)> = answer.json().unwrap()["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().unwrap().to_owned(),
                entry["path"].as_str().unwrap().to_owned(),
                entry["size_bytes"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("models--b--big", 23),
            ("models--a--small", 7),
            ("version.txt", 1),
        ]
        .map(|(name, size)| (name.to_owned(), text(&hub.join(name)), size))
    );
    for key in ["uv", "gateway_models", "clear", "HF_HUB"] {
        let answer = get(&found, &format!("/admin/caches/{key}"));
        assert_eq!(answer.status, 400, "{key}: {}", answer.text());
        let error = &answer.json().unwrap()["error"];
        assert_eq!(error["code"], "malformed_request");
        assert_eq!(
            error["message"],
            "Only Hugging Face caches have a directory breakdown."
        );
    }
    gateway.kill().unwrap();
    before.check(&hub).unwrap();
    home.remove().unwrap();
}
