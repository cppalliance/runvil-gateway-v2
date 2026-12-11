//! Clear's safety cases (S-19.38, S-19.26): places of other apps and
//! folders the owner chose that are, hold or sit inside the folder being
//! cleared; folders that turned into links; files reached through a
//! junction; downloads under way; hard links; the settings file by its
//! identity; holds that outlive a request. Everything is made inside each
//! test's own folder.

use super::clear_tests::clear;
use super::clear_tests::entry;
use super::clear_tests::in_use;
use super::clear_tests::made;
use super::clear_tests::own;
use super::clear_tests::row;
use super::clear_tests::snapshot;
use super::clear_tests::write;
use crate::download::pick::parse_source;
use crate::library::disk::others::OtherApps;
use crate::library::disk::scan::ScanDir;
use crate::library::found::tests::download;
use crate::library::remove::tests::link_folder;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::scratch::Scratch;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// More builders for a test library.
type Builder = Box<dyn FnOnce(crate::library::Library) -> crate::library::Library>;

pub(super) fn nobody() -> Models {
    Models::new(Vec::<String>::new(), 0)
}

/// Other apps' folders: only `ollama` and `lm_studio` as given.
pub(super) fn apps(ollama: Vec<PathBuf>, lm_studio: Vec<PathBuf>, links: PathBuf) -> OtherApps {
    OtherApps {
        lm_studio_settings: None,
        lm_studio,
        ollama,
        hermes: Vec::new(),
        links,
    }
}

#[tokio::test]
async fn s19_26_s19_38_an_app_or_scan_folder_that_is_or_holds_the_models_folder_refuses_the_row() {
    let scratch = Scratch::new("clear-app-folder");
    let own = own(&scratch);
    write(&own.models.join("blobs").join("sha256-x"), 5);
    write(&own.models.join("model.gguf"), 6);
    let links = crate::llama::links::folder(&own.runtime);
    let models_text = own.models.display().to_string();
    let cases: Vec<(Builder, String)> = vec![
        (
            {
                let apps = apps(vec![own.models.clone()], Vec::new(), links.clone());
                Box::new(move |library| library.with_other_apps(apps))
            },
            format!("{models_text} is or lies inside Ollama's models folder; it is not cleared"),
        ),
        (
            {
                let apps = apps(Vec::new(), vec![own.state.clone()], links.clone());
                Box::new(move |library| library.with_other_apps(apps))
            },
            format!("{models_text} is or lies inside LM Studio's models folder; it is not cleared"),
        ),
        (
            {
                let dirs = vec![ScanDir::in_file(&own.models, false)];
                Box::new(move |library| library.with_scan_dirs(dirs))
            },
            format!("{models_text} is or lies inside a scan folder; it is not cleared"),
        ),
    ];
    for (more, reason) in cases {
        let before = snapshot(&own.models);
        let library = made(&scratch, &own, Vec::new(), &nobody(), more);
        let sizes = row(&library, "gateway_models").await;
        assert_eq!(sizes["clear_size_bytes"], 0, "{sizes}");
        assert_eq!(sizes["clear_entry_count"], 0, "{sizes}");
        let results = clear(&library, &["gateway_models"]);
        assert_eq!(
            results[0],
            json!({"key": "gateway_models", "freed_bytes": 0, "removed_entries": 0, "errors": [reason]})
        );
        assert_eq!(snapshot(&own.models), before);
    }
}

#[tokio::test]
async fn s19_35_s19_38_a_state_folder_turned_link_is_refused_nothing_followed() {
    let scratch = Scratch::new("clear-state-link");
    let own = own(&scratch);
    let real_state = scratch.join("elsewhere");
    write(&real_state.join("runtime").join("work.bin"), 3);
    fs::create_dir_all(own.state.parent().unwrap()).unwrap();
    link_folder(&real_state, &own.state);
    let before = snapshot(&real_state);
    let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(
        results[0]["errors"],
        json!([format!("Cache root is a symlink: {}", own.state.display())])
    );
    assert_eq!(results[0]["freed_bytes"], 0);
    assert_eq!(snapshot(&real_state), before);
}

#[tokio::test]
async fn s19_26_s19_38_an_entry_file_reached_through_a_junction_keeps_the_junction() {
    let scratch = Scratch::new("clear-entry-junction");
    let own = own(&scratch);
    let real = own.models.join("real");
    write(&real.join("Mine.gguf"), 7);
    link_folder(&real, &own.models.join("link"));
    write(&own.models.join("hand.gguf"), 2);
    let path = own.models.join("link").join("Mine.gguf");
    let entries = vec![entry("mine", &path.to_string_lossy())];
    let models = Models::new(["mine".to_owned()], 0);
    let library = made(&scratch, &own, entries, &models, |library| library);
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["errors"], json!([]));
    assert_eq!(results[0]["freed_bytes"], 2);
    assert_eq!(
        fs::read(&path).unwrap().len(),
        7,
        "still reached as written"
    );
}

#[tokio::test]
async fn s19_38_a_download_under_way_keeps_its_files() {
    let scratch = Scratch::new("clear-download-running");
    let own = own(&scratch);
    let busy = own.models.join("acme").join("Busy-GGUF");
    write(&busy.join("Busy-Q8_0.gguf.part"), 9);
    write(&own.models.join("hand.gguf"), 2);
    let jobs = crate::downloads::Jobs::default();
    let source = "acme/Busy-GGUF:Q8_0";
    let _job = jobs
        .table()
        .add(source.to_owned(), parse_source(source).unwrap());
    let library = made(&scratch, &own, Vec::new(), &nobody(), move |library| {
        library.with_jobs(jobs)
    });
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["errors"], json!([in_use(&busy)]));
    assert_eq!(results[0]["freed_bytes"], 2);
    assert_eq!(fs::read(busy.join("Busy-Q8_0.gguf.part")).unwrap().len(), 9);
}

