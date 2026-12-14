use super::KEPT_LOGS;
use super::Sink;
use crate::scratch::Scratch;
use std::fs;
use std::path::PathBuf;

fn logs_for(scratch: &Scratch) -> (PathBuf, PathBuf) {
    let logs_dir = scratch.join("home").join(".runvil").join("logs");
    let log_file = logs_dir.join("gateway.log");
    (logs_dir, log_file)
}

fn write_event(sink: &Sink, text: &str) {
    sink.write_event_for_test(text.as_bytes());
}

/// A sink whose logging has started for `places`; the problems met.
fn rotated(logs_dir: &std::path::Path, n: usize) -> PathBuf {
    logs_dir.join(format!("gateway.log.{n}"))
}

fn started(logs_dir: &std::path::Path, log_file: &std::path::Path) -> (Sink, Vec<String>) {
    let sink = Sink::before_logging();
    let problems = sink.start(logs_dir, log_file);
    (sink, problems)
}

#[test]
fn s21_1_rotation_moves_each_log_up_and_drops_the_oldest() {
    let scratch = Scratch::new("rotation");
    let (logs_dir, log_file) = logs_for(&scratch);
    fs::create_dir_all(&logs_dir).unwrap();
    fs::write(&log_file, "run 0").unwrap();
    for n in 1..=KEPT_LOGS {
        fs::write(rotated(&logs_dir, n), format!("run {n}")).unwrap();
    }
    let (sink, problems) = started(&logs_dir, &log_file);
    assert!(problems.is_empty(), "{problems:?}");
    write_event(&sink, "new line\n");
    drop(sink);
    assert_eq!(fs::read_to_string(&log_file).unwrap(), "new line\n");
    for n in 1..=KEPT_LOGS {
        assert_eq!(
            fs::read_to_string(rotated(&logs_dir, n)).unwrap(),
            format!("run {}", n - 1)
        );
    }
    assert!(!rotated(&logs_dir, KEPT_LOGS + 1).exists());
}

#[test]
fn rotation_of_a_first_run_makes_a_new_log() {
    let scratch = Scratch::new("first");
    let (logs_dir, log_file) = logs_for(&scratch);
    let (sink, problems) = started(&logs_dir, &log_file);
    assert!(problems.is_empty(), "{problems:?}");
    write_event(&sink, "hello\n");
    drop(sink);
    assert_eq!(fs::read_to_string(&log_file).unwrap(), "hello\n");
    assert!(!rotated(&logs_dir, 1).exists());
}

#[test]
fn s1_1_before_logging_starts_no_log_file_is_touched() {
    // D-105: a launch that lost the instance lock, or failed before step 3,
    // writes to standard error only.
    let scratch = Scratch::new("before");
    let (logs_dir, log_file) = logs_for(&scratch);
    fs::create_dir_all(&logs_dir).unwrap();
    fs::write(&log_file, "the running Gateway's line\n").unwrap();
    let sink = Sink::before_logging();
    write_event(&sink, "a second launch's line\n");
    drop(sink);
    assert_eq!(
        fs::read_to_string(&log_file).unwrap(),
        "the running Gateway's line\n"
    );
    assert!(!rotated(&logs_dir, 1).exists());
    let fresh = Scratch::new("before-fresh");
    let (fresh_logs_dir, _) = logs_for(&fresh);
    write_event(&Sink::before_logging(), "line\n");
    assert!(!fresh_logs_dir.exists());
}

#[test]
fn s1_1_s21_1_a_launch_that_starts_logging_late_rotates_and_shares_the_sink() {
    // A launch that waited and then took the lock starts logging then; the
    // subscriber's clone of the sink writes to the new file.
    let scratch = Scratch::new("late");
    let (logs_dir, log_file) = logs_for(&scratch);
    fs::create_dir_all(&logs_dir).unwrap();
    fs::write(&log_file, "previous run\n").unwrap();
    let sink = Sink::before_logging();
    let writer = sink.clone();
    write_event(&writer, "waiting\n");
    assert!(sink.start(&logs_dir, &log_file).is_empty());
    assert!(
        sink.start(&logs_dir, &log_file).is_empty(),
        "started once only"
    );
    write_event(&writer, "serving\n");
    drop((sink, writer));
    assert_eq!(fs::read_to_string(&log_file).unwrap(), "serving\n");
    assert_eq!(
        fs::read_to_string(rotated(&logs_dir, 1)).unwrap(),
        "previous run\n"
    );
    assert!(!rotated(&logs_dir, 2).exists());
}

#[test]
fn s3_15_every_line_is_masked_with_the_secrets_known_by_then() {
    let scratch = Scratch::new("mask");
    let (logs_dir, log_file) = logs_for(&scratch);
    let (sink, _) = started(&logs_dir, &log_file);
    let key = "f".repeat(64);
    write_event(&sink, &format!("before {key}\n"));
    sink.secrets().hide(&key);
    write_event(&sink, &format!("one {key}\ntwo Bearer abc\r\n"));
    drop(sink);
    assert_eq!(
        fs::read_to_string(&log_file).unwrap(),
        format!("before {key}\none <redacted>\ntwo Bearer <redacted>\n")
    );
}

