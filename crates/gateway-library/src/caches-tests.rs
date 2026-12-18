//! The cache sizes of a stand-in home inside the test's own folder; the
//! variables are a stand-in too, pip and npm are never asked, and the drive
//! table is a made-up one (only the temporary folder's drive).

use super as ask;
use super::Setup;
use super::measure::Os;
use super::measure::Own;
use crate::browse::Folders;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
type Library = crate::Library<Models>;
use gateway_platform::test_support::FakeDrives as Fake;
use serde_json::Value;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
/// Every key, in order.
const KEYS: [&str; 19] = [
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
];

fn write(path: &Path, bytes: usize) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, vec![b'x'; bytes]).unwrap();
}

/// The home folder in `scratch`.
fn home(scratch: &Scratch) -> PathBuf {
    scratch.join("home")
}

/// A library whose caches are those of the home folder in `scratch`, with
/// the variables `vars`.
fn library(scratch: &Scratch, vars: &[(&'static str, PathBuf)]) -> Arc<Library> {
    library_asking(scratch, vars, ask::nobody())
}

/// [`library`], pip and npm asked through `asker`.
fn library_asking(
    scratch: &Scratch,
    vars: &[(&'static str, PathBuf)],
    asker: ask::Ask,
) -> Arc<Library> {
    make_library(scratch, vars, asker, None)
}

/// A library whose Unix system-drive device is that of `system_root`.
#[cfg(unix)]
fn library_on_system_root(
    scratch: &Scratch,
    vars: &[(&'static str, PathBuf)],
    system_root: PathBuf,
) -> Arc<Library> {
    make_library(scratch, vars, ask::nobody(), Some(system_root))
}

/// A library over `scratch` with `vars`, `asker` and the optional Unix
/// system-root stand-in.
fn make_library(
    scratch: &Scratch,
    vars: &[(&'static str, PathBuf)],
    asker: ask::Ask,
    system_root: Option<PathBuf>,
) -> Arc<Library> {
    let home = home(scratch);
    fs::create_dir_all(&home).unwrap();
    let state = home.join(".runvil");
    let own = Own {
        runtime: state.join("runtime"),
        models: state.join("models"),
        llama: state.join("llama.cpp"),
        logs: state.join("logs"),
        settings: state.join("gateway.toml"),
        state,
    };
    let lookup = vars.to_vec();
    let var = move |name: &str| {
        lookup
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| OsString::from(value))
    };
    let hf_cache = var("HF_HUB_CACHE").map_or_else(
        || home.join(".cache").join("huggingface").join("hub"),
        PathBuf::from,
    );
    let setup = Setup {
        home: home.clone(),
        temp: scratch.join("temp"),
        hf_cache,
        hf_setting: false,
        own: own.clone(),
        var: Arc::new(var),
        ask: asker,
        os: Os::Windows,
        #[cfg(unix)]
        system_root,
    };
    #[cfg(not(unix))]
    drop(system_root);
    let library = Library::new(own.models.clone(), Vec::new(), Models::new(Vec::new(), 0))
        .unwrap()
        .with_folders(Folders {
            home,
            drives: Fake::here().into_drives(),
            list_drives: false,
        })
        .with_caches(setup);
    Arc::new(library)
}

async fn sizes(library: &Arc<Library>, refresh: bool) -> Value {
    serde_json::to_value(Arc::clone(library).cache_sizes(refresh).await.unwrap()).unwrap()
}

fn row<'a>(sizes: &'a Value, key: &str) -> &'a Value {
    sizes["caches"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == key)
        .unwrap()
}

fn text(path: &Path) -> Value {
    Value::String(path.to_string_lossy().into_owned())
}

#[tokio::test]
async fn s19_34_s19_36_blocked_reasons_and_totals() {
    let scratch = Scratch::new("s19_36_blocked_reasons_and_totals");
    let h = home(&scratch);
    let state = h.join(".runvil");
    write(
        &h.join("AppData")
            .join("Local")
            .join("uv")
            .join("Cache")
            .join("a"),
        10,
    );
    write(
        &h.join(".cache")
            .join("huggingface")
            .join("hub")
            .join("models--a--b")
            .join("blobs")
            .join("x"),
        20,
    );
    write(&state.join("runtime").join("x"), 5);
    write(&state.join("models").join("m.gguf"), 7);
    write(&state.join("logs").join("gateway.log"), 3);
    let library = library(&scratch, &[]);
    let sizes = sizes(&library, false).await;
    let keys: Vec<&str> = sizes["caches"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["key"].as_str().unwrap())
        .collect();
    assert_eq!(keys, KEYS);
    let uv = row(&sizes, "uv");
    let uv_folder = text(&h.join("AppData").join("Local").join("uv").join("Cache"));
    assert_eq!(uv["paths"], Value::Array(vec![uv_folder.clone()]));
    assert_eq!(uv["measured_paths"], Value::Array(vec![uv_folder]));
    assert_eq!(
        (uv["size_bytes"].as_u64(), uv["entry_count"].as_u64()),
        (Some(10), Some(1))
    );
    assert_eq!(uv["present"], true);
    assert_eq!(uv["clearable"], false);
    assert_eq!(uv["clear_size_bytes"], 0);
    assert_eq!(uv["system_disk_bytes"], Value::Null);
    assert_eq!(
        uv["blocked_reason"],
        "This cache belongs to another program; the Gateway only clears its own."
    );
    let pip = row(&sizes, "pip");
    assert_eq!(pip["present"], false);
    assert_eq!(pip["paths"], Value::Array(Vec::new()));
    assert_eq!(pip["size_bytes"], 0);
    let hub = row(&sizes, "hf_hub");
    assert_eq!(hub["size_bytes"], 20);
    assert_eq!(hub["opt_in"], true);
    assert_eq!(
        hub["system_disk_bytes"], 0,
        "no SystemDrive in the stand-in"
    );
    assert_eq!(
        hub["blocked_reason"],
        "The Gateway never deletes from the Hugging Face cache."
    );
    let runtime = row(&sizes, "gateway_runtime");
    assert_eq!(runtime["clearable"], true);
    assert_eq!(runtime["clear_size_bytes"], 5);
    assert_eq!(runtime["clear_entry_count"], 1);
    assert_eq!(runtime["blocked_reason"], Value::Null);
    let models = row(&sizes, "gateway_models");
    assert_eq!(
        (models["opt_in"].clone(), models["clearable"].clone()),
        (Value::Bool(true), Value::Bool(true))
    );
    assert_eq!(models["clear_size_bytes"], 7);
    assert_eq!(
        row(&sizes, "gateway_llama_cpp")["blocked_reason"],
        "The Gateway never clears its llama.cpp install."
    );
    assert_eq!(row(&sizes, "gateway_llama_cpp")["present"], false);
    assert_eq!(
        row(&sizes, "gateway_logs")["blocked_reason"],
        "The Gateway never clears its logs."
    );
    assert_eq!(sizes["total_bytes"], 10 + 20 + 5 + 7 + 3);
    // Only the runtime: the models folder is opt-in.
    assert_eq!(sizes["clearable_bytes"], 5);
    #[cfg(any(windows, target_os = "linux"))]
    {
        assert!(sizes["free_bytes"].as_u64().is_some());
        assert!(sizes["total_disk_bytes"].as_u64() >= sizes["free_bytes"].as_u64());
    }
    assert_eq!(sizes["refreshing"], false);
}

#[tokio::test]
async fn s19_35_a_variable_set_to_home_is_never_walked() {
    let scratch = Scratch::new("s19_35_a_variable_set_to_home");
    let h = home(&scratch);
    write(&h.join("personal.txt"), 100);
    let library = library(
        &scratch,
        &[
            ("UV_CACHE_DIR", h.clone()),
            ("NUMBA_CACHE_DIR", h.join(".runvil")),
        ],
    );
    fs::create_dir_all(h.join(".runvil")).unwrap();
    let sizes = sizes(&library, false).await;
    let uv = row(&sizes, "uv");
    assert_eq!(uv["size_bytes"], 0);
    assert_eq!(uv["entry_count"], 0);
    assert_eq!(uv["paths"], Value::Array(vec![text(&h)]));
    assert_eq!(
        uv["blocked_reason"],
        format!("Refusing to delete a protected location: {}", h.display())
    );
    assert_eq!(
        row(&sizes, "numba")["blocked_reason"],
        format!(
            "Refusing to delete a protected location: {}",
            h.join(".runvil").display()
        )
    );
}

#[tokio::test]
async fn s19_35_sizes_are_kept_a_minute_and_refresh_measures_again() {
    let scratch = Scratch::new("s19_35_sizes_are_kept_a_minute");
    let uv = home(&scratch)
        .join("AppData")
        .join("Local")
        .join("uv")
        .join("Cache");
    write(&uv.join("a"), 10);
    let library = library(&scratch, &[]);
    assert_eq!(row(&sizes(&library, false).await, "uv")["size_bytes"], 10);
    write(&uv.join("b"), 5);
    let kept = sizes(&library, false).await;
    assert_eq!(row(&kept, "uv")["size_bytes"], 10);
    assert_eq!(kept["refreshing"], false);
    assert_eq!(row(&sizes(&library, true).await, "uv")["size_bytes"], 15);
}

#[tokio::test]
async fn s19_49_slow_rows_answer_last_size_with_refreshing() {
    let scratch = Scratch::new("s19_49_slow_rows");
    let uv = home(&scratch)
        .join("AppData")
        .join("Local")
        .join("uv")
        .join("Cache");
    write(&uv.join("a"), 10);
    // Nothing is kept, and every measuring counts as slow.
    let library = library(&scratch, &[]);
    let library = Arc::new(
        Arc::try_unwrap(library)
            .unwrap()
            .with_cache_timing(Duration::ZERO, Duration::ZERO),
    );
    let first = sizes(&library, false).await;
    assert_eq!(row(&first, "uv")["size_bytes"], 10);
    assert_eq!(
        first["refreshing"], false,
        "a first measuring is waited for"
    );
    write(&uv.join("b"), 5);
    let second = sizes(&library, false).await;
    assert_eq!(row(&second, "uv")["size_bytes"], 10, "the last size");
    assert_eq!(second["refreshing"], true);
    for _ in 0..200 {
        if KEYS.iter().all(|key| !library.measuring(key)) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let third = sizes(&library, false).await;
    assert_eq!(
        row(&third, "uv")["size_bytes"],
        15,
        "measured in the background"
    );
}

#[tokio::test]
async fn s19_35_s19_37_hugging_face_rows_count_every_known_home_once() {
    let scratch = Scratch::new("s19_35_hugging_face_homes");
    let h = home(&scratch);
    let in_use = scratch.join("other").join("hub");
    let old = scratch.join("old").join("hub");
    let default = h.join(".cache").join("huggingface").join("hub");
    write(&in_use.join("v"), 4);
    write(&old.join("models--o--p").join("x"), 8);
    write(&default.join("models--a--b").join("blobs").join("x"), 20);
    let history = h.join(".runvil").join("hf-cache-history.toml");
    write(&history, 0);
    fs::write(
        &history,
        format!(
            "locations = [{:?}, \"relative\"]\n",
            old.display().to_string()
        ),
    )
    .unwrap();
    // A Xet folder inside the default home's: only the outer one is
    // measured.
    let xet = h.join(".cache").join("huggingface").join("xet");
    let inner = xet.join("inner");
    write(&inner.join("chunk"), 2);
    write(&xet.join("other"), 1);
    let library = library(
        &scratch,
        &[
            ("HF_HUB_CACHE", in_use.clone()),
            ("HF_XET_CACHE", inner.clone()),
        ],
    );
    let sizes = sizes(&library, false).await;
    let hub = row(&sizes, "hf_hub");
    assert_eq!(hub["paths"], Value::Array(vec![text(&in_use)]));
    assert_eq!(
        hub["measured_paths"],
        Value::Array(vec![text(&in_use), text(&old), text(&default)])
    );
    assert_eq!(hub["size_bytes"], 4 + 8 + 20);
    let xet_row = row(&sizes, "hf_xet");
    assert_eq!(xet_row["paths"], Value::Array(vec![text(&inner)]));
    assert_eq!(xet_row["measured_paths"], Value::Array(vec![text(&xet)]));
    assert_eq!(xet_row["size_bytes"], 3);
    let (entries, truncated) = Arc::clone(&library)
        .cache_entries("hf_hub".to_owned())
        .await
        .unwrap()
        .unwrap();
    assert!(!truncated);
    let entries: Vec<(String, u64)> = entries
        .iter()
        .map(|entry| {
            let entry = serde_json::to_value(entry).unwrap();
            (
                entry["name"].as_str().unwrap().to_owned(),
                entry["size_bytes"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("models--a--b".to_owned(), 20),
            ("models--o--p".to_owned(), 8),
            ("v".to_owned(), 4),
        ]
    );
    for key in ["uv", "gateway_models", "nope"] {
        let answer = Arc::clone(&library)
            .cache_entries(key.to_owned())
            .await
            .unwrap();
        assert!(answer.is_none(), "{key}");
    }
}

#[cfg(windows)]
#[tokio::test]
async fn s19_35_system_disk_bytes_are_the_hugging_face_bytes_on_the_system_drive() {
    let scratch = Scratch::new("s19_35_system_disk_bytes");
    let h = home(&scratch);
    write(
        &h.join(".cache")
            .join("huggingface")
            .join("hub")
            .join("models--a--b")
            .join("blobs")
            .join("x"),
        20,
    );
    let letter = gateway_platform::Drives::drive_letter(scratch.path()).unwrap();
    let here = library(
        &scratch,
        &[("SystemDrive", PathBuf::from(format!("{letter}:")))],
    );
    let found = sizes(&here, false).await;
    assert_eq!(row(&found, "hf_hub")["system_disk_bytes"], 20);
    assert_eq!(row(&found, "hf_xet")["system_disk_bytes"], 0);
    assert_eq!(row(&found, "uv")["system_disk_bytes"], Value::Null);
    let other = if letter == 'Q' { 'R' } else { 'Q' };
    let elsewhere = library(
        &scratch,
        &[("SystemDrive", PathBuf::from(format!("{other}:")))],
    );
    assert_eq!(
        row(&sizes(&elsewhere, false).await, "hf_hub")["system_disk_bytes"],
        0
    );
}

#[tokio::test]
async fn s19_35_a_link_root_counts_once_by_where_it_leads_and_only_to_a_folder() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("s19_35_a_link_root");
    let npm = scratch.join("npm");
    write(&npm.join("_npx").join("a"), 4);
    link_folder(&npm.join("_npx"), &npm.join("_cacache"));
    let gone = scratch.join("gone");
    fs::create_dir(&gone).unwrap();
    let dangling = scratch.join("uv-link");
    link_folder(&gone, &dangling);
    fs::remove_dir(&gone).unwrap();
    let library = library(
        &scratch,
        &[
            ("npm_config_cache", npm.clone()),
            ("UV_CACHE_DIR", dangling.clone()),
        ],
    );
    let sizes = sizes(&library, false).await;
    let npm_row = row(&sizes, "npm");
    assert_eq!(
        npm_row["paths"],
        Value::Array(vec![text(&npm.join("_cacache"))])
    );
    assert_eq!(npm_row["size_bytes"], 4);
    assert_eq!(
        npm_row["blocked_reason"],
        format!(
            "Cache root is a symlink: {}",
            npm.join("_cacache").display()
        )
    );
    // A link leading nowhere is not a folder now.
    let uv = row(&sizes, "uv");
    assert_eq!(uv["present"], false);
    assert_eq!(
        uv["blocked_reason"],
        format!("Cache root is a symlink: {}", dangling.display())
    );
}

#[tokio::test]
async fn s19_48_one_ask_at_a_time_shared_by_requests() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let scratch = Scratch::new("s19_48_one_ask_at_a_time");
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&asked);
    let stand_in: ask::Ask = Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(300));
        None
    });
    let library = library_asking(&scratch, &[], stand_in);
    let (first, second) = tokio::join!(sizes(&library, true), sizes(&library, true));
    assert_eq!(first["refreshing"], false);
    assert_eq!(second["refreshing"], false);
    // pip and npm once each, shared by both requests.
    assert_eq!(asked.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn s19_37_a_breakdown_out_of_time_answers_what_was_counted_and_says_so() {
    let scratch = Scratch::new("s19_37_out_of_time");
    write(
        &home(&scratch)
            .join(".cache")
            .join("huggingface")
            .join("hub")
            .join("v"),
        1,
    );
    // The request's whole wait is the margin kept before its end, so the
    // walk has no time at all.
    let library = Arc::new(
        Arc::try_unwrap(library(&scratch, &[]))
            .unwrap()
            .with_wait(super::ENTRIES_MARGIN),
    );
    let (_, truncated) = Arc::clone(&library)
        .cache_entries("hf_hub".to_owned())
        .await
        .unwrap()
        .unwrap();
    assert!(truncated);
}

#[cfg(unix)]
#[tokio::test]
async fn s19_35_non_hugging_face_rows_count_hard_links_once_all_names_are_seen() {
    let scratch = Scratch::new("s19_35_hard_links_non_hf");
    let external_cache = scratch.join("uv-cache");
    let outside = scratch.join("outside");
    write(&external_cache.join("a"), 10);
    fs::create_dir_all(&outside).unwrap();
    fs::hard_link(external_cache.join("a"), outside.join("keep")).unwrap();
    let library_uv = library(&scratch, &[("UV_CACHE_DIR", external_cache.clone())]);
    let found = sizes(&library_uv, false).await;
    let uv = row(&found, "uv");
    assert_eq!(uv["size_bytes"], 0);
    assert_eq!(uv["entry_count"], 1);
    // Both names inside the row's folder: the file counts once.
    let pip_cache = scratch.join("pip-cache");
    write(&pip_cache.join("a"), 12);
    fs::hard_link(pip_cache.join("a"), pip_cache.join("b")).unwrap();
    let library_pip = library(&scratch, &[("PIP_CACHE_DIR", pip_cache)]);
    let found = sizes(&library_pip, false).await;
    let pip = row(&found, "pip");
    assert_eq!(pip["size_bytes"], 12);
    assert_eq!(pip["entry_count"], 2);
}

#[cfg(unix)]
#[tokio::test]
async fn s19_35_s19_37_hugging_face_rows_and_breakdowns_count_hard_links_once() {
    let scratch = Scratch::new("s19_35_hard_links_hf");
    let h = home(&scratch);
    let hub = h.join(".cache").join("huggingface").join("hub");
    write(&hub.join("one.bin"), 12);
    fs::hard_link(hub.join("one.bin"), hub.join("two.bin")).unwrap();
    let blobs = hub.join("models--a--b").join("blobs");
    write(&blobs.join("x"), 20);
    fs::hard_link(blobs.join("x"), blobs.join("y")).unwrap();
    let library = library(&scratch, &[]);
    let found = sizes(&library, false).await;
    assert_eq!(row(&found, "hf_hub")["size_bytes"], 12 + 20);
    let (entries, truncated) = Arc::clone(&library)
        .cache_entries("hf_hub".to_owned())
        .await
        .unwrap()
        .unwrap();
    assert!(!truncated);
    let entries: Vec<(String, u64)> = entries
        .iter()
        .map(|entry| {
            let entry = serde_json::to_value(entry).unwrap();
            (
                entry["name"].as_str().unwrap().to_owned(),
                entry["size_bytes"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        entries,
        [
            ("models--a--b".to_owned(), 20),
            ("one.bin".to_owned(), 12),
            ("two.bin".to_owned(), 0),
        ]
    );
}

#[cfg(unix)]
#[tokio::test]
async fn s19_35_system_disk_bytes_follow_the_system_root_device_on_unix() {
    use std::os::unix::fs::MetadataExt as _;
    let scratch = Scratch::new("s19_35_system_disk_unix");
    let h = home(&scratch);
    write(
        &h.join(".cache")
            .join("huggingface")
            .join("hub")
            .join("models--a--b")
            .join("blobs")
            .join("x"),
        20,
    );
    let same = library_on_system_root(&scratch, &[], h.clone());
    let found = sizes(&same, false).await;
    assert_eq!(row(&found, "hf_hub")["system_disk_bytes"], 20);
    assert_eq!(row(&found, "hf_xet")["system_disk_bytes"], 0);
    assert_eq!(row(&found, "uv")["system_disk_bytes"], Value::Null);
    let here = fs::metadata(&h).unwrap().dev();
    let different = ["/proc", "/sys", "/dev", "/"]
        .into_iter()
        .map(Path::new)
        .find(|path| fs::metadata(path).is_ok_and(|meta| meta.dev() != here));
    let Some(other) = different else {
        return;
    };
    let elsewhere = library_on_system_root(&scratch, &[], other.to_path_buf());
    assert_eq!(
        row(&sizes(&elsewhere, false).await, "hf_hub")["system_disk_bytes"],
        0
    );
}
