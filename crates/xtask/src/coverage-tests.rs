use std::collections::BTreeSet;

use super::{Inputs, List, compare, parse_list, render_list, spec_dir};
use crate::fixture::Fixture;
use crate::ids::{Id, TestFn};

const COMMIT: &str = "a550b65aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

fn ids(texts: &[&str]) -> BTreeSet<Id> {
    texts.iter().map(|text| Id::parse(text).unwrap()).collect()
}

fn tests(names: &[&str]) -> Vec<(TestFn, String)> {
    names
        .iter()
        .enumerate()
        .map(|(index, name)| {
            let test = TestFn {
                name: (*name).to_owned(),
                line: index + 1,
            };
            (test, format!("t.rs:{}", index + 1))
        })
        .collect()
}

fn list(entries: &[&str]) -> List {
    let mut text = format!("# spec commit: {COMMIT}\n");
    for entry in entries {
        text.push_str(entry);
        text.push('\n');
    }
    let (list, problems) = parse_list(&text);
    assert!(problems.is_empty(), "{problems:?}");
    list
}

fn problems(defined: &[&str], test_names: &[&str], listed: &[&str], commit: &str) -> Vec<String> {
    with_removed(defined, &[], test_names, listed, commit)
}

fn with_removed(
    defined: &[&str],
    removed: &[&str],
    test_names: &[&str],
    listed: &[&str],
    commit: &str,
) -> Vec<String> {
    compare(&Inputs {
        defined: &ids(defined),
        removed: &ids(removed),
        commit,
        tests: &tests(test_names),
        list: &list(listed),
    })
}

#[test]
fn a_removed_id_needs_no_test_and_no_line() {
    let found = with_removed(&["C-16.2"], &["C-16.3"], &["c16_2_kept"], &[], COMMIT);
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn fails_for_a_test_naming_a_removed_id() {
    let found = with_removed(&["C-16.2"], &["C-16.3"], &["c16_2_c16_3_x"], &[], COMMIT);
    assert_eq!(
        found,
        [
            "test `c16_2_c16_3_x` (t.rs:1) names C-16.3, which the spec marks removed: rename or remove the test"
        ]
    );
}

#[test]
fn fails_for_a_listed_removed_id() {
    let found = with_removed(&["C-16.2"], &["C-16.3"], &[], &["C-16.2", "C-16.3"], COMMIT);
    assert_eq!(
        found,
        ["not-yet-built.txt line 3 lists C-16.3, which the spec marks removed: remove the line"]
    );
}

#[test]
fn passes_when_every_id_is_tested_or_listed() {
    let found = problems(
        &["S-1.1", "S-1.10", "C-1.1", "E-1.1"],
        &["s1_10_ten", "c1_1_e1_1_both", "helper_without_id"],
        &["S-1.1"],
        COMMIT,
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn fails_for_an_id_neither_tested_nor_listed() {
    let found = problems(&["S-1.1", "S-1.10"], &["s1_10_ten"], &[], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].starts_with("S-1.1 has no test"), "{found:?}");
    assert!(found[0].contains("starts with s1_1_"), "{found:?}");
}

#[test]
fn fails_for_a_test_naming_an_unknown_id() {
    let found = problems(&["S-1.1"], &["s1_1_ok", "s1_2_unknown"], &[], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("names S-1.2, which the spec does not define"),
        "{found:?}"
    );
}

#[test]
fn fails_for_a_listed_unknown_id() {
    let found = problems(&["S-1.1"], &[], &["S-1.1", "C-9.9"], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("line 3 lists C-9.9"), "{found:?}");
}

#[test]
fn fails_for_an_id_both_listed_and_tested() {
    let found = problems(&["S-1.1"], &["s1_1_done"], &["S-1.1"], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("still listed"), "{found:?}");
    assert!(found[0].contains("`s1_1_done` (t.rs:1)"), "{found:?}");
    assert!(found[0].contains("partly built: "), "{found:?}");
}

#[test]
fn a_partly_built_line_keeps_what_is_missing() {
    let (list, junk) = parse_list("C-3.5  partly built: browser hand-off, --print-url\n");
    assert!(junk.is_empty(), "{junk:?}");
    assert_eq!(list.entries.len(), 1);
    let entry = &list.entries[0];
    assert_eq!(entry.id.to_string(), "C-3.5");
    assert_eq!(entry.line, 1);
    assert_eq!(
        entry.missing.as_deref(),
        Some("browser hand-off, --print-url")
    );
    let (list, _) = parse_list("S-1.1\n");
    assert_eq!(list.entries[0].missing, None);
}

#[test]
fn passes_for_a_partly_built_id_with_a_test() {
    let found = problems(
        &["S-1.1", "C-3.5"],
        &["s1_1_done", "c3_5_second_launch"],
        &["C-3.5 partly built: the browser hand-off"],
        COMMIT,
    );
    assert!(found.is_empty(), "{found:?}");
}

#[test]
fn fails_for_a_partly_built_id_with_no_test() {
    let found = problems(&["C-3.5"], &[], &["C-3.5 partly built: everything"], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("line 2 marks C-3.5 partly built, but no test names it"),
        "{found:?}"
    );
    assert!(found[0].contains("starts with c3_5_"), "{found:?}");
}

#[test]
fn fails_for_a_partly_built_line_that_does_not_say_what_is_missing() {
    for text in ["C-3.5 partly built:\n", "C-3.5 partly built:   \n"] {
        let (list, junk) = parse_list(text);
        assert_eq!(
            junk,
            ["not-yet-built.txt line 1 marks C-3.5 partly built but does not say what is missing"],
            "{text:?}"
        );
        assert_eq!(list.entries.len(), 1, "{text:?}");
    }
}

#[test]
fn fails_for_other_text_after_an_id() {
    for text in [
        "C-3.5 done\n",
        "C-3.5 Partly built: x\n",
        "C-3.5 partly built x\n",
    ] {
        let (list, junk) = parse_list(text);
        assert_eq!(junk.len(), 1, "{text:?}: {junk:?}");
        assert!(
            junk[0].contains("line 1: after C-3.5 expected `partly built: <what is missing>`"),
            "{junk:?}"
        );
        assert!(list.entries.is_empty(), "{text:?}");
    }
}

#[test]
fn fails_for_an_id_listed_both_plain_and_partly_built() {
    let found = problems(
        &["C-3.5"],
        &["c3_5_x"],
        &["C-3.5 partly built: y", "C-3.5"],
        COMMIT,
    );
    assert!(
        found.contains(&"not-yet-built.txt lists C-3.5 twice (lines 2 and 3)".to_owned()),
        "{found:?}"
    );
}

#[test]
fn fails_for_a_partly_built_unknown_id() {
    let found = problems(&["S-1.1"], &["s1_1_x"], &["C-9.9 partly built: y"], COMMIT);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("line 2 lists C-9.9"), "{found:?}");
}

#[test]
fn fails_for_an_id_listed_twice() {
    let found = problems(&["S-1.1"], &[], &["S-1.1", "S-1.1"], COMMIT);
    assert_eq!(
        found,
        ["not-yet-built.txt lists S-1.1 twice (lines 2 and 3)"]
    );
}

#[test]
fn fails_when_the_spec_moved_on() {
    let found = problems(&["S-1.1"], &[], &["S-1.1"], "b0000000");
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("review the IDs the spec added or changed"),
        "{found:?}"
    );
    assert!(found[0].contains("b0000000"), "{found:?}");
}

