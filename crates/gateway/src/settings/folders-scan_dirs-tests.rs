use super::checked;
use crate::settings::Folders;
use std::path::Path;
use std::path::PathBuf;
/// The text `v = <list>`'s value, as `[local] scan_dirs` would hold it.
fn value(list: &str) -> Option<toml::Value> {
    let table: toml::Table = toml::from_str(&format!("v = {list}")).unwrap();
    table.get("v").cloned()
}

/// The folders kept from `list`, and the problems found.
fn check(list: &str) -> (Vec<String>, Vec<String>) {
    let mut problems = crate::settings::problem::Problems::default();
    let folders = checked(value(list).as_ref(), &mut problems);
    (folders, problems.messages())
}

/// An absolute path on this system, from a drive-less one.
fn absolute(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{path}")
    } else {
        path.to_owned()
    }
}

const PRIVATE: &str =
    "is inside another app's private folder, which the Gateway never reads or writes.";

#[test]
fn s2_19_a_scan_folder_in_a_private_folder_is_a_problem() {
    let (folders, problems) =
        check(r#"["~/.unsloth/models", { path = "D:/m/./.UNSLOTH", subfolders = true }, "D:/ok"]"#);
    // S-19.16's form, `local.scan_dirs (<folder>): <message>`, with S-2.19's
    // message as its step 3 says, without repeating its own leading
    // `local.scan_dirs (<folder>)` (OVERNIGHT-DECISIONS.md 227 and 346).
    assert_eq!(
        problems,
        [
            format!("local.scan_dirs (~/.unsloth/models): {PRIVATE}"),
            format!("local.scan_dirs (D:/m/./.UNSLOTH): {PRIVATE}"),
        ]
    );
    assert_eq!(folders, ["D:/ok"]);
}

#[cfg(windows)]
#[test]
fn s2_18_a_network_scan_folder_is_a_problem() {
    let (_, problems) = check(r#"['\\server\share', { path = "//server/.unsloth" }]"#);
    let message = "A network or device path can't be a scan folder: only folders on this computer's drives may be named (Windows would contact the computer it names).";
    assert_eq!(
        problems,
        [
            format!(r"local.scan_dirs (\\server\share): {message}"),
            format!("local.scan_dirs (//server/.unsloth): {message}"),
        ]
    );
}

#[cfg(windows)]
#[test]
fn s2_18_a_folder_on_a_mapped_network_drive_is_a_network_folder() {
    use crate::library::browse::{Fake, StandIn};
    // A stand-in table with `Z:` mapped to another computer: no real drive
    // is asked about.
    let mut fake = Fake::here();
    fake.drives.push((
        'Z',
        Some(r"\Device\LanmanRedirector\;Z:01\server\share".to_owned()),
        3,
        PathBuf::from(r"Z:\"),
    ));
    let _stand_in = StandIn::put(std::sync::Arc::new(fake));
    let (folders, problems) = check(r#"['Z:\models', { path = "z:/more" }]"#);
    let message = "A network or device path can't be a scan folder: only folders on this computer's drives may be named (Windows would contact the computer it names).";
    assert_eq!(
        problems,
        [
            format!(r"local.scan_dirs (Z:\models): {message}"),
            format!("local.scan_dirs (z:/more): {message}"),
        ]
    );
    assert!(folders.is_empty());
    let mut problems = crate::settings::problem::Problems::default();
    Folders::checked(
        Some(r"Z:\cache".to_owned()),
        Some(r"Z:\models".to_owned()),
        Some(r"Z:\hub".to_owned()),
        None,
        &mut problems,
    );
    let network =
        |setting: &str, path: &str| crate::settings::network_path_problem(setting, Path::new(path));
    assert_eq!(
        problems.messages(),
        [
            network("local.cache_dir", r"Z:\cache"),
            network("local.model_storage_dir", r"Z:\models"),
            network("hf.cache_dir", r"Z:\hub"),
        ]
    );
}

#[cfg(windows)]
#[test]
fn s2_18_folders_on_a_letter_with_no_device_are_answered_by_text() {
    use crate::library::browse::{Fake, StandIn};
    // A stand-in table with no device for the letter: no real drive is
    // asked about, and the letter is never touched.
    let fake = Fake::here();
    let letter = fake.no_device_letter();
    let _stand_in = StandIn::put(std::sync::Arc::new(fake));
    let at = |rest: &str| format!(r"{letter}:\{rest}");
    let mut problems = crate::settings::problem::Problems::default();
    Folders::checked(
        Some(at("cache")),
        Some(at("models")),
        Some(at("hub")),
        None,
        &mut problems,
    );
    // The Gateway would write into these two: start-up stops. The cache is
    // only read, so it is kept and never read.
    assert_eq!(
        problems.messages(),
        [
            format!("local.cache_dir ({}): Path does not exist", at("cache")),
            format!(
                "local.model_storage_dir ({}): Path does not exist",
                at("models")
            ),
        ]
    );
    // A saved scan folder that is missing now is kept (S-19.16).
    let (folders, problems) = check(&format!("['{}']", at("scan")));
    assert_eq!(folders, [at("scan")]);
    assert!(problems.is_empty());
}

#[test]
fn s19_16_the_start_up_steps_in_order_with_their_messages() {
    let mut roots = vec!["/"];
    if cfg!(windows) {
        roots.extend([r"C:\", "D:", "C:/."]);
    }
    for root in roots {
        let (folders, problems) = check(&format!("['{root}']"));
        assert_eq!(
            problems,
            [format!(
                "local.scan_dirs ({root}): The filesystem root cannot be registered"
            )],
            "{root}"
        );
        assert!(folders.is_empty());
    }
    let (folders, problems) = check(
        r#"["  ", { path = "" }, "~/.ssh/models", "D:/m/.Config", "D:/m/.unsloth/.ssh", "~", "D:/m/ssh"]"#,
    );
    assert_eq!(
        problems,
        [
            "local.scan_dirs (): Path cannot be empty".to_owned(),
            "local.scan_dirs (): Path cannot be empty".to_owned(),
            "local.scan_dirs (~/.ssh/models): Credential or configuration directories are not allowed".to_owned(),
            "local.scan_dirs (D:/m/.Config): Credential or configuration directories are not allowed".to_owned(),
            // The private folder comes first (step 3 before step 8).
            format!("local.scan_dirs (D:/m/.unsloth/.ssh): {PRIVATE}"),
        ]
    );
    assert_eq!(folders, ["~", "D:/m/ssh"]);
}

#[test]
fn r41_3_scan_folders_are_placed_with_tilde_as_the_home_folder() {
    let away = absolute("/m/../n");
    let (texts, problems) = check(&format!(r#"["~/models", {{ path = " {away} " }}]"#));
    assert!(problems.is_empty(), "{problems:?}");
    let folders = Folders {
        scan_dirs: texts,
        ..Folders::default()
    };
    let home = std::env::temp_dir().join("home");
    let placed = folders.placed(&home, Path::new("base"));
    assert_eq!(
        placed.scan_dirs,
        [home.join("models"), PathBuf::from(absolute("/n"))]
    );
}

#[test]
fn s19_16_a_relative_scan_folder_is_read_from_the_settings_file_s_folder() {
    // As for the other `[local]` folders (OVERNIGHT-DECISIONS.md 84 and
    // 229), never from the working folder.
    let (texts, problems) = check(r#"["rel", "../up/./x"]"#);
    assert!(problems.is_empty(), "{problems:?}");
    let folders = Folders {
        scan_dirs: texts,
        ..Folders::default()
    };
    let base = std::env::temp_dir().join("settings-folder");
    let placed = folders.placed(Path::new("home"), &base);
    assert_eq!(
        placed.scan_dirs,
        [base.join("rel"), std::env::temp_dir().join("up").join("x")]
    );
}
