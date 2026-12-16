//! How `.env` is read (S-2.3): dotenvy's rules (OVERNIGHT-DECISIONS.md 88
//! and 139), the file's line numbers in its problems, and a byte-order mark.

use super::DotEnv;
use super::parse;
use std::path::Path;
/// `text` read as `.env`.
fn read(text: &str) -> DotEnv {
    parse(Path::new(".env"), text)
}

/// The values of `text`, which must have no problems.
fn values(text: &str) -> Vec<(String, String)> {
    let read = read(text);
    assert!(read.problems.is_empty(), "{text:?}: {:?}", read.problems);
    read.values
}

/// One value named `name`.
fn pair(name: &str, value: &str) -> (String, String) {
    (name.to_owned(), value.to_owned())
}

/// The problem for line `line`.
fn problem(line: usize) -> String {
    format!(".env (.env) line {line}: expected NAME=value")
}

#[test]
fn s2_3_a_note_after_a_value_is_dropped_but_a_hash_inside_it_is_kept() {
    assert_eq!(
        values("A=value # note\nB=v#x\nC=\"quoted # kept\" # dropped\n"),
        [
            pair("A", "value"),
            pair("B", "v#x"),
            pair("C", "quoted # kept")
        ]
    );
}

#[test]
fn s2_3_names_inside_dot_env_values_are_expanded_except_in_single_quotes() {
    // The names are not set in the test's environment, so the file's own
    // earlier values (and empty text for unknown names) are used.
    assert_eq!(
        values(
            "GATEWAY_DOTENV_TEST_A=one\n\
             B=${GATEWAY_DOTENV_TEST_A}-two\n\
             C='${GATEWAY_DOTENV_TEST_A}'\n\
             D=\"${GATEWAY_DOTENV_TEST_UNSET}x\"\n\
             E=\\$5\n"
        ),
        [
            pair("GATEWAY_DOTENV_TEST_A", "one"),
            pair("B", "one-two"),
            pair("C", "${GATEWAY_DOTENV_TEST_A}"),
            pair("D", "x"),
            pair("E", "$5"),
        ]
    );
}

#[test]
fn s2_3_escapes_work_in_double_quotes_and_not_in_single_quotes() {
    assert_eq!(
        values("A=\"say \\\"hi\\\"\\n\"\nB='C:\\Users\\me'\nC=\"back\\\\slash\"\n"),
        [
            pair("A", "say \"hi\"\n"),
            pair("B", r"C:\Users\me"),
            pair("C", r"back\slash"),
        ]
    );
}

#[test]
fn s2_3_unquoted_spaces_and_unknown_escapes_are_problems_naming_the_line() {
    let read = read("OK=1\nA=two words\nB=C:\\Users\\me\n\nC=\"never closed\n");
    assert_eq!(read.values, [pair("OK", "1")]);
    assert_eq!(read.problems, [problem(2), problem(3), problem(5)]);
}

#[test]
fn s2_3_a_quoted_value_may_span_lines_and_later_lines_keep_their_numbers() {
    let read = read("A=\"one\ntwo\"\nB=1\nbad line\nC=\"x\ny\" z\n");
    assert_eq!(read.values, [pair("A", "one\ntwo"), pair("B", "1")]);
    // `bad line` is line 4; the value starting on line 5 is refused there.
    assert_eq!(read.problems, [problem(4), problem(5)]);
}

#[test]
fn s2_3_a_line_longer_than_dotenvy_s_buffer_keeps_the_numbers_right() {
    let long = "x".repeat(20_000);
    let read = read(&format!("A={long}\nbad\nB=1\n"));
    assert_eq!(read.values, [pair("A", &long), pair("B", "1")]);
    assert_eq!(read.problems, [problem(2)]);
}

#[test]
fn s2_3_windows_line_ends_export_and_a_last_line_without_a_line_end_are_read() {
    assert_eq!(
        values("export A=1\r\nB = 2 \r\n  C=3 "),
        [pair("A", "1"), pair("B", "2"), pair("C", "3")]
    );
}

#[test]
fn s2_3_a_value_holding_nul_is_a_problem() {
    let read = read("A=1\nB=x\0y\n");
    assert_eq!(read.values, [pair("A", "1")]);
    assert_eq!(read.problems, [problem(2)]);
}

#[test]
fn s2_3_a_byte_order_mark_is_skipped_even_before_a_bad_line() {
    let read = read("\u{feff}bad\nA=1\n");
    assert_eq!(read.values, [pair("A", "1")]);
    assert_eq!(read.problems, [problem(1)]);
}
