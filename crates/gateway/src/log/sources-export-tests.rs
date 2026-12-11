//! S-21.10: the export's members, its sizes and its warnings.

use super::Limits;
use super::Source;
use super::WARNINGS;
use super::build;
use super::tests::logs;
use crate::log::tests::Scratch;
use std::fs;
use std::io::Read as _;
use std::path::Path;
/// The members of `zip`, by name, with their text, in name order.
fn members(zip: Vec<u8>) -> Vec<(String, String)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip)).unwrap();
    let mut found = Vec::new();
    for at in 0..archive.len() {
        let mut member = archive.by_index(at).unwrap();
        let mut text = String::new();
        member.read_to_string(&mut text).unwrap();
        found.push((member.name().unwrap().to_string(), text));
    }
    found.sort();
    found
}

/// The sources listed in `dir`.
fn listed(dir: &Path) -> Vec<Source> {
    logs(dir.to_path_buf(), Vec::new()).list().sources
}

#[test]
fn s21_10_one_member_per_log_with_family_folder() {
    let scratch = Scratch::new("s21_10_members");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    let key = "the-gateway-key-xyz";
    fs::write(
        dir.join("llama-m-8001.log"),
        format!("# llama-server --api-key {key}\n\u{1b}[32mgreen\u{1b}[0m {key}\nhalf a li"),
    )
    .unwrap();
    fs::write(dir.join("gateway.log"), "now\n").unwrap();
    fs::write(dir.join("gateway.log.1"), "before\n").unwrap();
    fs::write(dir.join("llama-empty-8002.log"), "").unwrap();
    let zip = build(&listed(&dir), &Limits::SPEC, &[key.to_owned()]).unwrap();
    assert_eq!(
        members(zip),
        [
            ("gateway/gateway.log".to_owned(), "now\n".to_owned()),
            ("gateway/gateway.log.1".to_owned(), "before\n".to_owned()),
            (
                "llama-server/llama-empty-8002.log".to_owned(),
                String::new()
            ),
            (
                "llama-server/llama-m-8001.log".to_owned(),
                "# llama-server --api-key <redacted>\ngreen <redacted>\n".to_owned()
            ),
        ]
    );
}

#[test]
fn s21_10_8_mib_per_log_32_mib_total_skipped_line() {
    assert_eq!(Limits::SPEC.per_log, 8 * 1024 * 1024);
    assert_eq!(Limits::SPEC.total, 32 * 1024 * 1024);
    let scratch = Scratch::new("s21_10_sizes");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    // Ten lines of ten bytes each in every log.
    let text = (0..10).fold(String::new(), |text, n| text + &format!("line {n:04}\n"));
    for name in ["gateway.log", "gateway.log.1", "gateway.log.2"] {
        fs::write(dir.join(name), &text).unwrap();
    }
    let limits = Limits {
        per_log: 35,
        total: 75,
        ..Limits::SPEC
    };
    let found = members(build(&listed(&dir), &limits, &[]).unwrap());
    let by_name = |name: &str| {
        found
            .iter()
            .find(|(member, _)| member == name)
            .map(|(_, text)| text.clone())
    };
    // The last 35 bytes, from a line boundary: the last 3 lines.
    assert_eq!(
        by_name("gateway/gateway.log").unwrap(),
        "[skipped the first 70 bytes of this log]\nline 0007\nline 0008\nline 0009\n"
    );
    assert_eq!(
        by_name("gateway/gateway.log.1").unwrap(),
        "[skipped the first 70 bytes of this log]\nline 0007\nline 0008\nline 0009\n"
    );
    // 60 of the 75 bytes are used: 15 left, so one line.
    assert_eq!(
        by_name("gateway/gateway.log.2").unwrap(),
        "[skipped the first 90 bytes of this log]\nline 0009\n"
    );
    let more = Limits {
        per_log: 40,
        total: 80,
        ..Limits::SPEC
    };
    let found = members(build(&listed(&dir), &more, &[]).unwrap());
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [WARNINGS, "gateway/gateway.log", "gateway/gateway.log.1"]
    );
    assert!(
        found[0].1.contains("gateway/gateway.log.2"),
        "{}",
        found[0].1
    );
}

#[test]
fn s21_10_warnings_name_members_only() {
    let scratch = Scratch::new("s21_10_warnings");
    let dir = scratch.path().join("logs");
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("gateway.log"), "now\n").unwrap();
    fs::write(dir.join("llama-gone-1.log"), "x\n").unwrap();
    let sources = listed(&dir);
    // Gone between the list and the export: it cannot be read.
    fs::remove_file(dir.join("llama-gone-1.log")).unwrap();
    let found = members(build(&sources, &Limits::SPEC, &[]).unwrap());
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, [WARNINGS, "gateway/gateway.log"]);
    let warnings = &found[0].1;
    assert!(
        warnings.contains("llama-server/llama-gone-1.log"),
        "{warnings}"
    );
    let folder = dir.display().to_string();
    assert!(!warnings.contains(&folder), "{warnings}");
    assert!(!warnings.contains("os error"), "{warnings}");
}
