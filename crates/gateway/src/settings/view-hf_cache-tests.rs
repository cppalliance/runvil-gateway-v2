use super::HfCachePlaces as Places;
use super::text;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// An environment holding only `set`.
fn env(set: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let set: Vec<(String, String)> = set
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name: &str| {
        set.iter()
            .find(|(known, _)| known == name)
            .map(|(_, value)| value.clone())
    }
}

fn no_system(_: &str) -> Option<std::ffi::OsString> {
    None
}

#[test]
fn s2_17_the_hf_cache_report_places_and_set_by() {
    let home = Path::new("/home/me");
    // Named in the file: no variable decides, even when one is set.
    let places = Places::at_start(
        Path::new("/data/HUB"),
        home,
        true,
        &env(&[("HF_HOME", "/h")]),
    );
    assert_eq!(places.home_dir, PathBuf::from("/data"));
    assert_eq!(places.xet_dir, PathBuf::from("/data").join("xet"));
    assert_eq!(places.set_by, None);
    // HF_HUB_CACHE decides; its folder is not named hub.
    let places = Places::at_start(
        Path::new("/cache"),
        home,
        false,
        &env(&[("HF_HUB_CACHE", "/cache"), ("HF_HOME", "")]),
    );
    assert_eq!(places.home_dir, PathBuf::from("/cache"));
    assert_eq!(
        places.xet_dir,
        home.join(".cache").join("huggingface").join("xet")
    );
    assert_eq!(places.set_by, Some("HF_HUB_CACHE"));
    let places = Places::at_start(
        Path::new("/cache"),
        home,
        false,
        &env(&[("HF_HUB_CACHE", "/cache"), ("HF_HOME", "/h")]),
    );
    assert_eq!(places.xet_dir, PathBuf::from("/h").join("xet"));
    // HF_HOME decides; HF_XET_CACHE wins for the Xet cache.
    let places = Places::at_start(
        &PathBuf::from("/h").join("hub"),
        home,
        false,
        &env(&[("HF_HOME", "/h"), ("HF_XET_CACHE", "/x")]),
    );
    assert_eq!(places.home_dir, PathBuf::from("/h"));
    assert_eq!(places.xet_dir, PathBuf::from("/x"));
    assert_eq!(places.set_by, Some("HF_HOME"));
    // The default.
    let hub = home.join(".cache").join("huggingface").join("hub");
    let places = Places::at_start(&hub, home, false, &env(&[]));
    assert_eq!(places.home_dir, home.join(".cache").join("huggingface"));
    assert_eq!(places.set_by, None);
}

#[test]
fn s2_17_exists_writable_and_free_bytes_are_read_each_time() {
    let scratch = Scratch::new("view-hf-cache-report");
    let hub = scratch.join("hf").join("hub");
    let places = Places::at_start(&hub, &scratch.join("home"), true, &env(&[]));
    let report = places.report(&no_system);
    assert_eq!(report.hub_dir, text(&hub));
    assert!(!report.exists);
    assert!(!report.writable);
    assert_eq!(report.free_bytes, None);
    fs::create_dir_all(&hub).unwrap();
    let report = places.report(&no_system);
    assert!(report.exists);
    assert!(report.writable);
    #[cfg(any(windows, target_os = "linux"))]
    assert!(report.free_bytes.is_some());
    // Nothing was made in it.
    assert_eq!(fs::read_dir(&hub).unwrap().count(), 0);
}

#[test]
fn s2_17_a_cache_on_another_computer_is_never_looked_at() {
    let places = Places::at_start(
        Path::new(r"\\server\share\hub"),
        Path::new("/home/me"),
        true,
        &env(&[]),
    );
    let report = places.report(&no_system);
    assert!(!report.exists);
    assert_eq!(report.free_bytes, None);
}
