use super::OWNER_FILE;
use super::remove_with;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// A folder `name` in `runtime` with a file in it and, when given, an owner
/// file holding `owner`.
fn folder(runtime: &Path, name: &str, owner: Option<&str>) -> PathBuf {
    let folder = runtime.join(name);
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("llama-server.exe"), b"program").unwrap();
    if let Some(owner) = owner {
        fs::write(folder.join(OWNER_FILE), owner).unwrap();
    }
    folder
}

#[test]
fn s1_16_leftover_copy_removed_only_when_owner_gone() {
    let scratch = Scratch::new("fallback-leftovers");
    let runtime = scratch.join("runtime");
    let gone = folder(&runtime, "llama-cpu-0123456789abcdef", Some("41\n"));
    let upper = folder(&runtime, "llama-cpu-ABCDEF0123456789", Some("43"));
    let running = folder(&runtime, "llama-cpu-fedcba9876543210", Some("42"));
    let without = folder(&runtime, "llama-cpu-00000000000000aa", None);
    let unreadable = folder(&runtime, "llama-cpu-00000000000000bb", Some("not a pid"));
    let short = folder(&runtime, "llama-cpu-0123", Some("41"));
    let long = folder(&runtime, "llama-cpu-0123456789abcdef0", Some("41"));
    let not_hex = folder(&runtime, "llama-cpu-0123456789abcdeg", Some("41"));
    let other = folder(&runtime, "llama-slots", Some("41"));
    fs::write(runtime.join("llama-cpu-1111111111111111"), b"a file").unwrap();
    let removed = remove_with(&runtime, false, |pid| pid == 42);
    assert_eq!(removed, 2);
    assert!(!gone.exists());
    assert!(!upper.exists());
    for kept in [
        &running,
        &without,
        &unreadable,
        &short,
        &long,
        &not_hex,
        &other,
    ] {
        assert!(kept.join("llama-server.exe").exists(), "{}", kept.display());
    }
    assert!(runtime.join("llama-cpu-1111111111111111").is_file());
    // No runtime folder: nothing to do.
    assert_eq!(remove_with(&scratch.join("missing"), true, |_| false), 0);
}

#[test]
#[cfg(windows)]
fn s1_16_a_partly_removed_copy_keeps_its_owner_file_for_the_next_start() {
    use std::os::windows::fs::OpenOptionsExt as _;

    let scratch = Scratch::new("fallback-leftover-held");
    let runtime = scratch.join("runtime");
    let left = folder(&runtime, "llama-cpu-0123456789abcdef", Some("41"));
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(left.join("llama-server.exe"))
        .unwrap();
    assert_eq!(remove_with(&runtime, false, |_| false), 0);
    assert!(left.join(OWNER_FILE).exists());
    drop(held);
    assert_eq!(remove_with(&runtime, true, |_| false), 1);
    assert!(!left.exists());
}

#[test]
#[cfg(windows)]
fn s1_16_a_process_that_ended_is_not_running() {
    let mut ended = std::process::Command::new("cmd")
        .args(["/c", "exit"])
        .spawn()
        .unwrap();
    let pid = ended.id();
    ended.wait().unwrap();
    assert!(!crate::llama::children::is_running(pid));
    assert!(crate::llama::children::is_running(std::process::id()));
}

#[test]
#[cfg(windows)]
fn s1_16_a_junction_named_as_a_copy_never_loses_what_it_points_to() {
    let scratch = Scratch::new("fallback-leftover-junction");
    let runtime = scratch.join("runtime");
    fs::create_dir(&runtime).unwrap();
    let target = folder(&scratch.join("elsewhere"), "files", Some("41"));
    let link = runtime.join("llama-cpu-0123456789abcdef");
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&target)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(made.success());
    remove_with(&runtime, false, |_| false);
    assert!(target.join("llama-server.exe").exists());
    assert!(target.join(OWNER_FILE).exists());
}

#[test]
fn s1_16_only_the_start_of_the_owner_file_is_read() {
    let scratch = Scratch::new("fallback-leftover-owner-size");
    let runtime = scratch.join("runtime");
    let spaced = format!("41{}", " ".repeat(100));
    let padded = folder(&runtime, "llama-cpu-0123456789abcdef", Some(&spaced));
    let huge = "1".repeat(1 << 20);
    let big = folder(&runtime, "llama-cpu-fedcba9876543210", Some(&huge));
    assert_eq!(remove_with(&runtime, false, |_| false), 1);
    assert!(!padded.exists());
    assert!(big.join("llama-server.exe").exists());
}
