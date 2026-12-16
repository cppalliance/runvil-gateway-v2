//! The folder browser's checks and answer (S-19.21 to S-19.23), on folders
//! made inside each test's own temporary folder, with a made-up table of
//! drives ([`Fake`]): no real drive root is listed.

use super::FakeDrives as Fake;
use super::Folders;
use super::Listing;
use super::Refusal;
use super::Setup;
pub(crate) use super::allowed_tests::real;
use super::browse;
use crate::disk::others::OtherApps;
use crate::scratch::Scratch;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// A setup whose home is `home`, with no other places.
fn setup(home: &Path, fake: Fake) -> Setup {
    Setup {
        folders: Folders {
            home: home.to_path_buf(),
            drives: fake.into_drives(),
            list_drives: false,
        },
        cache: None,
        scan: Vec::new(),
        apps: OtherApps {
            links: home.join("never-made-links"),
            ..OtherApps::default()
        },
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn look(
    setup: &Setup,
    asked: &str,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Result<Listing, Refusal> {
    browse(setup, asked, false, var)
}

#[test]
fn s19_22_each_check_in_order_with_status_and_code() {
    let scratch = Scratch::new("browse-checks");
    let home = scratch.join("home");
    let outside = scratch.join("outside");
    let system = home.join("sys");
    for made in [&home.join(".aws"), &outside, &system] {
        fs::create_dir_all(made).unwrap();
    }
    fs::write(home.join("file.gguf"), b"").unwrap();
    fs::write(home.join(".aws").join("f"), b"").unwrap();
    // As the disk names it: the temporary folder may be written short.
    let system_real = real(&system);
    let var = |name: &str| (name == "SystemRoot").then(|| OsString::from(&system_real));
    let mut fake = Fake::here();
    fake.push_fixed('Z', r"\Device\LanmanRedirector\;Z:01\server\share", r"Z:\");
    let setup = setup(&home, fake);
    let under = |path: &str| text(&home.join(path));
    let network = Refusal::Network;
    let private = home.join(".unsloth").join("x");
    let cases: Vec<(String, Refusal)> = vec![
        (r"\\server\share".to_owned(), network.clone()),
        // Step 1 before step 2.
        ("//server/.unsloth".to_owned(), network.clone()),
        (r"\??\C:\x".to_owned(), network.clone()),
        #[cfg(windows)]
        (r"Z:\models".to_owned(), network.clone()),
        // Never made.
        (text(&private), Refusal::Private(text(&private))),
        (under("missing"), Refusal::Missing(under("missing"))),
        (text(&outside.join("missing")), Refusal::NotAllowed),
        (text(&outside), Refusal::NotAllowed),
        // Step 3 before step 6, step 6 before step 8.
        (
            under(".aws/missing"),
            Refusal::Missing(under(".aws/missing")),
        ),
        (under(".aws"), Refusal::Credential),
        (under(".aws/f"), Refusal::Credential),
        #[cfg(windows)]
        (under("sys"), Refusal::System),
        (under("file.gguf"), Refusal::NotFolder(under("file.gguf"))),
    ];
    for (asked, expected) in cases {
        let asked = asked.replace('/', std::path::MAIN_SEPARATOR_STR);
        let expected = match expected {
            Refusal::Missing(name) => {
                Refusal::Missing(name.replace('/', std::path::MAIN_SEPARATOR_STR))
            }
            other => other,
        };
        assert_eq!(look(&setup, &asked, &var).err(), Some(expected), "{asked}");
    }
    #[cfg(not(windows))]
    assert_eq!(
        look(&setup, &under("sys"), &var).unwrap().current,
        text(&system_real)
    );
}

#[test]
fn s19_21_s19_23_the_home_folder_its_forms_parent_and_files() {
    let scratch = Scratch::new("browse-home");
    let home = scratch.join("home");
    let sub = home.join("sub");
    fs::create_dir_all(sub.join("inner")).unwrap();
    fs::write(sub.join("a.gguf"), b"").unwrap();
    fs::write(sub.join("b.txt"), b"").unwrap();
    let setup = setup(&home, Fake::here());
    let none = |_: &str| None;
    for asked in ["", "  ", "~"] {
        let listing = look(&setup, asked, &none).unwrap();
        assert_eq!(listing.current, text(&real(&home)), "{asked:?}");
        // The folder above the home folder is not an allowed place.
        assert_eq!(listing.parent, None);
        assert_eq!(listing.suggestions, [text(&real(&home))]);
        assert_eq!(names(&listing), ["sub"]);
    }
    let dotted = format!(
        "{}{}..{}sub",
        text(&sub),
        std::path::MAIN_SEPARATOR,
        std::path::MAIN_SEPARATOR
    );
    for asked in ["~/sub".to_owned(), r"~\sub".to_owned(), text(&sub), dotted] {
        let listing = look(&setup, &asked, &none).unwrap();
        assert_eq!(listing.current, text(&real(&sub)), "{asked}");
        assert_eq!(listing.parent, Some(text(&real(&home))));
        assert_eq!(listing.model_files_here, ["a.gguf"]);
        assert_eq!(names(&listing), ["inner"]);
        assert!(!listing.truncated);
    }
}

/// `target` written relative to `base` (`..` up to their common part, then
/// down), or `None` when they share no root (another drive).
fn relative(base: &Path, target: &Path) -> Option<PathBuf> {
    let base: Vec<String> = base
        .components()
        .map(|part| part.as_os_str().to_string_lossy().to_lowercase())
        .collect();
    let parts: Vec<_> = target.components().collect();
    let first = parts.first()?.as_os_str().to_string_lossy().to_lowercase();
    if base.first() != Some(&first) {
        return None;
    }
    let common = base
        .iter()
        .zip(&parts)
        .take_while(|(a, b)| **a == b.as_os_str().to_string_lossy().to_lowercase())
        .count();
    let mut path: PathBuf = std::iter::repeat_n("..", base.len() - common).collect();
    path.extend(parts[common..].iter());
    Some(path)
}

#[test]
fn s19_21_a_relative_path_is_taken_from_the_working_folder() {
    // The test's own working folder is only read, never changed.
    let scratch = Scratch::new("browse-relative");
    let home = scratch.join("home");
    let sub = home.join("sub");
    fs::create_dir_all(sub.join("inner")).unwrap();
    let setup = setup(&home, Fake::here());
    let none = |_: &str| None;
    let working = std::env::current_dir().unwrap();
    let Some(asked) = relative(&working, &sub) else {
        // The temporary folder is on another drive: nothing to test.
        return;
    };
    assert!(asked.is_relative(), "{}", asked.display());
    let separator = std::path::MAIN_SEPARATOR;
    for asked in [text(&asked), format!(".{separator}{}", text(&asked))] {
        let listing = look(&setup, &asked, &none).unwrap();
        assert_eq!(listing.current, text(&real(&sub)), "{asked}");
        assert_eq!(names(&listing), ["inner"]);
    }
}

fn names(listing: &Listing) -> Vec<String> {
    listing
        .entries
        .iter()
        .map(|entry| entry.name.clone())
        .collect()
}

#[test]
#[cfg(windows)]
fn s2_18_s19_22_drives_and_device_forms_refused_before_any_file_call() {
    let scratch = Scratch::new("browse-drives");
    let home = scratch.join("home");
    fs::create_dir_all(&home).unwrap();
    let mut fake = Fake::here();
    fake.push_fixed('Z', r"\Device\LanmanRedirector\;Z:01\server\share", r"Z:\");
    fake.push_removable('R', r"\Device\HarddiskVolume8", r"R:\");
    let setup = setup(&home, fake);
    let none = |_: &str| None;
    for (asked, expected) in [
        // Step 1 before step 2 (S-19.22).
        (r"Z:\x\.unsloth", Refusal::Network),
        (r"Z:\models", Refusal::Network),
        (r"\\?\C:\", Refusal::Network),
        (r"\\.\C:", Refusal::Network),
        // A letter not in use, and a removable drive outside the allowed
        // places: refused without looking.
        (r"Q:\x", Refusal::NotAllowed),
        (r"R:\models", Refusal::NotAllowed),
    ] {
        assert_eq!(look(&setup, asked, &none).err(), Some(expected), "{asked}");
    }
}

#[test]
#[cfg(windows)]
fn s2_18_s2_19_s19_22_links_on_the_way_are_judged_before_they_are_followed() {
    use crate::remove::tests::link_folder;
    let scratch = Scratch::new("browse-links");
    let home = scratch.join("home");
    let far = scratch.join("far");
    fs::create_dir_all(far.join("x")).unwrap();
    fs::create_dir_all(&home).unwrap();
    // Windows makes no junction to a drive that is not there: the made-up
    // table puts the real local folder `far` on another computer's drive.
    link_folder(&far, &home.join("to-far"));
    // Named as text only, never made.
    let private = scratch.join(".unsloth").join("models");
    link_folder(&private, &home.join("to-private"));
    let mut fake = Fake::here();
    fake.push_remote_folder(&far);
    let setup = setup(&home, fake);
    let none = |_: &str| None;
    let to_private = text(&home.join("to-private"));
    for (asked, expected) in [
        (text(&home.join("to-far").join("x")), Refusal::Network),
        (text(&home.join("to-far")), Refusal::Network),
        (to_private.clone(), Refusal::Private(to_private)),
    ] {
        assert_eq!(look(&setup, &asked, &none).err(), Some(expected), "{asked}");
    }
    assert!(!private.exists());
}

#[test]
#[cfg(windows)]
fn s2_18_a_settings_model_on_a_letter_with_no_device_is_listed_unread() {
    use crate::ConfiguredModel as LocalModel;
    use crate::disk::Sources;
    use crate::scan;
    let scratch = Scratch::new("drives-no-device-model");
    let fake = Fake::here();
    let source = format!(r"{}:\models\m.gguf", fake.no_device_letter());
    let _stand_in = fake.install();
    let entry = LocalModel {
        name: "m".to_owned(),
        source,
        ..LocalModel::default()
    };
    let listed = scan(&scratch.join("models"), &Sources::default(), &[entry]);
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].files, None, "not downloaded, never looked at");
}
