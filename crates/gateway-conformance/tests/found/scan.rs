//! Part 22e: scan folders, from `[local] scan_dirs` (S-19.15 to S-19.17)
//! and from `--scan-dir` for one run (S-1.5), seen through
//! `GET /admin/library`. Every scan folder is made inside the test's own
//! folder and checked untouched at the end ([`Untouched`]); a network path
//! or a private folder is only named as text, never made.

use std::fs;
use std::path::{Path, PathBuf};

use gateway_conformance::discovery::{Discovery, log_path, settings_path, start_live};

use gateway_conformance::{GatewayCommand, NO_HF, TestHome, test_settings_text};
use gateway_fakes::apps::Untouched;

use gateway_conformance::http::request;
use serde_json::{Value, json};

use super::models_folder::{library, page};
use super::tests::EXIT_TIMEOUT;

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

/// `path` as a TOML string's inside.
fn toml_text(path: &Path) -> String {
    text(path).replace('\\', "/")
}

/// Writes the test's settings file with `[local] scan_dirs = <list>`; its
/// bytes.
fn settings_with(home: &TestHome, list: &str) -> Vec<u8> {
    let settings = settings_path(home);
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let body = format!(
        "{}\n[local]\nscan_dirs = {list}\n",
        test_settings_text(NO_HF)
    );
    fs::write(&settings, &body).unwrap();
    body.into_bytes()
}

