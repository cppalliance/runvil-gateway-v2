//! Clear (S-19.38, S-19.26) where places are spelled another way (letter
//! case, a trailing separator, `\\?\`, 8.3 short names), where a kept place
//! is reached through a junction, and where a list of kept places cannot be
//! read: Clear then refuses rather than guess. Everything is made inside
//! each test's own folder.

use super::clear_tests::clear;
use super::clear_tests::entry;
use super::clear_tests::made;
use super::clear_tests::own;
use super::clear_tests::snapshot;
use super::clear_tests::write;
use super::safety_tests::apps;
use super::safety_tests::nobody;
use super::safety_tests::short_form;
use crate::disk::scan::ScanDir;
use crate::remove::tests::link_folder;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// `path` in capital letters (Windows does not tell them apart).
fn shouted(path: &Path) -> PathBuf {
    PathBuf::from(path.to_string_lossy().to_uppercase())
}

/// Asserts `result` refused the clear (one error starting `start`) and
/// freed nothing.
fn refused(result: &Value, start: &str) {
    assert_eq!(result["freed_bytes"], 0, "{result}");
    let errors = result["errors"].as_array().unwrap();
    assert_eq!(errors.len(), 1, "{result}");
    let error = errors[0].as_str().unwrap();
    assert!(error.contains(start), "{error}");
}

#[tokio::test]
async fn s19_35_s19_38_a_link_on_the_way_is_found_however_the_folders_are_spelled() {
    let scratch = Scratch::new("clear-spelled-link");
    let base = own(&scratch);
    let real_state = scratch.join("elsewhere");
    write(&real_state.join("models").join("hand.gguf"), 3);
    fs::create_dir_all(base.state.parent().unwrap()).unwrap();
    link_folder(&real_state, &base.state);
    let before = snapshot(&real_state);
    let mut spellings = if cfg!(windows) {
        vec![shouted(&base.state.join("models"))]
    } else {
        vec![base.state.join("models")]
    };
    spellings.extend(short_form(&base.state).map(|short| short.join("models")));
    for models in spellings {
        let mut own = own(&scratch);
        own.models = models.clone();
        let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
        let results = clear(&library, &["gateway_models"]);
        refused(&results[0], "Cache root is a symlink: ");
        assert_eq!(snapshot(&real_state), before, "{}", models.display());
    }
}

#[tokio::test]
async fn s19_26_s19_38_an_entry_through_a_short_named_junction_keeps_it() {
    let scratch = Scratch::new("clear-short-junction");
    let own = own(&scratch);
    let real = own.models.join("real");
    write(&real.join("Mine.gguf"), 7);
    let junction = own.models.join("my-long-junction");
    link_folder(&real, &junction);
    write(&own.models.join("hand.gguf"), 2);
    let Some(short) = short_form(&junction) else {
        eprintln!("skipped: this drive gives no 8.3 short names");
        return;
    };
    let path = short.join("Mine.gguf");
    let entries = vec![entry("mine", &path.to_string_lossy())];
    let models = Models::new(["mine".to_owned()], 0);
    let library = made(&scratch, &own, entries, &models, |library| library);
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 2, "{}", results[0]);
    assert!(
        fs::symlink_metadata(&junction).is_ok(),
        "the junction stays"
    );
    assert_eq!(fs::read(junction.join("Mine.gguf")).unwrap().len(), 7);
}

