use super as record;
use super::Found;
use super::Lookup;
use super::NOTHING_FOUND;
use super::PROGRAM;
use super::Record;
use super::Source;
use super::find;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// Puts an empty `llama-server` program in `folder` (made if missing).
fn program(folder: &Path) -> PathBuf {
    fs::create_dir_all(folder).unwrap();
    let program = folder.join(PROGRAM);
    fs::write(&program, b"").unwrap();
    program
}

fn record_naming(binary: &str) -> Record {
    Record::new(super::RecordFields {
        tag: "b1".to_owned(),
        backend: super::Backend::Vulkan,
        asset: "llama-b1-bin-win-vulkan-x64.zip".to_owned(),
        sha256: "0".repeat(64),
        size_bytes: 1,
        binary: binary.to_owned(),
        installed_at: "2026-11-18T08:00:00Z".to_owned(),
        backend_choice: Some("auto".to_owned()),
        backend_choice_unavailable: false,
        runtime_asset: None,
        runtime_sha256: None,
    })
    .unwrap()
}

fn lookup<'a>(own: &'a Path, path: Option<&'a OsString>) -> Lookup<'a> {
    Lookup {
        setting: None,
        variable: None,
        own_dir: own,
        path: path.map(OsString::as_os_str),
    }
}

#[test]
fn s13_1_the_setting_wins_and_a_missing_file_is_an_error_with_no_fallback() {
    let dir = Scratch::new("setting");
    let own = dir.join("own");
    let set = program(&dir.join("set"));
    let variable = program(&dir.join("var")).into_os_string();
    let mut look = lookup(&own, None);
    look.setting = Some(&set);
    look.variable = Some(&variable);
    assert_eq!(find(&look), Found::Program(set.clone(), Source::ConfigFile));
    let missing = dir.join("missing.exe");
    look.setting = Some(&missing);
    assert_eq!(
        find(&look),
        Found::Error(format!(
            "local.llama_server_path is set to {} but no file is there",
            missing.display()
        ))
    );
}

#[test]
fn s13_1_the_variable_names_a_file_or_a_folder_searched_in_order() {
    let dir = Scratch::new("variable");
    let own = dir.join("own");
    let file = program(&dir.join("file"));
    let mut look = lookup(&own, None);
    let as_file = file.clone().into_os_string();
    look.variable = Some(&as_file);
    assert_eq!(find(&look), Found::Program(file, Source::Env));

    let tree = dir.join("tree");
    let release = program(&tree.join("build").join("bin").join("Release"));
    let as_folder = tree.clone().into_os_string();
    look.variable = Some(&as_folder);
    assert_eq!(find(&look), Found::Program(release, Source::Env));
    let bin = program(&tree.join("build").join("bin"));
    assert_eq!(find(&look), Found::Program(bin, Source::Env));
    let top = program(&tree);
    assert_eq!(find(&look), Found::Program(top, Source::Env));

    let empty = OsString::new();
    look.variable = Some(&empty);
    assert_eq!(find(&look), Found::Nothing, "an empty variable is not set");

    let nothing = dir.join("nothing").into_os_string();
    look.variable = Some(&nothing);
    assert_eq!(
        find(&look),
        Found::Error(format!(
            "RUNVIL_LLAMA_SERVER is set to {} but no llama-server is there",
            dir.join("nothing").display()
        ))
    );
}

#[cfg(windows)]
#[test]
fn s13_1_a_network_path_in_the_variable_is_refused_without_looking() {
    let dir = Scratch::new("network");
    let unc = OsString::from(r"\\no-such-computer\share");
    let mut look = lookup(dir.path(), None);
    look.variable = Some(&unc);
    let Found::Error(reason) = find(&look) else {
        panic!("not refused");
    };
    assert!(
        reason.starts_with(
            r"RUNVIL_LLAMA_SERVER (\\no-such-computer\share) is a network or device path"
        ),
        "{reason}"
    );
}

