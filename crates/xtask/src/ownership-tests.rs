use std::fmt::Write as _;

use super::check;
use crate::fixture::Fixture;

const GATE: &str = "pub(crate) struct Gate {\n    /// The port.\n    pub(crate) port: u16,\n    /// The key.\n    pub(crate) key: ApiKey,\n}\n";

fn document(fields: &[&str], files: &[&str]) -> String {
    let mut text =
        String::from("# State\n\n## Table A: the fields\n\n| Field | Owner |\n|---|---|\n");
    for field in fields {
        writeln!(text, "| `{field}` | somewhere |").unwrap();
    }
    text.push_str("\n## Table B: the files\n\n| File | Lock |\n|---|---|\n");
    for file in files {
        writeln!(text, "| `{file}` | a lock |").unwrap();
    }
    text.push_str("\n## Later\n\n| `ignored` | row |\n");
    text
}

fn home(name: &str, fields: &[&str], files: &[&str]) -> Fixture {
    let fixture = Fixture::new(name);
    fixture
        .write("crates/gateway/src/http/gate.rs", GATE)
        .write("STATE-OWNERSHIP.md", &document(fields, files))
        .write(
            "crates/gateway/src/a/save.rs",
            "// safe_write::replace(a, b) in a comment\nfn f() { crate::settings::safe_write::replace(p, b); }\n",
        )
        .write("crates/gateway/src/a/save-tests.rs", "fn t() { safe_write::replace(p, b); }\n")
        .write("crates/gateway/src/a/other.rs", "fn g() {}\n");
    fixture
}

#[test]
fn matching_tables_pass() {
    let fixture = home("own_pass", &["port", "key"], &["a/save.rs"]);
    assert_eq!(check(fixture.root()), Vec::<String>::new());
}

#[test]
fn a_gate_field_missing_from_table_a_fails() {
    let fixture = home("own_missing_field", &["port"], &["a/save.rs"]);
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`key`") && problems[0].contains("Table A"));
}

#[test]
fn a_table_a_field_gate_lacks_fails() {
    let fixture = home("own_extra_field", &["port", "key", "gone"], &["a/save.rs"]);
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("`gone`") && problems[0].contains("no longer"));
}

#[test]
fn a_writer_missing_from_table_b_fails() {
    let fixture = home("own_missing_writer", &["port", "key"], &[]);
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("a/save.rs") && problems[0].contains("Table B"));
}

#[test]
fn a_table_b_file_that_no_longer_writes_fails() {
    let fixture = home(
        "own_stale_writer",
        &["port", "key"],
        &["a/save.rs", "a/other.rs"],
    );
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("a/other.rs") && problems[0].contains("no longer"));
}

#[test]
fn test_files_and_comments_do_not_count_as_writers() {
    let fixture = home("own_tests_skipped", &["port", "key"], &["a/save.rs"]);
    fixture.write(
        "crates/gateway/src/a/test_home.rs",
        "fn h() { safe_write::replace(p, b); }\n",
    );
    assert_eq!(check(fixture.root()), Vec::<String>::new());
}

#[test]
fn a_missing_document_fails_plainly() {
    let fixture = Fixture::new("own_no_doc");
    fixture.write("crates/gateway/src/http/gate.rs", GATE);
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("STATE-OWNERSHIP.md"));
}

/// A fixture whose extra file `a/extra.rs` holds `code`, listed nowhere.
fn with_extra(name: &str, code: &str) -> Vec<String> {
    let fixture = home(name, &["port", "key"], &["a/save.rs"]);
    fixture.write("crates/gateway/src/a/extra.rs", code);
    check(fixture.root())
}

fn assert_extra_is_a_writer(name: &str, code: &str) {
    let problems = with_extra(name, code);
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("a/extra.rs") && problems[0].contains("Table B"));
}

#[test]
fn a_use_line_naming_a_writer_counts() {
    assert_extra_is_a_writer("own_use", "use super::safe_write::replace_private;\n");
}

#[test]
fn a_use_group_naming_a_writer_counts() {
    assert_extra_is_a_writer(
        "own_group",
        "use crate::settings::safe_write::{self, link_new};\n",
    );
}

#[test]
fn a_use_rename_of_a_writer_counts() {
    assert_extra_is_a_writer(
        "own_rename",
        "use crate::settings::safe_write::{\n    create_new as make,\n};\n",
    );
}

#[test]
fn a_call_split_across_lines_counts() {
    assert_extra_is_a_writer(
        "own_split",
        "fn f() {\n    crate::settings::safe_write::\n        replace(p, b);\n}\n",
    );
}

#[test]
fn a_use_of_the_module_alone_does_not_count() {
    let problems = with_extra("own_module_only", "use super::safe_write;\n");
    assert_eq!(problems, Vec::<String>::new());
    let save_only = with_extra(
        "own_save_only",
        "use gateway_platform::{Secrets, atomic_save};\nfn f() { atomic_save(p, b); }\n",
    );
    assert_eq!(save_only, Vec::<String>::new());
}

#[test]
fn atomic_write_call_counts_as_a_writer() {
    assert_extra_is_a_writer(
        "own_atomic_write",
        "fn f() { gateway_platform::atomic_write::replace(p, b); }\n",
    );
    assert_extra_is_a_writer(
        "own_root_write_atomic",
        "fn f() { gateway_platform::write_atomic(p, b, opts); }\n",
    );
    assert_extra_is_a_writer(
        "own_root_use_group",
        "use gateway_platform::{Secrets, write_atomic};\n",
    );
    assert_extra_is_a_writer(
        "own_root_atomic_replace",
        "use gateway_platform::atomic_replace;\n",
    );
    assert_extra_is_a_writer(
        "own_alias_write_atomic",
        "use gateway_platform as gp;\nfn f() { gp::write_atomic(p, b, opts); }\n",
    );
    assert_extra_is_a_writer(
        "own_glob_write_atomic",
        "use gateway_platform::*;\nfn f() { write_atomic(p, b, opts); }\n",
    );
}

#[test]
fn gate_fields_of_any_visibility_count() {
    let fixture = Fixture::new("own_visibility");
    fixture
        .write(
            "crates/gateway/src/http/gate.rs",
            "pub(crate) struct Gate {\n    pub a: u8,\n    pub(super) b: crate::X<\n        crate::Y,\n    >,\n    c: u8,\n    pub(crate) d: u8,\n}\n",
        )
        .write(
            "STATE-OWNERSHIP.md",
            &document(&["a", "b", "c", "d"], &[]),
        );
    assert_eq!(check(fixture.root()), Vec::<String>::new());
}