/// The names of the rows `added_by` `scan_folder`.
fn scanned(found: &Discovery) -> Vec<String> {
    library(found)
        .iter()
        .filter(|row| row["added_by"] == "scan_folder")
        .map(|row| row["name"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn s19_15_scan_dirs_in_gateway_toml_list_their_models() {
    let home = TestHome::new("s19_15_scan_dirs_list_their_models").unwrap();
    let deep = home.root().join("deep");
    let top = write(&deep, "Top-Q4_K_M.gguf", b"top");
    let below = write(&deep, "x/y/z/Below.gguf", b"below");
    let flat = home.root().join("flat");
    let own = write(&flat, "Own.gguf", b"own");
    write(&flat, "x/y/z/Not.gguf", b"not");
    let before_deep = Untouched::record(&deep).unwrap();
    let before_flat = Untouched::record(&flat).unwrap();
    settings_with(
        &home,
        &format!(
            "[{{ path = \"{}\", subfolders = true }}, \"{}\"]",
            toml_text(&deep),
            toml_text(&flat)
        ),
    );
    let (gateway, found) = start_live(&home, GatewayCommand::new(&home)).unwrap();
    let rows = library(&found);
    let names = scanned(&found);
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let spelled = |path: &Path| {
        // As the settings file spells the folder, `/` and all.
        names
            .iter()
            .find(|name| normalize(name) == normalize(&text(path)))
            .cloned()
    };
    assert!(spelled(&top).is_some(), "{names:?}");
    assert!(spelled(&below).is_some(), "{names:?}");
    assert!(spelled(&own).is_some(), "{names:?}");
    assert_eq!(names.len(), 3, "{names:?}");
    let row = rows
        .iter()
        .find(|row| Some(row["name"].as_str().unwrap().to_owned()) == spelled(&top))
        .unwrap();
    assert_eq!(row["title"], "Top-Q4_K_M");
    assert_eq!(row["author"], "local file");
    assert_eq!(row["quant"], "GGUF");
    assert_eq!(row["location"], "path");
    assert_eq!(row["removable"], false);
    gateway.kill().unwrap();
    before_deep.check(&deep).unwrap();
    before_flat.check(&flat).unwrap();
    home.remove().unwrap();
}

// A `//server/share` path is refused lexically as a UNC path on Windows
// (S-2.18); Linux remote filesystems are refused through mountinfo instead.
#[cfg(windows)]
#[test]
fn s19_16_a_network_scan_dir_in_gateway_toml_is_invalid() {
    let home = TestHome::new("s19_16_a_network_scan_dir_is_invalid").unwrap();
    settings_with(&home, r#"["//server/share/models"]"#);
    let finished = GatewayCommand::new(&home).run(EXIT_TIMEOUT).unwrap();
    assert!(!finished.status.success());
    let log = fs::read_to_string(log_path(&home)).unwrap();
    assert!(
        log.contains(
            "local.scan_dirs (//server/share/models): A network or device path can't be a scan folder"
        ),
        "{log}"
    );
    home.remove().unwrap();
}

#[test]
fn s1_5_scan_dir_folders_for_this_run_only() {
    let home = TestHome::new("s1_5_scan_dir_folders_for_this_run_only").unwrap();
    let one = home.root().join("one");
    let first = write(&one, "First.gguf", b"1");
    let two = home.root().join("two");
    let second = write(&two, "Second.gguf", b"2");
    let three = home.root().join("three");
    let third = write(&three, "Third.gguf", b"3");
    let befores: Vec<Untouched> = [&one, &two, &three]
        .iter()
        .map(|folder| Untouched::record(folder).unwrap())
        .collect();
    let written = settings_with(&home, &format!("[\"{}\"]", toml_text(&three)));
    // Two folders joined by the path separator, an empty part, and a folder
    // the settings file already has, which is not listed twice.
    let separator = if cfg!(windows) { ';' } else { ':' };
    let joined = format!("{}{separator}{separator}{}", text(&one), text(&two));
    let command = GatewayCommand::new(&home)
        .arg("--scan-dir")
        .arg(&joined)
        .arg("--scan-dir")
        .arg(&three);
    let (gateway, found) = start_live(&home, command).unwrap();
    let names = scanned(&found);
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let has = |path: &Path| {
        names
            .iter()
            .filter(|name| normalize(name) == normalize(&text(path)))
            .count()
    };
    assert_eq!(has(&first), 1, "{names:?}");
    assert_eq!(has(&second), 1, "{names:?}");
    assert_eq!(has(&third), 1, "{names:?}");
    gateway.kill().unwrap();
    // Never written to the settings file (S-2.2).
    assert_eq!(fs::read(settings_path(&home)).unwrap(), written);
    for (before, folder) in befores.iter().zip([&one, &two, &three]) {
        before.check(folder).unwrap();
    }
    home.remove().unwrap();
}

#[test]
fn s1_5_a_refused_scan_dir_is_skipped_with_a_warning() {
    let home = TestHome::new("s1_5_a_refused_scan_dir_is_skipped").unwrap();
    let good = home.root().join("good");
    let kept = write(&good, "Kept.gguf", b"k");
    let file = write(home.root(), "file.txt", b"x");
    let missing = home.root().join("missing");
    // Named only, never made.
    let private = home.root().join(".unsloth").join("models");
    let command = GatewayCommand::new(&home)
        .arg("--scan-dir")
        .arg(&missing)
        .arg("--scan-dir")
        .arg(&file)
        .arg("--scan-dir")
        .arg(&private)
        .arg("--scan-dir")
        .arg(&good);
    let (gateway, found) = start_live(&home, command).unwrap();
    let names = scanned(&found);
    assert_eq!(names.len(), 1, "{names:?}");
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    assert!(normalize(&names[0]) == normalize(&text(&kept)), "{names:?}");
    gateway.kill().unwrap();
    let log = fs::read_to_string(log_path(&home)).unwrap();
    let skipped: Vec<&str> = log
        .lines()
        .filter(|line| line.contains("--scan-dir folder skipped: "))
        .collect();
    assert_eq!(skipped.len(), 3, "{log}");
    // S-1.5's exact words: `--scan-dir folder skipped: <reason>`.
    assert!(
        skipped[0].ends_with("--scan-dir folder skipped: Path does not exist"),
        "{log}"
    );
    assert!(
        skipped[1].ends_with("--scan-dir folder skipped: Path must be a directory, not a file"),
        "{log}"
    );
    assert!(
        skipped[2].contains("--scan-dir folder skipped: --scan-dir ("),
        "{log}"
    );
    assert!(skipped[2].contains("private folder"), "{log}");
    assert!(!home.root().join(".unsloth").exists());
    home.remove().unwrap();
}

#[test]
fn s1_5_scan_dir_without_a_value_prints_usage_non_zero() {
    let home = TestHome::new("s1_5_scan_dir_without_a_value").unwrap();
    let finished = GatewayCommand::new(&home)
        .arg("--scan-dir")
        .run(EXIT_TIMEOUT)
        .unwrap();
    assert_eq!(finished.status.code(), Some(2));
    assert!(
        finished.stderr.contains("--scan-dir needs a folder"),
        "{}",
        finished.stderr
    );
    assert!(finished.stderr.contains("Usage:"), "{}", finished.stderr);
    home.remove().unwrap();
}

/// `GET /admin/config`'s `settings["local.scan_dirs"].folders`, asked with
/// `headers`.
fn folders(found: &Discovery, headers: &[&str]) -> Vec<Value> {
    let answer = request(found.port, "GET", "/admin/config", headers).unwrap();
    assert_eq!(answer.status, 200, "{}", answer.text());
    answer.json().unwrap()["settings"]["local.scan_dirs"]["folders"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn s19_18_s2_6_folders_report_in_get_admin_config() {
    let home = TestHome::new("s19_18_s2_6_folders_report").unwrap();
    let with = home.root().join("with");
    let model = write(&with, "Held-Q4_K_M.gguf", b"m");
    // Saved in the settings file, never made: kept and reported missing.
    let missing = home.root().join("missing");
    let run = home.root().join("run-only");
    let only = write(&run, "Run.gguf", b"r");
    let before_with = Untouched::record(&with).unwrap();
    let before_run = Untouched::record(&run).unwrap();
    settings_with(
        &home,
        &format!(
            "[\"{}\", {{ path = \"{}\", subfolders = true }}]",
            toml_text(&with),
            toml_text(&missing)
        ),
    );
    let command = GatewayCommand::new(&home).arg("--scan-dir").arg(&run);
    let (gateway, found) = start_live(&home, command).unwrap();
    let cookie = page(&found);
    let cookie: Vec<&str> = cookie.iter().map(String::as_str).collect();
    let rows = folders(&found, &cookie);
    // Named as the library names them: as the settings file spells them.
    let names = scanned(&found);
    let normalize = |value: &str| value.replace('\\', "/").to_lowercase();
    let spelled = |file: &Path| {
        names
            .iter()
            .find(|name| normalize(name) == normalize(&text(file)))
            .cloned()
            .unwrap()
    };
    assert_eq!(
        rows,
        [
            json!({"path": toml_text(&with), "subfolders": false, "source": "file",
                "status": "ok", "models": [spelled(&model)]}),
            json!({"path": toml_text(&missing), "subfolders": true, "source": "file",
                "status": "missing", "models": []}),
            json!({"path": text(&run), "subfolders": false, "source": "command_line",
                "status": "ok", "models": [spelled(&only)]}),
        ]
    );
    // With the key: the models by their location codes, as `/admin/library`
    // gives them; the folders as written.
    let bearer = found.bearer();
    let keyed = folders(&found, &[&bearer]);
    let listed = request(found.port, "GET", "/admin/library", &[&bearer]).unwrap();
    let codes: Vec<Value> = listed.json().unwrap()["models"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["added_by"] == "scan_folder")
        .map(|row| row["name"].clone())
        .collect();
    assert_eq!(keyed[0]["models"], json!([codes[0]]));
    assert_eq!(keyed[2]["models"], json!([codes[1]]));
    assert!(codes[0].as_str().unwrap().starts_with("loc:"), "{codes:?}");
    assert_eq!(keyed[0]["path"], toml_text(&with));
    assert!(!format!("{keyed:?}").contains("Held-Q4_K_M"), "{keyed:?}");
    gateway.kill().unwrap();
    before_with.check(&with).unwrap();
    before_run.check(&run).unwrap();
    assert!(!missing.exists());
    home.remove().unwrap();
}