#[test]
fn an_unreadable_rust_log_falls_back_to_info_with_a_warning() {
    let sink = Sink::before_logging();
    let text = |value: &str| Some(std::ffi::OsString::from(value));
    assert!(sink.subscriber(text("debug").as_deref()).1.is_none());
    assert!(
        sink.subscriber(text("gateway=trace,info").as_deref())
            .1
            .is_none()
    );
    assert!(sink.subscriber(None).1.is_none());
    let (_, warning) = sink.subscriber(text("=nonsense==").as_deref());
    let warning = warning.unwrap();
    assert!(warning.contains("RUST_LOG"), "{warning}");
    // It may come from `.env`, whose values are never shown (S-2.12).
    assert!(!warning.contains("nonsense"), "{warning}");
}

/// A value that is not text (not valid Unicode).
pub(crate) fn not_text() -> std::ffi::OsString {
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStringExt as _;
        std::ffi::OsString::from_wide(&[0x0064, 0xD800])
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::ffi::OsStringExt as _;
        std::ffi::OsString::from_vec(vec![b'd', 0xFF])
    }
}

#[test]
fn e1_23_c12_5_s2_12_a_rust_log_that_is_not_text_decides_and_is_never_quoted() {
    let sink = Sink::before_logging();
    let bad = not_text();
    let (_, warning) = sink.subscriber(Some(bad.as_os_str()));
    let warning = warning.unwrap();
    assert!(warning.contains("RUST_LOG could not be read"), "{warning}");
    assert!(sink.level().by_environment());
    // Present at all, even empty, it decides.
    let sink = Sink::before_logging();
    let _ = sink.subscriber(Some(std::ffi::OsStr::new("")));
    assert!(sink.level().by_environment());
    assert!(super::set_by_environment(Some(bad.as_os_str())));
    assert!(super::set_by_environment(Some(std::ffi::OsStr::new(""))));
    assert!(!super::set_by_environment(None));
}

#[cfg(windows)]
#[test]
fn a_log_that_cannot_be_moved_aside_is_added_to_not_wiped() {
    use std::os::windows::fs::OpenOptionsExt as _;
    // FILE_SHARE_READ | FILE_SHARE_WRITE, without FILE_SHARE_DELETE: the
    // file cannot be renamed while this handle is open.
    const SHARE_READ_WRITE: u32 = 0x1 | 0x2;
    let scratch = Scratch::new("held-log");
    let (logs_dir, log_file) = logs_for(&scratch);
    fs::create_dir_all(&logs_dir).unwrap();
    fs::write(&log_file, "previous run\n").unwrap();
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_READ_WRITE)
        .open(&log_file)
        .unwrap();
    let (sink, problems) = started(&logs_dir, &log_file);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("cannot rotate")),
        "{problems:?}"
    );
    write_event(&sink, "this run\n");
    drop(sink);
    drop(held);
    assert_eq!(
        fs::read_to_string(&log_file).unwrap(),
        "previous run\nthis run\n"
    );
    assert!(!rotated(&logs_dir, 1).exists());
}

#[test]
fn e1_23_the_level_changes_while_running_unless_rust_log_decides() {
    let scratch = Scratch::new("level");
    let (logs_dir, log_file) = logs_for(&scratch);
    let (sink, _) = started(&logs_dir, &log_file);
    let (subscriber, _) = sink.subscriber(None);
    let level = sink.level();
    tracing::subscriber::with_default(subscriber, || {
        tracing::debug!("first debug line");
        level.set(tracing::level_filters::LevelFilter::DEBUG);
        tracing::debug!("second debug line");
        level.set(tracing::level_filters::LevelFilter::ERROR);
        tracing::info!("an info line");
        tracing::error!("an error line");
    });
    let written = fs::read_to_string(&log_file).unwrap();
    assert!(!written.contains("first debug line"), "{written}");
    assert!(written.contains("second debug line"), "{written}");
    assert!(!written.contains("an info line"), "{written}");
    assert!(written.contains("an error line"), "{written}");
    assert!(!level.by_environment());
}

#[test]
fn e1_23_c12_5_rust_log_decides_and_the_setting_changes_nothing() {
    let scratch = Scratch::new("level-env");
    let (logs_dir, log_file) = logs_for(&scratch);
    let (sink, _) = started(&logs_dir, &log_file);
    let (subscriber, _) = sink.subscriber(Some(std::ffi::OsStr::new("info")));
    let level = sink.level();
    assert!(level.by_environment());
    tracing::subscriber::with_default(subscriber, || {
        level.set(tracing::level_filters::LevelFilter::DEBUG);
        tracing::debug!("a debug line");
        level.set(tracing::level_filters::LevelFilter::ERROR);
        tracing::info!("an info line");
    });
    let written = fs::read_to_string(&log_file).unwrap();
    assert!(!written.contains("a debug line"), "{written}");
    assert!(written.contains("an info line"), "{written}");
}