#[tokio::test]
async fn s19_34_s19_38_a_hard_linked_file_counts_once_when_all_its_names_go() {
    let scratch = Scratch::new("clear-hard-links");
    let own = own(&scratch);
    let a = own.runtime.join("work").join("a.bin");
    write(&a, 10);
    fs::hard_link(&a, own.runtime.join("work").join("b.bin")).unwrap();
    // One name outside: removing the inside one frees nothing.
    let outside = scratch.join("outside.bin");
    write(&own.runtime.join("c.bin"), 4);
    fs::hard_link(own.runtime.join("c.bin"), &outside).unwrap();
    let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
    let sizes = row(&library, "gateway_runtime").await;
    assert_eq!(sizes["clear_size_bytes"], 10, "{sizes}");
    let results = clear(&library, &["gateway_runtime"]);
    assert_eq!(results[0]["freed_bytes"], 10);
    assert_eq!(fs::read(&outside).unwrap().len(), 4);
}

/// The 8.3 short form of `path`, when Windows gives one.
#[cfg(windows)]
pub(super) fn short_form(path: &Path) -> Option<PathBuf> {
    use std::os::windows::process::CommandExt as _;
    // Written as it is: cmd reads its own quotes.
    let output = std::process::Command::new("cmd")
        .raw_arg(format!(
            "/C for %I in (\"{}\") do @echo %~sI",
            path.display()
        ))
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let short = PathBuf::from(text);
    (short.file_name() != path.file_name() && short.exists()).then_some(short)
}

#[cfg(not(windows))]
pub(super) fn short_form(_path: &Path) -> Option<PathBuf> {
    None
}

#[tokio::test]
async fn s19_34_s19_38_the_settings_file_is_kept_by_what_it_is_not_its_spelling() {
    let scratch = Scratch::new("clear-settings-short");
    let mut own = own(&scratch);
    let settings = own.models.join("gateway-settings.toml");
    write(&settings, 3);
    write(&own.models.join("hand.gguf"), 2);
    let Some(short) = short_form(&settings) else {
        eprintln!("skipped: this drive gives no 8.3 short names");
        return;
    };
    own.settings = short;
    let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["freed_bytes"], 2);
    assert!(settings.is_file());
}

/// Waits up to ten seconds for `held` to be free again.
fn freed_within(held: &Arc<tokio::sync::Mutex<()>>) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if held.try_lock().is_ok() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    false
}

#[tokio::test]
async fn s19_38_s19_24_the_holds_outlive_a_dropped_request() {
    let scratch = Scratch::new("clear-holds");
    let own = own(&scratch);
    write(&own.runtime.join("work.bin"), 3);
    download(
        &own.models,
        ("acme", "Tiny-GGUF", "Q8_0"),
        &[("Tiny-Q8_0.gguf", b"weights")],
        None,
        true,
    );
    let library = made(&scratch, &own, Vec::new(), &nobody(), |library| library);
    for removing in [false, true] {
        let room = Arc::new(tokio::sync::Mutex::new(()));
        let held = Arc::clone(&room).lock_owned().await;
        let (go, gate) = std::sync::mpsc::channel::<()>();
        let library = Arc::clone(&library);
        let request = tokio::spawn(async move {
            if removing {
                library
                    .remove_paused("acme/Tiny-GGUF:Q8_0".to_owned(), held, gate)
                    .await
                    .map(|_| ())
                    .map_err(|_| ())
            } else {
                library
                    .clear_caches_paused(vec!["gateway_runtime".to_owned()], held, gate)
                    .await
                    .map(|_| ())
                    .map_err(|_| ())
            }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        // The caller goes away while the disk work waits at its gate.
        request.abort();
        let _ = request.await;
        assert!(room.try_lock().is_err(), "held while the work goes on");
        go.send(()).unwrap();
        assert!(freed_within(&room), "given back once the work ends");
    }
    assert!(!own.runtime.join("work.bin").exists());
    assert!(
        !own.models
            .join("acme")
            .join("Tiny-GGUF")
            .join("Tiny-Q8_0.gguf")
            .exists()
    );
}

#[tokio::test]
async fn s19_38_s18_37_a_link_model_s_download_keeps_its_folder() {
    let scratch = Scratch::new("clear-link-download");
    let own = own(&scratch);
    let link = "https://files.example/org/repo/resolve/main/linked.gguf";
    let file = crate::download::link::place_of(&own.models, link);
    let folder = file.parent().unwrap().to_path_buf();
    // Its unfinished file and the pin it was begun for.
    write(&crate::download::fetch::part_path(&file), 9);
    write(&crate::download::link::pin_path(&file), 64);
    write(&own.models.join("hand.gguf"), 2);
    let models = Models::new(["linked".to_owned()], 0);
    assert!(models.try_begin("linked", State::Downloading));
    let library = made(
        &scratch,
        &own,
        vec![entry("linked", link)],
        &models,
        |library| library,
    );
    let results = clear(&library, &["gateway_models"]);
    assert_eq!(results[0]["errors"], json!([in_use(&folder)]));
    assert_eq!(results[0]["freed_bytes"], 2);
    assert_eq!(
        fs::read(crate::download::fetch::part_path(&file))
            .unwrap()
            .len(),
        9
    );
    assert_eq!(
        fs::read(crate::download::link::pin_path(&file))
            .unwrap()
            .len(),
        64
    );
}
