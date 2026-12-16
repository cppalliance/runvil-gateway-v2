//! The settings file's own path (S-2.18) and the 1 MiB read limit at
//! start-up. No test names a path that, if it were touched, would reach
//! another computer: device paths lead into the test's own folder, and
//! drive letters on another computer or with no device are the stand-in
//! table's, judged without any file call.

use super::settings_file_place;
use crate::settings::SettingsError;
use crate::settings::Speech;
use crate::settings::load_or_create;
use crate::settings::unsaved_key;
use gateway_platform::PathPolicy;

const READ_CAP: usize = PathPolicy::READ_CAP;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
/// A folder for one test inside the temporary folder, removed at the end.
struct Scratch(PathBuf);

impl Scratch {
    fn new(test: &str) -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "rgw-unit-network-{test}-{}-{count}",
            std::process::id()
        ));
        fs::create_dir(&root).unwrap();
        Self(root)
    }

    /// Whether nothing was made in the folder.
    #[cfg(windows)]
    fn is_empty(&self) -> bool {
        fs::read_dir(&self.0).unwrap().next().is_none()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let removed = fs::remove_dir_all(&self.0);
        if !std::thread::panicking() {
            removed.unwrap();
            assert!(!self.0.exists());
        }
    }
}

/// Loads the settings file `path`, the first-run file allowed when
/// `may_create`; whether it was written.
fn load(path: &Path, may_create: bool) -> Result<bool, SettingsError> {
    load_or_create(
        path,
        &path.with_extension("toml.rv-tmp"),
        may_create,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .map(|(_, created)| created)
}

#[test]
#[cfg(windows)]
fn s2_18_a_settings_file_on_a_device_path_stops_the_start_untouched() {
    let scratch = Scratch::new("device");
    let inside = scratch.0.join("gateway.toml");
    // Device paths, refused from their text; each leads into the scratch
    // folder, so nothing outside it could be touched were it not refused.
    for written in [
        format!(r"\??\{}", inside.display()),
        format!(r"\\.\{}", inside.display()),
    ] {
        let path = PathBuf::from(&written);
        for may_create in [true, false] {
            match load(&path, may_create) {
                Err(error @ SettingsError::Refused(_)) => {
                    let said = error.to_string();
                    assert_eq!(
                        said,
                        PathPolicy::network_path_problem("the settings file", &path)
                    );
                    assert!(
                        said.starts_with(&format!(
                            "the settings file ({written}) is a network or device path; "
                        )),
                        "{said}"
                    );
                }
                other => panic!("{written}: {other:?}"),
            }
        }
    }
    assert!(scratch.is_empty(), "no first-run file is written");
}

#[test]
#[cfg(windows)]
fn s2_18_a_settings_file_on_another_computer_s_drive_is_refused_from_the_table() {
    use gateway_platform::test_support::FakeDrives;
    let mut fake = FakeDrives::here();
    fake.push_remote(
        'Z',
        r"\Device\LanmanRedirector\;Z:0001\server\share",
        r"Z:\",
    );
    let no_device = fake.no_device_letter();
    let _stand_in = fake.install();
    for written in [r"Z:\gateway.toml", r"\\server\share\gateway.toml"] {
        let path = Path::new(written);
        match settings_file_place(path) {
            Err(SettingsError::Refused(said)) => {
                assert_eq!(
                    said,
                    PathPolicy::network_path_problem("the settings file", path)
                );
            }
            other => panic!("{written}: {other:?}"),
        }
    }
    // A letter with no device now: no file there, answered from the table.
    let path = PathBuf::from(format!(r"{no_device}:\gateway.toml"));
    match settings_file_place(&path) {
        Err(SettingsError::Read { path: read, source }) => {
            assert_eq!(read, path);
            assert_eq!(source.kind(), std::io::ErrorKind::NotFound);
        }
        other => panic!("{other:?}"),
    }
    let here = std::env::temp_dir().join("gateway.toml");
    assert!(settings_file_place(&here).is_ok());
}

#[test]
fn c12_1_a_settings_file_over_1_mib_stops_the_start_and_one_of_1_mib_is_read() {
    let scratch = Scratch::new("big");
    let path = scratch.0.join("gateway.toml");
    let start = "config-version = 0\n[server]\napi_key = \"k\"\n# ";
    let exactly = format!("{start}{}\n", "x".repeat(READ_CAP - start.len() - 1));
    assert_eq!(exactly.len(), READ_CAP);
    fs::write(&path, &exactly).unwrap();
    assert!(!load(&path, false).unwrap());
    fs::write(&path, format!("{exactly}#")).unwrap();
    match load(&path, false) {
        Err(error @ SettingsError::Read { .. }) => {
            let said = gateway_platform::causes(&error);
            assert_eq!(
                said,
                format!(
                    "cannot read config file {}: the file is larger than 1 MiB",
                    path.display()
                )
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn s2_19_a_settings_file_in_another_app_s_private_folder_stops_the_start() {
    // Judged from the text alone: the folder is never made or looked at.
    let path = std::env::temp_dir()
        .join("rgw-never-made")
        .join(".UNSLOTH")
        .join("gateway.toml");
    match settings_file_place(&path) {
        Err(SettingsError::Refused(said)) => assert_eq!(
            said,
            PathPolicy::private_problem("the settings file", &path.display().to_string())
        ),
        other => panic!("{other:?}"),
    }
}