#[test]
fn s13_1_the_own_install_counts_only_with_its_record_and_program() {
    let dir = Scratch::new("own");
    let own = dir.join("own");
    let on_path = program(&dir.join("on-path"));
    let path = std::env::join_paths([dir.join("on-path")]).unwrap();
    let look = lookup(&own, Some(&path));
    let installed = program(&own.join("bin"));
    assert_eq!(
        find(&look),
        Found::Program(on_path.clone(), Source::Path),
        "no record: not an install"
    );
    record::write(&own, &record_naming(&format!("bin/{PROGRAM}"))).unwrap();
    assert_eq!(find(&look), Found::Program(installed.clone(), Source::Own));
    fs::remove_file(&installed).unwrap();
    assert_eq!(
        find(&look),
        Found::Program(on_path.clone(), Source::Path),
        "the record's program is gone"
    );
    fs::write(own.join(record::RECORD_FILE), b"{not json").unwrap();
    assert_eq!(find(&look), Found::Program(on_path, Source::Path));
}

#[test]
fn s13_1_a_record_naming_a_program_outside_the_folder_is_ignored() {
    let dir = Scratch::new("outside");
    let own = dir.join("own");
    fs::create_dir_all(&own).unwrap();
    program(dir.path());
    for binary in [format!("../{PROGRAM}"), String::new()] {
        assert!(
            Record::new(super::RecordFields {
                tag: "b1".to_owned(),
                backend: super::Backend::Vulkan,
                asset: "llama-b1-bin-win-vulkan-x64.zip".to_owned(),
                sha256: "0".repeat(64),
                size_bytes: 1,
                binary: binary.clone(),
                installed_at: "2026-11-18T08:00:00Z".to_owned(),
                backend_choice: Some("auto".to_owned()),
                backend_choice_unavailable: false,
                runtime_asset: None,
                runtime_sha256: None,
            })
            .is_none(),
            "{binary:?}"
        );
        let raw = serde_json::json!({
            "tag": "b1",
            "backend": "vulkan",
            "asset": "llama-b1-bin-win-vulkan-x64.zip",
            "sha256": "0".repeat(64),
            "size_bytes": 1,
            "binary": binary,
            "installed_at": "2026-11-18T08:00:00Z",
            "backend_choice": "auto",
        });
        fs::write(own.join(record::RECORD_FILE), raw.to_string()).unwrap();
        assert_eq!(record::read(&own), None, "{binary:?}");
        assert_eq!(find(&lookup(&own, None)), Found::Nothing, "{binary:?}");
    }
}

#[test]
fn s13_1_path_folders_are_searched_in_order() {
    let dir = Scratch::new("path");
    let own = dir.join("own");
    let second = program(&dir.join("second"));
    program(&dir.join("third"));
    let path =
        std::env::join_paths([dir.join("first"), dir.join("second"), dir.join("third")]).unwrap();
    assert_eq!(
        find(&lookup(&own, Some(&path))),
        Found::Program(second, Source::Path)
    );
    let found = find(&lookup(&own, None));
    assert_eq!(found, Found::Nothing);
    assert_eq!(found.reason(), Some(NOTHING_FOUND));
}

#[test]
fn the_install_record_is_saved_through_a_new_file_and_a_rename() {
    let dir = Scratch::new("record-save");
    let own = dir.join("own");
    fs::create_dir_all(&own).unwrap();
    record::write(&own, &record_naming("a")).unwrap();
    record::write(&own, &record_naming("b")).unwrap();
    assert_eq!(record::read(&own).unwrap().binary(), "b");
    // Only the record is left: no temporary file beside it.
    let names: Vec<_> = fs::read_dir(&own)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(names, [OsString::from(record::RECORD_FILE)]);
}

#[test]
fn deserializing_record_directly_rejects_non_relative_or_backslash_binaries() {
    for bad in [
        "../../evil",
        "/usr/bin/evil",
        r"..\evil.exe",
        r"C:\evil.exe",
        "",
    ] {
        let json = serde_json::json!({
            "tag": "b8792",
            "backend": "cpu",
            "asset": "llama.tar.gz",
            "sha256": "00",
            "size_bytes": 1,
            "binary": bad,
            "installed_at": "2026-04-16T00:00:00Z",
        });
        assert!(
            serde_json::from_value::<record::Record>(json).is_err(),
            "accepted {bad:?}"
        );
    }
}