#[test]
fn fails_without_a_recorded_commit() {
    let (list, _) = parse_list("S-1.1\n");
    let found = compare(&Inputs {
        defined: &ids(&["S-1.1"]),
        removed: &BTreeSet::new(),
        commit: COMMIT,
        tests: &[],
        list: &list,
    });
    assert_eq!(found, ["not-yet-built.txt does not record a spec commit"]);
}

#[test]
fn the_list_round_trips_and_reports_junk() {
    let text = render_list(COMMIT, &ids(&["C-1.1", "S-1.2"]));
    let (list, problems) = parse_list(&text);
    assert!(problems.is_empty(), "{problems:?}");
    assert_eq!(list.commit.as_deref(), Some(COMMIT));
    let listed: Vec<String> = list
        .entries
        .iter()
        .map(|entry| entry.id.to_string())
        .collect();
    assert_eq!(listed, ["S-1.2", "C-1.1"]);
    assert!(list.entries.iter().all(|entry| entry.missing.is_none()));
    let (_, junk) = parse_list("S-1.1 # a note\nnot an id\n");
    assert_eq!(
        junk,
        ["not-yet-built.txt line 2 is not an ID: \"not an id\""]
    );
}

#[test]
fn a_missing_spec_checkout_fails_clearly() {
    let fixture = Fixture::new("no-spec");
    let root = fixture.root().join("gateway-v2");
    let problem = spec_dir(&root).unwrap_err();
    assert!(
        problem.starts_with("the spec checkout is missing"),
        "{problem}"
    );
    assert!(problem.contains("gateway-spec"), "{problem}");
}

