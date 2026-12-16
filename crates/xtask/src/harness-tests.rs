use std::fs;

use super::{NEEDED_FREE, PIN, PREFIX, df_free, enough_space, remove, remove_stale, toolchain};

#[test]
fn the_pin_is_workshops_full_commit() {
    assert_eq!(PIN.len(), 40);
    assert!(PIN.chars().all(|c| c.is_ascii_hexdigit()));
}

#[test]
fn less_than_five_gib_free_is_refused() {
    assert!(enough_space(NEEDED_FREE).is_ok());
    let refused = enough_space(NEEDED_FREE - 1).unwrap_err();
    assert!(refused.contains("at least 5 GiB"), "{refused}");
}

#[test]
fn the_toolchain_is_the_channel_of_rust_toolchain_toml() {
    let text = "[toolchain]\nchannel = \"1.100.0\"\ncomponents = [\"rustfmt\"]\n";
    assert_eq!(toolchain(text).unwrap(), "1.100.0");
    assert!(toolchain("[toolchain]\n").is_err());
    // This workspace's own file names one.
    let own = fs::read_to_string(crate::root().join("rust-toolchain.toml")).unwrap();
    assert!(!toolchain(&own).unwrap().is_empty());
}

#[test]
fn df_output_gives_the_available_bytes() {
    let text = "Filesystem     1024-blocks      Used Available Capacity Mounted on\n\
                /dev/sda1        100000000  40000000  60000000      40% /\n";
    assert_eq!(df_free(text).unwrap(), 60_000_000 * 1024);
    assert!(df_free("nonsense").is_err());
}

#[test]
fn a_folder_with_read_only_files_is_deleted_and_checked_gone() {
    let folder = std::env::temp_dir().join(format!("rgw-xtask-remove-{}", std::process::id()));
    let inner = folder.join("objects").join("pack");
    fs::create_dir_all(&inner).unwrap();
    let file = inner.join("pack-1.idx");
    fs::write(&file, b"git pack").unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    remove(&folder).unwrap();
    assert!(!folder.exists());
}

/// A fresh folder in the temporary folder for one test.
fn scratch(name: &str) -> std::path::PathBuf {
    let folder = std::env::temp_dir().join(format!("rgw-xtask-{name}-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    folder
}

#[test]
fn only_folders_left_by_runs_no_longer_running_are_deleted() {
    let temp = scratch("stale");
    let stopped = temp.join(format!("{PREFIX}111"));
    let running = temp.join(format!("{PREFIX}222"));
    let unknown = temp.join(format!("{PREFIX}333"));
    let own = temp.join(format!("{PREFIX}{}", std::process::id()));
    let other_name = temp.join(format!("{PREFIX}444x"));
    let a_file = temp.join(format!("{PREFIX}555"));
    for folder in [&stopped, &running, &unknown, &own, &other_name] {
        fs::create_dir_all(folder.join("inner")).unwrap();
    }
    fs::write(&a_file, b"not a folder").unwrap();
    let removed = remove_stale(&temp, |pid| match pid {
        222 => Some(true),
        333 => None,
        _ => Some(false),
    })
    .unwrap();
    assert_eq!(removed.as_slice(), std::slice::from_ref(&stopped));
    assert!(!stopped.exists());
    for kept in [&running, &unknown, &own, &other_name, &a_file] {
        assert!(kept.exists(), "{}", kept.display());
    }
    remove(&temp).unwrap();
}

#[cfg(windows)]
#[test]
fn links_are_not_followed_when_making_files_writable() {
    let outside = scratch("link-target");
    let file = outside.join("kept.txt");
    fs::write(&file, b"outside").unwrap();
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    permissions.set_readonly(true);
    fs::set_permissions(&file, permissions).unwrap();
    let folder = scratch("link-folder");
    let link = folder.join("junction");
    // A junction needs no special right, unlike a symbolic link.
    let made = std::process::Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .arg(&link)
        .arg(&outside)
        .output()
        .unwrap();
    assert!(made.status.success(), "{made:?}");
    super::make_writable(&folder);
    assert!(fs::metadata(&file).unwrap().permissions().readonly());
    remove(&folder).unwrap();
    assert!(file.exists());
    let mut permissions = fs::metadata(&file).unwrap().permissions();
    #[expect(
        clippy::permissions_set_readonly_false,
        reason = "to delete the test's own file"
    )]
    permissions.set_readonly(false);
    fs::set_permissions(&file, permissions).unwrap();
    remove(&outside).unwrap();
}

#[test]
fn the_conformance_crate_and_the_lock_file_pin_the_same_commit() {
    let root = crate::root();
    let manifest = fs::read_to_string(
        root.join("crates")
            .join("gateway-conformance")
            .join("Cargo.toml"),
    )
    .unwrap();
    let pinned: Vec<&str> = manifest
        .lines()
        .filter(|line| line.contains("github.com/cppalliance/runvil-harness"))
        .collect();
    assert!(!pinned.is_empty());
    for line in pinned {
        assert!(line.contains(&format!("rev = \"{PIN}\"")), "{line}");
    }
    let lock = fs::read_to_string(root.join("Cargo.lock")).unwrap();
    let sources: Vec<&str> = lock
        .lines()
        .filter(|line| line.contains("git+https://github.com/cppalliance/runvil-harness"))
        .collect();
    assert!(!sources.is_empty());
    for line in sources {
        assert!(line.contains(&format!("?rev={PIN}#{PIN}")), "{line}");
    }
}
