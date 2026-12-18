//! A scan folder's status (S-19.18). The real disk is used only inside the
//! test's own temporary folder ([`Scratch`]); refusals come from a stand-in
//! opener, so no folder's permissions are ever changed.

use super::OPENS;
use super::Opened;
use super::Status;
use super::refusal;
use super::status;
use super::status_with;
use crate::scratch::Scratch;
use std::cell::RefCell;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
/// A stand-in opener over `tree` (folder, its subfolders' names); a folder
/// named in `fails` fails with that error code; the opened folders are
/// recorded.
fn opener<'a>(
    tree: &'a [(&'a str, &'a [&'a str])],
    fails: &'a [(&'a str, i32)],
    opened: &'a RefCell<Vec<String>>,
) -> impl FnMut(&Path) -> Opened + 'a {
    move |folder: &Path| {
        let name = folder.to_string_lossy().replace('\\', "/");
        opened.borrow_mut().push(name.clone());
        if let Some((_, code)) = fails.iter().find(|(failing, _)| *failing == name) {
            return Err(io::Error::from_raw_os_error(*code));
        }
        let inner = tree
            .iter()
            .find(|(place, _)| *place == name)
            .map_or(&[][..], |(_, inner)| inner);
        Ok(inner
            .iter()
            .map(|name| ((*name).to_owned(), true))
            .collect())
    }
}

#[test]
fn s19_18_status_ok_missing_permission_denied_unreadable_partial() {
    let scratch = Scratch::new("scan-status");
    let folder = scratch.join("scan");
    fs::create_dir_all(folder.join("a").join("b")).unwrap();
    assert_eq!(status(&folder, false), Status::Ok);
    assert_eq!(status(&scratch.join("gone"), false), Status::Missing);
    assert_eq!(
        serde_json::to_value(Status::PermissionDenied).unwrap(),
        "permission_denied"
    );
    if cfg!(windows) {
        for code in [2, 3, 15, 20, 21, 53, 55, 67, 161, 206, 267] {
            assert_eq!(
                refusal(&io::Error::from_raw_os_error(code)),
                Status::Missing,
                "{code}"
            );
        }
        for code in [5, 65, 1314] {
            let got = refusal(&io::Error::from_raw_os_error(code));
            assert_eq!(got, Status::PermissionDenied, "{code}");
        }
        assert_eq!(
            refusal(&io::Error::from_raw_os_error(1117)),
            Status::Unreadable
        );
    }
    let denied = io::Error::new(io::ErrorKind::PermissionDenied, "no");
    assert_eq!(refusal(&denied), Status::PermissionDenied);
    // A refusal inside: partial with models, else the refusal itself.
    let tree: &[(&str, &[&str])] = &[("s", &["a", "b"]), ("s/a", &[]), ("s/b", &[])];
    let opened = RefCell::new(Vec::new());
    let denied_code = if cfg!(windows) { 5 } else { 13 };
    let fails = [("s/b", denied_code)];
    let mut open = opener(tree, &fails, &opened);
    assert_eq!(
        status_with(Path::new("s"), true, &mut open),
        Status::Partial
    );
    assert_eq!(
        status_with(Path::new("s"), false, &mut open),
        Status::PermissionDenied
    );
    // The folder itself refused is never partial.
    let fails = [("s", denied_code)];
    let mut open = opener(tree, &fails, &opened);
    assert_eq!(
        status_with(Path::new("s"), true, &mut open),
        Status::PermissionDenied
    );
    // A folder vanishing during the walk is passed over.
    let missing_code = 2;
    let fails = [("s/a", missing_code)];
    let mut open = opener(tree, &fails, &opened);
    assert_eq!(status_with(Path::new("s"), true, &mut open), Status::Ok);
}

#[test]
fn s19_18_two_levels_snapshots_one_more_hub_as_deep_again_at_most_64_opens() {
    let tree: &[(&str, &[&str])] = &[
        ("s", &["a", "hub", "m"]),
        ("s/a", &["b"]),
        ("s/a/b", &["c"]),
        ("s/m", &["snapshots"]),
        ("s/m/snapshots", &["r"]),
        ("s/hub", &["x"]),
        ("s/hub/x", &["snapshots"]),
        ("s/hub/x/snapshots", &["r"]),
    ];
    let opened = RefCell::new(Vec::new());
    let mut open = opener(tree, &[], &opened);
    assert_eq!(status_with(Path::new("s"), false, &mut open), Status::Ok);
    assert_eq!(
        *opened.borrow(),
        [
            "s",
            "s/a",
            "s/a/b",
            "s/hub",
            "s/hub/x",
            "s/hub/x/snapshots",
            "s/hub/x/snapshots/r",
            "s/m",
            "s/m/snapshots",
            "s/m/snapshots/r"
        ]
    );
    // Wide folders: the opens run out first, and that is still ok.
    let names: Vec<String> = (0..20).map(|n| format!("f{n:02}")).collect();
    let wide = RefCell::new(0usize);
    let mut open_wide = |_: &Path| -> Opened {
        *wide.borrow_mut() += 1;
        Ok(names.iter().map(|name| (name.clone(), true)).collect())
    };
    assert_eq!(
        status_with(&PathBuf::from("w"), false, &mut open_wide),
        Status::Ok
    );
    assert_eq!(*wide.borrow(), OPENS);
}

#[cfg(windows)]
#[test]
fn s2_18_s19_18_a_letter_with_no_device_is_missing_without_opening() {
    use gateway_platform::test_support::FakeDrives;
    let fake = FakeDrives::here();
    let folder = PathBuf::from(format!(r"{}:\models", fake.no_device_letter()));
    let _stand_in = fake.install();
    let opened = RefCell::new(Vec::new());
    let mut open = |folder: &Path| -> Opened {
        opened.borrow_mut().push(folder.to_path_buf());
        Ok(Vec::new())
    };
    assert_eq!(status_with(&folder, false, &mut open), Status::Missing);
    assert!(opened.borrow().is_empty(), "nothing is opened");
}