#[test]
fn fails_for_a_test_name_with_a_leading_zero() {
    let found = problems(
        &["C-1.1", "S-1.1"],
        &["c1_01_x", "s01_1_y"],
        &["C-1.1", "S-1.1"],
        COMMIT,
    );
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].contains("`c1_01_x` (t.rs:1)"), "{found:?}");
    assert!(
        found.iter().all(|p| p.contains("leading zero")),
        "{found:?}"
    );
}

fn git(dir: &std::path::Path, args: &[&str]) {
    let status = std::process::Command::new("git")
        .args(["-c", "core.autocrlf=false"])
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdout(std::process::Stdio::null())
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

#[test]
fn a_spec_checkout_with_uncommitted_changes_fails() {
    let fixture = Fixture::new("dirty-spec");
    git(fixture.root(), &["init", "--quiet"]);
    super::spec_unchanged(fixture.root()).unwrap();
    fixture.write("SPEC.md", "### S-1.1 x\n");
    git(fixture.root(), &["add", "SPEC.md"]);
    let problem = super::spec_unchanged(fixture.root()).unwrap_err();
    assert!(problem.contains("uncommitted changes"), "{problem}");
    assert!(problem.contains("SPEC.md"), "{problem}");
}

#[test]
fn browser_test_titles_count_as_tests() {
    let fixture = Fixture::new("coverage-web-titles");
    fixture
        .write("crates/a/src/lib.rs", "#[test]\nfn s1_1_rust() {}\n")
        .write(
            "web/tests/local.spec.ts",
            "import { test } from \"./harness/fixtures.ts\";\n\ntest(\"s20_9_rows_show_names\", async () => {});\n",
        )
        .write("web/tests/harness/fixtures.ts", "test(\"s1_2_not_a_spec_file\", () => {});\n");
    let found: Vec<(String, String)> = super::workspace_tests(fixture.root())
        .unwrap()
        .into_iter()
        .map(|(test, place)| (test.name, place))
        .collect();
    assert_eq!(
        found,
        [
            ("s1_1_rust".to_owned(), "crates/a/src/lib.rs:2".to_owned()),
            (
                "s20_9_rows_show_names".to_owned(),
                "web/tests/local.spec.ts:3".to_owned()
            ),
        ]
    );
}

#[test]
fn check_runs_standalone_without_sibling_spec_and_requires_commit_header() {
    let fixture = Fixture::new("standalone-coverage");
    let repo = fixture.root().join("gateway-v2");
    fixture
        .write(
            "gateway-v2/crates/a/src/lib.rs",
            "#[test]\nfn s1_1_ok() {}\n",
        )
        .write(
            "gateway-v2/not-yet-built.txt",
            &format!("# spec commit: {COMMIT}\nS-1.2\n"),
        );
    let ok = super::check(&repo);
    assert!(ok.is_empty(), "{ok:?}");

    fixture.write("gateway-v2/not-yet-built.txt", "S-1.2\n");
    let missing_commit = super::check(&repo);
    assert_eq!(
        missing_commit,
        ["not-yet-built.txt does not record a spec commit"]
    );
}

#[test]
fn check_enforces_spec_commit_and_clean_tree_when_sibling_spec_is_present() {
    let fixture = Fixture::new("sibling-spec-drift");
    let spec = fixture.root().join("gateway-spec");
    let repo = fixture.root().join("gateway-v2");
    std::fs::create_dir_all(&spec).unwrap();
    git(&spec, &["init", "--quiet"]);
    git(&spec, &["config", "user.email", "test@example.com"]);
    git(&spec, &["config", "user.name", "Test"]);
    fixture
        .write("gateway-spec/SPEC.md", "### S-1.1 First\n### S-1.2 Added\n")
        .write("gateway-spec/COMPATIBILITY.md", "")
        .write("gateway-spec/ENHANCEMENTS.md", "")
        .write(
            "gateway-v2/crates/a/src/lib.rs",
            "#[test]\nfn s1_1_ok() {}\n",
        )
        .write(
            "gateway-v2/not-yet-built.txt",
            &format!("# spec commit: {COMMIT}\n"),
        );
    git(
        &spec,
        &["add", "SPEC.md", "COMPATIBILITY.md", "ENHANCEMENTS.md"],
    );
    git(&spec, &["commit", "--quiet", "-m", "init"]);

    let drift = super::check(&repo);
    assert!(
        drift
            .iter()
            .any(|p| p.contains("the spec checkout is at commit")),
        "{drift:?}"
    );
    assert!(
        drift.iter().any(|p| p.starts_with("S-1.2 has no test")),
        "{drift:?}"
    );
}
