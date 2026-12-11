//! S-21.6 to S-21.9, S-21.28: reading and following one log.

use super::Family;
use super::LogRead;
use super::NONE_WRITTEN;
use super::Source;
use super::Status;
use super::id;
use super::read;
use crate::log::cursor::Cursor;
use crate::log::cursor::Reset;
use crate::log::tests::Scratch;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::Path;
const TAG: u64 = 0x1234;

/// The source of the file at `path`.
fn source_of(path: &Path) -> Source {
    let full = path.display().to_string();
    Source {
        id: id(Family::LlamaServer, &full),
        family: Family::LlamaServer,
        label: path.file_name().unwrap().to_string_lossy().into_owned(),
        path: full,
        size_bytes: 0,
        modified_at: 0,
        is_current: false,
    }
}

fn append(path: &Path, text: &[u8]) {
    let mut file = OpenOptions::new().append(true).open(path).unwrap();
    file.write_all(text).unwrap();
}

fn first(path: &Path, wanted: usize) -> LogRead {
    read(&source_of(path), (None, wanted), TAG, &[])
}

fn follow(path: &Path, cursor: &LogRead, wanted: usize) -> LogRead {
    read(
        &source_of(path),
        (cursor.cursor.as_deref(), wanted),
        TAG,
        &[],
    )
}

#[test]
fn s21_6_last_lines_within_1_mib() {
    let scratch = Scratch::new("s21_6_last_lines");
    let path = scratch.path().join("llama-m-1.log");
    let text = (0..5).fold(String::new(), |text, n| text + &format!("line {n}\r\n"));
    fs::write(&path, &text).unwrap();
    let all = first(&path, 1000);
    assert_eq!(all.status, Status::Ok);
    assert_eq!(
        all.lines,
        ["line 0", "line 1", "line 2", "line 3", "line 4"]
    );
    assert!(all.reset);
    assert_eq!(all.reset_reason, Some(Reset::Initial));
    assert!(!all.truncated_head);
    assert_eq!(all.size_bytes, text.len() as u64);
    assert_eq!(all.source_id, Some(source_of(&path).id));
    assert_eq!(all.path, Some(path.display().to_string()));
    assert!(all.cursor.as_deref().unwrap().starts_with("c1."));
    let last_two = first(&path, 2);
    assert_eq!(last_two.lines, ["line 3", "line 4"]);
    assert!(last_two.truncated_head);
    // A file over 1 MiB: only whole lines from within its last 1 MiB.
    let big = scratch.path().join("llama-big-2.log");
    let line = format!("{}\n", "b".repeat(999));
    let mut bytes = "first line\n".to_owned();
    while bytes.len() < 1024 * 1024 + 5000 {
        bytes.push_str(&line);
    }
    bytes.push_str("the end\n");
    fs::write(&big, &bytes).unwrap();
    let tail = first(&big, 2000);
    assert!(tail.truncated_head);
    assert_ne!(tail.lines[0], "first line");
    assert!(
        tail.lines[..tail.lines.len() - 1]
            .iter()
            .all(|one| one.len() == 999)
    );
    assert_eq!(tail.lines.last().unwrap(), "the end");
    let shown: usize = tail.lines.iter().map(|one| one.len() + 1).sum();
    assert!(shown <= 1024 * 1024);
}

#[test]
fn s21_7_follow_returns_only_new_lines() {
    let scratch = Scratch::new("s21_7_follow");
    let path = scratch.path().join("llama-m-1.log");
    fs::write(&path, "one\ntwo\n").unwrap();
    let start = first(&path, 1000);
    let nothing = follow(&path, &start, 1000);
    assert!(nothing.lines.is_empty());
    assert!(!nothing.reset);
    assert_eq!(nothing.reset_reason, None);
    assert_eq!(nothing.cursor, start.cursor);
    append(&path, b"three\nfour\n");
    let more = follow(&path, &start, 1000);
    assert_eq!(more.lines, ["three", "four"]);
    assert!(!more.reset);
    assert_eq!(more.dropped_bytes, 0);
    assert!(!more.more_pending);
    // At most `lines` lines, the rest pending.
    append(&path, b"5\n6\n7\n");
    let two = follow(&path, &more, 2);
    assert_eq!(two.lines, ["5", "6"]);
    assert!(two.more_pending);
    let rest = follow(&path, &two, 2);
    assert_eq!(rest.lines, ["7"]);
    assert!(!rest.more_pending);
}

