use super::Folders;
use super::Repair;
use super::program_in;
use super::put_in_place;
use super::repair;
use crate::llama::find::PROGRAM;
use crate::llama::find::RECORD_FILE;
use crate::llama::scratch::Scratch;
use std::fs;
use std::path::Path;
fn folders(root: &Path) -> Folders {
    Folders {
        install: root.join("llama.cpp"),
        download: root.join("llama.cpp.download"),
        staging: root.join("llama.cpp.staging"),
        rollback: root.join("llama.cpp.rollback"),
    }
}

/// Makes `folder` holding the file `marker`.
fn holding(folder: &Path, marker: &str) {
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(marker), marker).unwrap();
}

#[test]
fn s13_13_the_shallowest_program_is_found_folders_in_name_order() {
    let dir = Scratch::new("bfs");
    let root = dir.path();
    holding(&root.join("b").join("deep"), PROGRAM);
    holding(&root.join("c"), PROGRAM);
    holding(&root.join("a"), "other");
    assert_eq!(program_in(root), Some(root.join("c").join(PROGRAM)));
    holding(&root.join("a").join("x"), PROGRAM);
    assert_eq!(program_in(root), Some(root.join("c").join(PROGRAM)));
    holding(&root.join("a"), PROGRAM);
    assert_eq!(program_in(root), Some(root.join("a").join(PROGRAM)));
    holding(root, PROGRAM);
    assert_eq!(program_in(root), Some(root.join(PROGRAM)));
    assert_eq!(program_in(&root.join("a").join("x").join("none")), None);
}

#[test]
fn s13_14_a_first_install_is_renamed_into_place() {
    let dir = Scratch::new("first");
    let folders = folders(dir.path());
    holding(&folders.staging, "new");
    put_in_place(&folders).unwrap();
    assert!(folders.install.join("new").is_file());
    assert!(!folders.staging.exists() && !folders.rollback.exists());
}

#[test]
fn s13_14_the_old_build_is_replaced_and_its_rollback_removed() {
    let dir = Scratch::new("replace");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    holding(&folders.rollback, "older");
    holding(&folders.staging, "new");
    put_in_place(&folders).unwrap();
    assert!(folders.install.join("new").is_file());
    assert!(!folders.install.join("old").exists());
    assert!(!folders.staging.exists() && !folders.rollback.exists());
}

#[test]
fn s13_14_when_the_new_build_cannot_be_put_in_place_the_old_one_is_put_back() {
    let dir = Scratch::new("back");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    let error = put_in_place(&folders).unwrap_err();
    assert!(
        error.starts_with(&format!(
            "putting the new build in place at {} (",
            folders.install.display()
        )),
        "{error}"
    );
    assert!(folders.install.join("old").is_file());
    assert!(!folders.rollback.exists());
}

#[test]
fn s13_15_an_interrupted_install_is_renamed_back() {
    let dir = Scratch::new("repair");
    let folders = folders(dir.path());
    assert_eq!(repair(&folders), Repair::Nothing);
    holding(&folders.rollback, "old");
    assert_eq!(
        repair(&folders),
        Repair::Nothing,
        "no record: not an install"
    );
    fs::write(
        folders.rollback.join(RECORD_FILE),
        r#"{"tag":"b1","backend":"vulkan","asset":"a.zip","sha256":"00","size_bytes":1,"binary":"llama-server.exe","installed_at":"2026-11-18T08:00:00Z"}"#,
    )
    .unwrap();
    holding(&folders.install, "current");
    assert_eq!(repair(&folders), Repair::Nothing, "an install is in place");
    fs::remove_dir_all(&folders.install).unwrap();
    assert_eq!(repair(&folders), Repair::Restored);
    assert!(folders.install.join("old").is_file());
    assert!(!folders.rollback.exists());
}

#[test]
fn s13_14_an_old_build_that_cannot_be_moved_aside_is_left_in_place() {
    let dir = Scratch::new("aside");
    let folders = folders(dir.path());
    holding(&folders.install, "old");
    holding(&folders.staging, "new");
    // A rollback "folder" that is a file cannot be removed as a folder.
    fs::write(&folders.rollback, b"in the way").unwrap();
    let error = put_in_place(&folders).unwrap_err();
    assert!(
        error.starts_with("moving the old build aside (")
            && error.ends_with("); is a llama-server from it still running?"),
        "{error}"
    );
    assert!(folders.install.join("old").is_file());
    assert!(folders.staging.join("new").is_file());
}
