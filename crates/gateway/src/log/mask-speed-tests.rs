//! Hiding keys stays quick on long lines (S-21.8, S-21.10): a 1 MiB line,
//! lines built to make a rule look far ahead again and again, and an 8 MiB
//! log exported. The bounds are for test builds, which run many times
//! slower than the release build.

use super::mask;
use std::time::Duration;
use std::time::Instant;
/// How long hiding keys in one 1 MiB line may take in a test build.
const LINE_LIMIT: Duration = Duration::from_secs(5);

/// `piece` repeated to at least 1 MiB.
fn mib_of(piece: &str) -> String {
    piece.repeat((1024 * 1024) / piece.len() + 1)
}

/// Hides keys in `line` with a secret, checking the time.
fn quick(name: &str, line: &str) {
    let secrets = ["Qz7plainkeyNoShape".to_owned()];
    let started = Instant::now();
    let masked = mask(line, &secrets);
    let took = started.elapsed();
    assert!(took < LINE_LIMIT, "{name}: {took:?}");
    assert!(!masked.is_empty(), "{name}");
}

#[test]
fn s21_8_hiding_keys_in_a_1_mib_line_is_quick() {
    quick("plain words", &mib_of("load_tensors: layer 12 on GPU 0 "));
    quick("one long word", &"a".repeat(1024 * 1024));
    quick("key characters", &"a-b_c".repeat(1024 * 1024 / 5));
}

#[test]
fn s21_8_hiding_keys_in_lines_made_to_look_ahead_is_quick() {
    for (name, piece) in [
        ("web token starts", "eyJ"),
        ("web token first parts", "eyJab."),
        ("key prefixes", "hf_sk-ghp_"),
        ("short keys", "hf_abc "),
        ("quotes", "\"token"),
        ("quoted names", "\"token\":"),
        ("open quotes", "token=\"a\" "),
        ("addresses", "://user:"),
        ("bearer", "Bearer "),
        ("options", "--token "),
        ("names", "token: "),
        ("escaped quotes", "\\\"password\\\": \\\"x"),
        ("the secret's start", "Qz7plain"),
    ] {
        quick(name, &mib_of(piece));
    }
}

#[test]
fn s21_10_exporting_an_8_mib_log_is_quick() {
    use crate::log::sources::Limits;
    use crate::log::sources::build;
    use crate::log::sources::tests::logs;
    use crate::log::tests::Scratch;
    let scratch = Scratch::new("s21_10_8_mib_quick");
    let dir = scratch.path().join("logs");
    std::fs::create_dir(&dir).unwrap();
    let line = "srv  log_server_r: request: POST /v1/chat/completions 127.0.0.1 200 eyJ hf_x\n";
    std::fs::write(
        dir.join("llama-m-1.log"),
        line.repeat(8 * 1024 * 1024 / line.len() + 1),
    )
    .unwrap();
    let sources = logs(dir, Vec::new()).list().sources;
    let started = Instant::now();
    let zip = build(&sources, &Limits::SPEC, &["Qz7plainkeyNoShape".to_owned()]).unwrap();
    let took = started.elapsed();
    assert!(took < Duration::from_secs(60), "{took:?}");
    assert!(!zip.is_empty());
}