#[test]
fn s21_7_cursor_stale_rotated_truncated() {
    let scratch = Scratch::new("s21_7_cursor_resets");
    let path = scratch.path().join("llama-m-1.log");
    fs::write(&path, "one\ntwo\nthree\n").unwrap();
    let start = first(&path, 1000);
    let source = source_of(&path);
    // Not a cursor at all, and one another run made.
    for sent in ["nonsense", "c1.zz"] {
        let stale = read(&source, (Some(sent), 1000), TAG, &[]);
        assert_eq!(stale.reset_reason, Some(Reset::CursorStale), "{sent}");
        assert_eq!(stale.lines, ["one", "two", "three"]);
    }
    let other_run = read(&source, (start.cursor.as_deref(), 1000), TAG + 1, &[]);
    assert_eq!(other_run.reset_reason, Some(Reset::CursorStale));
    assert!(other_run.reset);
    // Made for another file.
    let mut moved = Cursor::parse(start.cursor.as_deref().unwrap()).unwrap();
    moved.source = "llama-server:0000000000000000".to_owned();
    let rotated = read(&source, (Some(&moved.text()), 1000), TAG, &[]);
    assert_eq!(rotated.reset_reason, Some(Reset::Rotated));
    let mut recreated = Cursor::parse(start.cursor.as_deref().unwrap()).unwrap();
    recreated.created += 1;
    let rotated = read(&source, (Some(&recreated.text()), 1000), TAG, &[]);
    assert_eq!(rotated.reset_reason, Some(Reset::Rotated));
    // The file was cut shorter than the cursor's place.
    fs::write(&path, "new\n").unwrap();
    let truncated = follow(&path, &start, 1000);
    assert_eq!(truncated.reset_reason, Some(Reset::Truncated));
    assert_eq!(truncated.lines, ["new"]);
}

#[test]
fn s21_7_512_kib_dropped_bytes_more_pending() {
    let scratch = Scratch::new("s21_7_512_kib");
    let path = scratch.path().join("llama-m-1.log");
    fs::write(&path, "start\n").unwrap();
    let start = first(&path, 1000);
    let line = format!("{}\n", "d".repeat(1023));
    let mut added = String::new();
    while added.len() < 600 * 1024 {
        added.push_str(&line);
    }
    added.push_str("last\n");
    append(&path, added.as_bytes());
    let followed = follow(&path, &start, 2000);
    assert!(!followed.reset);
    assert!(followed.dropped_bytes > 0);
    let kept: u64 = followed.lines.iter().map(|one| one.len() as u64 + 1).sum();
    assert_eq!(followed.dropped_bytes + kept, added.len() as u64);
    assert!(kept <= 512 * 1024);
    assert_eq!(followed.dropped_bytes % 1024, 0, "skipped whole lines only");
    assert_eq!(followed.lines.last().unwrap(), "last");
}

#[test]
fn s21_8_half_line_held_back() {
    let scratch = Scratch::new("s21_8_half_line");
    let path = scratch.path().join("llama-m-1.log");
    fs::write(&path, "whole\nhal").unwrap();
    let start = first(&path, 1000);
    assert_eq!(start.lines, ["whole"]);
    append(&path, b"f done\n");
    let rest = follow(&path, &start, 1000);
    assert_eq!(rest.lines, ["half done"]);
}

#[test]
fn s21_8_long_line_split_colour_codes_removed_keys_hidden() {
    let scratch = Scratch::new("s21_8_long_line");
    let path = scratch.path().join("llama-m-1.log");
    let long = "é".repeat(20_000);
    let text = format!(
        "\u{1b}[31mred\u{1b}[0m and \u{1b}]0;title\u{7}plain\n--api-key sk-abcdefghijklmnopqrstuvwxyz hf_token=abc\n{long}\n"
    );
    fs::write(&path, text).unwrap();
    let read = first(&path, 1000);
    assert_eq!(read.lines[0], "red and plain");
    assert_eq!(read.lines[1], "--api-key <redacted> hf_token=<redacted>");
    let pieces = &read.lines[2..];
    assert_eq!(pieces.len(), 2);
    assert!(pieces.iter().all(|one| one.len() <= 32 * 1024));
    assert_eq!(pieces.concat(), long);
}

