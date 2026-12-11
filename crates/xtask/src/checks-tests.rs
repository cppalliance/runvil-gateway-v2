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
fn unsafe_allowlist_names_the_gateway_and_only_two_single_files() {
    // The conformance crate's ctrl-c helper, and the swap installer's one
    // message-box call (16.31).
    assert_eq!(
        crate::checks::UNSAFE_ALLOWED,
        [
            "gateway",
            "crates/gateway-conformance/src/bin/ctrl-c.rs",
            "crates/swap-installer/src/window/show.rs"
        ]
    );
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
