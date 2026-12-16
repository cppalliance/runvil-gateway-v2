use std::path::{Path, PathBuf};

use super::{SourceFile, doctests_off, lints_inherited, source_files, unsafe_only_where_allowed};
use crate::fixture::Fixture;
use crate::workspace::crates;

const GOOD_MANIFEST: &str = "[package]\nname = \"good\"\n\n[lints]\nworkspace = true\n";

fn file(krate: &str, text: &str) -> SourceFile {
    SourceFile {
        krate: krate.to_owned(),
        path: PathBuf::from(format!("{krate}.rs")),
        text: text.to_owned(),
    }
}

#[test]
fn lints_check_fails_without_workspace_lints() {
    let fixture = Fixture::new("lints");
    fixture
        .write("crates/good/Cargo.toml", GOOD_MANIFEST)
        .write("crates/none/Cargo.toml", "[package]\nname = \"none\"\n")
        .write(
            "crates/off/Cargo.toml",
            "[package]\nname = \"off\"\n[lints]\nworkspace = false\n",
        )
        .write(
            "crates/elsewhere/Cargo.toml",
            "[package]\nname = \"elsewhere\"\nworkspace = true\n",
        );
    let problems = lints_inherited(&crates(fixture.root()).unwrap());
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(
        problems.iter().all(|p| !p.contains("crate good ")),
        "{problems:?}"
    );
}

#[test]
fn doctest_check_fails_for_a_library_with_doctests_on() {
    let fixture = Fixture::new("doctests");
    fixture
        .write(
            "crates/bin/Cargo.toml",
            GOOD_MANIFEST.replace("good", "bin").as_str(),
        )
        .write("crates/bin/src/main.rs", "fn main() {}\n")
        .write(
            "crates/off/Cargo.toml",
            "[package]\nname = \"off\"\n[lib]\ndoctest = false\n",
        )
        .write("crates/off/src/lib.rs", "\n")
        .write("crates/on/Cargo.toml", "[package]\nname = \"on\"\n")
        .write("crates/on/src/lib.rs", "\n")
        .write(
            "crates/named/Cargo.toml",
            "[package]\nname = \"named\"\n[lib]\npath = \"src/x.rs\"\n",
        );
    let problems = doctests_off(&crates(fixture.root()).unwrap());
    assert_eq!(problems.len(), 2, "{problems:?}");
    assert!(problems[0].contains("crate named "), "{problems:?}");
    assert!(problems[1].contains("crate on "), "{problems:?}");
}

#[test]
fn unsafe_check_fails_outside_the_allowlist() {
    let files = [
        file(
            "plain",
            "// unsafe in a comment\nfn f() { let s = \"unsafe\"; }\n",
        ),
        file("bad", "fn f() {\n    unsafe { g() }\n}\n"),
        file("allowed", "unsafe fn g() {}\n"),
    ];
    let problems = unsafe_only_where_allowed(Path::new(""), &files, &["allowed"]);
    assert_eq!(
        problems,
        ["bad.rs:2: `unsafe` in crate bad, which is not on the unsafe allowlist"]
    );
    assert_eq!(
        unsafe_only_where_allowed(Path::new(""), &files, &[]).len(),
        2
    );
}

#[test]
fn unsafe_check_allows_one_listed_file_of_a_crate_only() {
    let listed = SourceFile {
        krate: "tests".to_owned(),
        path: PathBuf::from("root/crates/tests/src/bin/helper.rs"),
        text: "fn f() {\n    unsafe { g() }\n}\n".to_owned(),
    };
    let other = SourceFile {
        path: PathBuf::from("root/crates/tests/src/lib.rs"),
        ..listed.clone()
    };
    let problems = unsafe_only_where_allowed(
        Path::new("root"),
        &[listed, other],
        &["crates/tests/src/bin/helper.rs"],
    );
    assert_eq!(
        problems,
        [
            "crates/tests/src/lib.rs:2: `unsafe` in crate tests, which is not on the unsafe allowlist"
        ]
    );
}

#[test]
fn unsafe_allowlist_names_only_explicit_files_never_whole_crates() {
    assert!(!crate::checks::UNSAFE_ALLOWED.is_empty());
    for entry in crate::checks::UNSAFE_ALLOWED {
        assert!(
            entry.starts_with("crates/")
                && Path::new(entry)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("rs")),
            "allowlist entry {entry:?} must be an explicit file path, not a whole crate"
        );
    }
}

#[test]
fn source_files_belong_to_their_crates() {
    let fixture = Fixture::new("sources");
    fixture
        .write("crates/one/Cargo.toml", "[package]\nname = \"one\"\n")
        .write("crates/one/src/main.rs", "fn main() {}\n")
        .write("crates/one/tests/it.rs", "\n");
    let files = source_files(&crates(fixture.root()).unwrap()).unwrap();
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|f| f.krate == "one"));
}

#[test]
fn library_public_surface_rejects_pub_mod_glob_reexports_and_stateful_pub_fields() {
    let good = SourceFile {
        krate: "gateway-platform".to_owned(),
        path: PathBuf::from("root/crates/gateway-platform/src/lib.rs"),
        text: "mod inner;\n#[cfg(test)]\npub mod test_support {}\npub struct Handle { lock: Mutex<()> }\npub struct Dto { pub count: u32 }\n".to_owned(),
    };
    let bad_mod = SourceFile {
        krate: "gateway-platform".to_owned(),
        path: PathBuf::from("root/crates/gateway-platform/src/lib.rs"),
        text: "pub mod path_safety;\npub mod test_support {}\npub use inner::*;\n".to_owned(),
    };
    let bad_field = SourceFile {
        krate: "gateway-platform".to_owned(),
        path: PathBuf::from("root/crates/gateway-platform/src/fake.rs"),
        text: "pub struct Fake<F> where F: Fn(u8) { pub asked: Mutex<Vec<char>>, pub wake: Arc<Notify> }\npub struct Tuple(pub File);\n"
            .to_owned(),
    };
    assert!(super::library_public_surface(Path::new("root"), &[good]).is_empty());
    let mod_problems = super::library_public_surface(Path::new("root"), &[bad_mod]);
    assert_eq!(mod_problems.len(), 3, "{mod_problems:?}");
    assert!(mod_problems[0].contains("pub mod path_safety"));
    assert!(mod_problems[1].contains("pub mod test_support"));
    assert!(mod_problems[2].contains("wildcard `pub use`"));
    let field_problems = super::library_public_surface(Path::new("root"), &[bad_field]);
    assert_eq!(field_problems.len(), 3, "{field_problems:?}");
    assert!(field_problems[0].contains("pub asked"));
    assert!(field_problems[1].contains("pub wake"));
    assert!(field_problems[2].contains("tuple field"));
}