#[test]
fn s21_9_empty_unreadable_unknown_source() {
    let scratch = Scratch::new("s21_9_empty_unreadable");
    let none = LogRead::none_written();
    assert_eq!(none.status, Status::Empty);
    assert_eq!(none.reason.as_deref(), Some(NONE_WRITTEN));
    assert!(none.lines.is_empty());
    let empty = scratch.path().join("llama-empty-1.log");
    fs::write(&empty, "").unwrap();
    let read_empty = first(&empty, 1000);
    assert_eq!(read_empty.status, Status::Empty);
    assert!(read_empty.lines.is_empty());
    // A file that is gone by the time it is read (or held by another
    // program) cannot be read: the reason has keys hidden.
    let secret = "the-gateway-key-123";
    let gone = scratch.path().join(format!("llama-{secret}-2.log"));
    let unreadable = read(&source_of(&gone), (None, 1000), TAG, &[secret.to_owned()]);
    assert_eq!(unreadable.status, Status::Unreadable);
    let reason = unreadable.reason.unwrap();
    assert!(!reason.contains(secret), "{reason}");
    assert!(unreadable.lines.is_empty());
}

#[test]
fn s21_28_own_key_hidden_in_route_lines() {
    let scratch = Scratch::new("s21_28_own_key");
    let path = scratch.path().join("llama-m-1.log");
    let key = "Qz7plainkeyNoShape";
    fs::write(&path, format!("url http://x/?k={key}&y word{key}word\n")).unwrap();
    let read = read(&source_of(&path), (None, 1000), TAG, &[key.to_owned()]);
    assert_eq!(
        read.lines,
        ["url http://x/?k=<redacted>&y word<redacted>word"]
    );
}

#[test]
fn s21_7_a_cursor_inside_a_line_skips_to_the_next_line_start() {
    let scratch = Scratch::new("s21_7_cursor_inside_a_line");
    let path = scratch.path().join("llama-m-1.log");
    fs::write(&path, "abc secret-tail\nnext\n").unwrap();
    let start = first(&path, 1000);
    let mut inside = Cursor::parse(start.cursor.as_deref().unwrap()).unwrap();
    inside.place = 4;
    let read = read(&source_of(&path), (Some(&inside.text()), 1000), TAG, &[]);
    assert!(!read.reset);
    assert_eq!(read.lines, ["next"]);
    assert_eq!(read.dropped_bytes, 12);
    // Inside the last whole line: its rest is skipped.
    inside.place = 18;
    let rest = read_with(&path, &inside.text());
    assert!(rest.lines.is_empty());
    assert_eq!(rest.dropped_bytes, 3);
    // Inside a line still being written: nothing, and the cursor stays
    // until the next line starts; then that line's rest is skipped.
    append(&path, b"half");
    inside.place = 22;
    let waiting = read_with(&path, &inside.text());
    assert!(waiting.lines.is_empty());
    assert_eq!(waiting.dropped_bytes, 0);
    assert_eq!(waiting.cursor, Some(inside.text()));
    append(&path, b" done\nmore\n");
    let after = read_with(&path, waiting.cursor.as_deref().unwrap());
    assert_eq!(after.lines, ["more"]);
}

#[test]
fn s21_6_no_line_break_in_the_last_1_mib_never_returns_a_line_s_tail() {
    let scratch = Scratch::new("s21_6_no_line_break");
    let path = scratch.path().join("llama-m-1.log");
    let mut text = b"start\n".to_vec();
    text.extend(std::iter::repeat_n(b'x', 1024 * 1024 + 4096));
    fs::write(&path, &text).unwrap();
    let start = first(&path, 1000);
    assert!(start.lines.is_empty());
    assert!(start.truncated_head);
    append(&path, b"x-tail\nnext\n");
    let followed = follow(&path, &start, 1000);
    assert!(!followed.reset);
    assert_eq!(followed.lines, ["next"]);
}

/// A read of `path` with the cursor `sent`.
fn read_with(path: &Path, sent: &str) -> LogRead {
    read(&source_of(path), (Some(sent), 1000), TAG, &[])
}
