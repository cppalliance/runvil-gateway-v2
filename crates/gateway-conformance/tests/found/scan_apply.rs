//! Milestone 16.45: scan folders changed by a staged edit take effect at
//! apply, with no restart (S-19.15, S-2.9, S-19.2), and a folder the edit
//! adds gets S-19.16's steps on disk when it is staged. Every scan folder
//! is made inside the test's own folder and checked untouched at the end
//! ([`Untouched`]); a missing folder is only named, never made.

use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::{Discovery, settings_path, start_live};
use gateway_conformance::http::{RawResponse, exchange, request};
use gateway_conformance::{GatewayCommand, NO_HF, TestHome, test_settings_text};
use gateway_fakes::apps::Untouched;
use serde_json::{Value, json};

use super::models_folder::{library, page};

/// Writes `bytes` at `name` in `folder`; the file.
fn write(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let file = folder.join(name);
    fs::write(&file, bytes).unwrap();
    file
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// `path` as written in the settings file.
fn toml_text(path: &Path) -> String {
    text(path).replace('\\', "/")
}

/// Writes the test's settings file with `[local] scan_dirs = <list>`.
fn settings_with(home: &TestHome, list: &str) {
    let settings = settings_path(home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let body = format!(
        "{}\n[local]\nscan_dirs = {list}\n",
        test_settings_text(NO_HF)
    );
    fs::write(&settings, body).unwrap();
}

/// `GET path` with the key, as JSON.
fn get(found: &Discovery, path: &str) -> Value {
    let answer = request(found.port, "GET", path, &[&found.bearer()]).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()
}

/// `method path` with the key and the JSON `body`.
fn send(found: &Discovery, method: &str, path: &str, body: &str) -> RawResponse {
    let port = found.port;
    let mut text = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n{}\r\n",
        found.bearer()
    );
    write!(
        text,
        "Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
    exchange(port, &text).unwrap()
}

/// `path` with `?revision=` the settings' revision now (E-1.2).
fn revised(found: &Discovery, path: &str) -> String {
    let revision = get(found, "/admin/config-dirty")["revision"].clone();
    format!("{path}?revision={}", revision.as_str().unwrap())
}

/// Stages the settings file's `config` with `[local] scan_dirs` = `list`.
fn stage_scan_dirs(found: &Discovery, list: Value) -> RawResponse {
    let mut config = get(found, "/admin/config")["config"].clone();
    config["local"]["scan_dirs"] = list;
    let body = json!({ "config": config }).to_string();
    send(found, "PUT", &revised(found, "/admin/config"), &body)
}

/// The file names of the rows `added_by` `scan_folder`.
fn scanned(found: &Discovery) -> Vec<String> {
    let mut names: Vec<String> = library(found)
        .iter()
        .filter(|row| row["added_by"] == "scan_folder")
        .map(|row| {
            let name = row["name"].as_str().unwrap().replace('\\', "/");
            name.rsplit('/').next().unwrap().to_owned()
        })
        .collect();
    names.sort();
    names
}

#[test]
fn s19_15_stage_and_apply_a_scan_folder_without_restart() {
    let home = TestHome::new("s19_15_stage_and_apply").unwrap();
    let old = home.root().join("old");
    write(&old, "Old-Q4_K_M.gguf", b"old");
    let new = home.root().join("new");
    write(&new, "New-Q4_K_M.gguf", b"new");
    let run = home.root().join("run");
    write(&run, "Run-Q4_K_M.gguf", b"run");
    let before = [&old, &new, &run].map(|folder| Untouched::record(folder).unwrap());
    settings_with(&home, &format!("[\"{}\"]", toml_text(&old)));
    let command = GatewayCommand::new(&home).arg("--scan-dir").arg(&run);
    let (gateway, found) = start_live(&home, command).unwrap();
    assert_eq!(scanned(&found), ["Old-Q4_K_M.gguf", "Run-Q4_K_M.gguf"]);
    let entry = &get(&found, "/admin/config")["settings"]["local.scan_dirs"];
    assert_eq!(entry["applies"], "apply");
    let staged = stage_scan_dirs(
        &found,
        json!([{"path": toml_text(&new), "subfolders": true}]),
    );
    assert_eq!(staged.status, 200, "{}", staged.text());
    let pending = get(&found, "/admin/config-pending");
    let rows = pending["changes"].as_array().unwrap();
    assert!(
        rows.iter()
            .any(|row| row["path"] == "local.scan_dirs" && row["applies"] == "apply"),
        "{pending}"
    );
    assert_eq!(pending["restart_required"], false, "{pending}");
    let applied = send(&found, "POST", &revised(&found, "/admin/config-apply"), "");
    assert_eq!(applied.status, 200, "{}", applied.text());
    let mut applied: Value = applied.json().unwrap();
    applied.as_object_mut().unwrap().remove("revision");
    assert_eq!(
        applied,
        json!({"applied": true, "reloaded": true, "restart_required": false})
    );
    // At once, with no restart: the new folder's model, the old one's gone,
    // the `--scan-dir` folder kept.
    assert_eq!(scanned(&found), ["New-Q4_K_M.gguf", "Run-Q4_K_M.gguf"]);
    let cookie = page(&found);
    let cookie: Vec<&str> = cookie.iter().map(String::as_str).collect();
    let answer = request(found.port, "GET", "/admin/config", &cookie).unwrap();
    let settings = answer.json().unwrap()["settings"]["local.scan_dirs"].clone();
    let folders = settings["folders"].as_array().unwrap();
    assert_eq!(folders.len(), 2, "{settings}");
    assert_eq!(folders[0]["path"], toml_text(&new));
    assert_eq!(folders[0]["subfolders"], true);
    assert_eq!(folders[0]["source"], "file");
    assert_eq!(folders[0]["status"], "ok");
    assert_eq!(folders[0]["models"].as_array().unwrap().len(), 1);
    assert_eq!(folders[1]["source"], "command_line");
    // The value in effect: the new folder, then the `--scan-dir` one.
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let same = |shown: &Value, folder: &Path| {
        normalize(shown.as_str().unwrap()) == normalize(&text(folder))
    };
    let value = &settings["value"];
    assert_eq!(value.as_array().unwrap().len(), 2, "{settings}");
    assert_eq!(value[0]["subfolders"], true, "{settings}");
    assert!(same(&value[0]["path"], &new), "{settings}");
    assert!(same(&value[1], &run), "{settings}");
    gateway.kill().unwrap();
    for (folder, recorded) in [&old, &new, &run].into_iter().zip(before) {
        recorded.check(folder).unwrap();
    }
    home.remove().unwrap();
}

#[test]
fn s19_16_staged_missing_folder_is_422() {
    let home = TestHome::new("s19_16_staged_missing_422").unwrap();
    // Saved in the settings file, never made: kept when staging others.
    let unplugged = home.root().join("unplugged");
    let good = home.root().join("good");
    write(&good, "Good-Q4_K_M.gguf", b"good");
    let file_only = write(&home.root().join("files"), "Not-A-Folder.gguf", b"f");
    let files = home.root().join("files");
    let before = [&good, &files].map(|folder| Untouched::record(folder).unwrap());
    settings_with(&home, &format!("[\"{}\"]", toml_text(&unplugged)));
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let missing = home.root().join("never-made");
    let refused = stage_scan_dirs(
        &found,
        json!([
            toml_text(&unplugged),
            toml_text(&missing),
            toml_text(&file_only)
        ]),
    );
    assert_eq!(refused.status, 422, "{}", refused.text());
    let body: Value = refused.json().unwrap();
    assert_eq!(body["error"]["code"], "config_write_rejected", "{body}");
    let messages: Vec<String> = body["error"]["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["message"].as_str().unwrap().to_owned())
        .collect();
    assert!(
        messages.contains(&format!(
            "local.scan_dirs ({}): Path does not exist",
            toml_text(&missing)
        )),
        "{messages:?}"
    );
    assert!(
        messages.contains(&format!(
            "local.scan_dirs ({}): Path must be a directory, not a file",
            toml_text(&file_only)
        )),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|message| message.contains("unplugged")),
        "{messages:?}"
    );
    // Nothing was staged; the saved missing folder with a good one stages.
    assert_eq!(get(&found, "/admin/config-dirty")["dirty"], false);
    let staged = stage_scan_dirs(&found, json!([toml_text(&unplugged), toml_text(&good)]));
    assert_eq!(staged.status, 200, "{}", staged.text());
    gateway.kill().unwrap();
    for (folder, recorded) in [&good, &files].into_iter().zip(before) {
        recorded.check(folder).unwrap();
    }
    assert!(!unplugged.exists());
    assert!(!missing.exists());
    home.remove().unwrap();
}
