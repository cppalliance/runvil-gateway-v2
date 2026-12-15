//! S-21.3 to S-21.5: which logs are listed, their ids and the default.

use super::Family;
use super::Logs;
use crate::log::Secrets;
use crate::scratch::Scratch;
use sha2::Digest as _;
use sha2::Sha256;
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::SystemTime;
/// Logs in `dir`, the model servers writing `writing`.
pub(crate) fn logs(dir: PathBuf, writing: Vec<PathBuf>) -> Logs {
    Logs::new(dir, Secrets::default(), Arc::new(move || writing.clone()))
}

/// Writes `text` to `name` in `dir`, changed `age` seconds ago.
pub(crate) fn write_aged(dir: &std::path::Path, name: &str, text: &str, age: u64) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, text).unwrap();
    let file = fs::File::options().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(age))
        .unwrap();
    path
}

fn expected_id(family: &str, path: &std::path::Path) -> String {
    let digest = Sha256::digest(path.display().to_string().as_bytes());
    let hex = digest[..8]
        .iter()
        .fold(String::new(), |hex, b| hex + &format!("{b:02x}"));
    format!("{family}:{hex}")
}

#[test]
fn s21_3_ten_newest_regular_files_ids_from_sha256() {
    let scratch = Scratch::new("s21_3_ten_newest");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    for n in 0..12 {
        write_aged(
            &dir,
            &format!("llama-m{n}-80{n:02}.log"),
            "x\n",
            100 + n * 10,
        );
    }
    write_aged(&dir, "other.log", "not a model server log\n", 1);
    write_aged(&dir, "llama-notes.txt", "not a log\n", 1);
    let listed = logs(dir.clone(), Vec::new()).list();
    let labels: Vec<&str> = listed
        .sources
        .iter()
        .map(|one| one.label.as_str())
        .collect();
    let wanted: Vec<String> = (0..10)
        .map(|n| format!("llama-m{n}-80{n:02}.log"))
        .collect();
    assert_eq!(labels, wanted);
    for one in &listed.sources {
        assert_eq!(one.family, Family::LlamaServer);
        let path = dir.join(&one.label);
        assert_eq!(one.path, path.display().to_string());
        assert_eq!(one.id, expected_id("llama-server", &path));
        assert_eq!(one.size_bytes, 2);
        assert!(!one.is_current);
        assert!(one.modified_at > 1_700_000_000);
    }
    assert_eq!(listed.log_dir, dir.display().to_string());
}

#[test]
fn s21_3_links_skipped() {
    let scratch = Scratch::new("s21_3_links_skipped");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    let real = write_aged(scratch.path(), "outside.txt", "secret file\n", 5);
    write_aged(&dir, "llama-real-1.log", "x\n", 5);
    // A folder named like a log is not a regular file.
    fs::create_dir(dir.join("llama-folder-2.log")).unwrap();
    // A symbolic link, where Windows lets this account make one.
    #[cfg(windows)]
    let linked = std::os::windows::fs::symlink_file(&real, dir.join("llama-link-3.log")).is_ok();
    #[cfg(not(windows))]
    let linked = std::os::unix::fs::symlink(&real, dir.join("llama-link-3.log")).is_ok();
    let listed = logs(dir.clone(), Vec::new()).list();
    let labels: Vec<&str> = listed
        .sources
        .iter()
        .map(|one| one.label.as_str())
        .collect();
    assert_eq!(labels, ["llama-real-1.log"], "link made: {linked}");
}

#[test]
fn s21_4_gateway_log_and_copies_after_model_logs() {
    let scratch = Scratch::new("s21_4_gateway_log");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    // The Gateway's own logs are newer than the model server log, yet
    // listed after it, newest run first.
    write_aged(&dir, "llama-m-1.log", "x\n", 500);
    write_aged(&dir, "gateway.log.2", "two\n", 30);
    write_aged(&dir, "gateway.log.1", "one\n", 20);
    write_aged(&dir, "gateway.log", "now\n", 10);
    write_aged(&dir, "gateway.log.9", "not kept\n", 10);
    let listed = logs(dir.clone(), Vec::new()).list();
    let found: Vec<(&str, Family, bool)> = listed
        .sources
        .iter()
        .map(|one| (one.label.as_str(), one.family, one.is_current))
        .collect();
    assert_eq!(
        found,
        [
            ("llama-m-1.log", Family::LlamaServer, false),
            ("gateway.log", Family::Gateway, true),
            ("gateway.log.1", Family::Gateway, false),
            ("gateway.log.2", Family::Gateway, false),
        ]
    );
    assert_eq!(
        listed.sources[1].id,
        expected_id("gateway", &dir.join("gateway.log"))
    );
}

#[test]
fn s21_5_default_running_then_newest_then_gateway_log() {
    let scratch = Scratch::new("s21_5_default");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    // No logs at all, and no folder.
    let none = logs(scratch.path().join("missing"), Vec::new()).list();
    assert!(none.sources.is_empty());
    assert_eq!(none.default_source_id, None);
    write_aged(&dir, "gateway.log", "now\n", 1);
    let only_gateway = logs(dir.clone(), Vec::new()).list();
    assert_eq!(
        only_gateway.default_source_id.as_deref(),
        Some(only_gateway.sources[0].id.as_str())
    );
    let old = write_aged(&dir, "llama-old-1.log", "x\n", 300);
    write_aged(&dir, "llama-new-2.log", "x\n", 100);
    let newest = logs(dir.clone(), Vec::new()).list();
    assert_eq!(newest.sources[0].label, "llama-new-2.log");
    assert_eq!(
        newest.default_source_id.as_deref(),
        Some(newest.sources[0].id.as_str())
    );
    // A running model server's log comes first, even when older.
    let running = logs(dir.clone(), vec![old.clone()]).list();
    let old_source = running
        .sources
        .iter()
        .find(|one| one.label == "llama-old-1.log")
        .unwrap();
    assert!(old_source.is_current);
    assert_eq!(
        running.default_source_id.as_deref(),
        Some(old_source.id.as_str())
    );
}

#[tokio::test]
async fn blocking_task_panic_is_reported_distinctly_from_timeout() {
    use crate::PlatformError;

    let scratch = Scratch::new("logs_panic_distinct");
    let panicking = Arc::new(Logs::new(
        scratch.path().to_path_buf(),
        Secrets::default(),
        Arc::new(|| panic!("simulated worker panic")),
    ));
    assert!(matches!(
        panicking.list_within().await,
        Err(PlatformError::LogTaskPanicked)
    ));
    assert!(matches!(
        panicking.read_within(None, None, 10).await,
        Err(PlatformError::LogTaskPanicked)
    ));
    assert!(matches!(
        panicking.export_within().await,
        Err(PlatformError::LogTaskPanicked)
    ));
    // The RAII export guard drops on unwind, so a second attempt is not stuck in `LogExportBusy`.
    assert!(matches!(
        panicking.export_within().await,
        Err(PlatformError::LogTaskPanicked)
    ));
}