#[tokio::test]
async fn s19_38_a_list_of_kept_places_that_cannot_be_read_stops_the_clear() {
    let scratch = Scratch::new("clear-unreadable-lists");
    let own = own(&scratch);
    write(&own.models.join("hand.gguf"), 2);
    write(&own.runtime.join("work.bin"), 3);
    let remembered = own.state.join("download-folders.toml");
    let history = own.state.join("hf-cache-history.toml");
    let big = format!("folders = []\n# {}\n", "x".repeat(70 * 1024));
    let cases: Vec<(&PathBuf, String)> = vec![
        (&remembered, big),
        (&remembered, "folders = [".to_owned()),
        (&remembered, "folders = \"C:/x\"\n".to_owned()),
        (&remembered, "folders = [\"relative\"]\n".to_owned()),
        (&history, "locations = [".to_owned()),
    ];
    for (file, text) in cases {
        fs::write(file, &text).unwrap();
        let before = snapshot(&own.state);
        let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
        let results = clear(&library, &["gateway_models", "gateway_runtime"]);
        for result in &results {
            refused(result, "could not be read");
        }
        assert_eq!(snapshot(&own.state), before, "{}", file.display());
        fs::remove_file(file).unwrap();
    }
    // LM Studio's settings file that cannot be read.
    let settings = scratch.join("lmstudio").join("settings.json");
    write(&settings, 0);
    fs::write(&settings, "{ not json").unwrap();
    let before = snapshot(&own.state);
    let mut lm = apps(Vec::new(), Vec::new(), crate::links::folder(&own.runtime));
    lm.lm_studio_settings = Some(settings);
    let library = made(&scratch, &own, Vec::new(), &nobody(), move |library| {
        library.with_other_apps(lm)
    });
    let results = clear(&library, &["gateway_models"]);
    refused(&results[0], "could not be read");
    assert_eq!(snapshot(&own.state), before);
}

#[tokio::test]
async fn s19_26_s19_38_a_scan_folder_reached_through_a_junction_keeps_the_junction() {
    let scratch = Scratch::new("clear-scan-junction");
    let own = own(&scratch);
    let elsewhere = scratch.join("scanned");
    write(&elsewhere.join("s.gguf"), 4);
    let junction = own.models.join("scan-link");
    fs::create_dir_all(&own.models).unwrap();
    link_folder(&elsewhere, &junction);
    write(&own.models.join("hand.gguf"), 2);
    let dirs = vec![ScanDir::in_file(&junction, false)];
    let library = made(&scratch, &own, Vec::new(), &nobody(), move |library| {
        library.with_scan_dirs(dirs)
    });
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 2, "{}", results[0]);
    assert!(
        fs::symlink_metadata(&junction).is_ok(),
        "the junction stays"
    );
    assert_eq!(fs::read(elsewhere.join("s.gguf")).unwrap().len(), 4);
}

#[tokio::test]
async fn s19_26_s19_38_kept_places_spelled_another_way_still_count() {
    let scratch = Scratch::new("clear-spelled-places");
    let own = own(&scratch);
    write(&own.models.join("scan").join("s.gguf"), 4);
    write(&own.models.join("hand.gguf"), 2);
    // A scan folder written another way: capitals and a trailing separator
    // on Windows, a trailing separator elsewhere.
    let scan = if cfg!(windows) {
        PathBuf::from(format!("{}\\", shouted(&own.models.join("scan")).display()))
    } else {
        PathBuf::from(format!("{}/", own.models.join("scan").display()))
    };
    let dirs = vec![ScanDir::in_file(&scan, false)];
    let library = made(&scratch, &own, Vec::new(), &nobody(), move |library| {
        library.with_scan_dirs(dirs)
    });
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 2, "{}", results[0]);
    assert!(own.models.join("scan").join("s.gguf").is_file());
    // An Ollama folder written with `\\?\` that is the models folder
    // (Windows verbatim path syntax).
    #[cfg(windows)]
    {
        write(&own.models.join("hand.gguf"), 2);
        let before = snapshot(&own.models);
        let ollama = PathBuf::from(format!(r"\\?\{}", own.models.display()));
        let others = apps(vec![ollama], Vec::new(), crate::links::folder(&own.runtime));
        let library = made(&scratch, &own, Vec::new(), &nobody(), move |library| {
            library.with_other_apps(others)
        });
        let results = clear(&library, &["gateway_models"]);
        refused(&results[0], "Ollama's models folder");
        assert_eq!(snapshot(&own.models), before);
    }
}
