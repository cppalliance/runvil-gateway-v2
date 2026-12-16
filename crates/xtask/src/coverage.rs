//! The ID check (R-36): every ID the spec defines has a test naming it or a
//! line in `not-yet-built.txt`; tests and the list name only IDs that exist.
//! A plain line is an ID with no test, so its ID may not be tested. A line
//! `<ID>  partly built: <what is missing>` is an ID that has a test but is
//! only partly built (the owner's rule, 2026-11-18): its ID must be tested
//! and the line must say what is missing; it goes only when the ID is fully
//! built. The list's header records the spec commit it was checked against.
//! An ID whose heading ends with `(removed)` is skipped (R-36, DECISIONS.md
//! D-132): it needs no test and no line, and a test or a line naming it
//! fails the check.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;

use crate::ids::{DOCUMENTS, Id, TestFn, defined_ids, ids_in_name, test_functions};
use crate::ts::{test_titles, ts_tokens};
use crate::web::files_ending;
use crate::workspace::{read, rust_files, shown};

/// The list's file name, at the workspace root.
pub(crate) const LIST_FILE: &str = "not-yet-built.txt";

/// The header line that records the spec commit.
const COMMIT_LINE: &str = "# spec commit: ";

/// What follows the ID on a partly built line.
const PARTLY_BUILT: &str = "partly built:";

/// The fixed header text above the commit line.
const HEADER: &str = "\
# IDs the spec defines that are not fully built (REQUIREMENTS R-35, R-36).
# A plain line is an ID that has no test yet. A line written
#   <ID>  partly built: <what is still missing>
# is an ID that has a test but is only partly built. It stays until the ID is
# fully built, then the line goes (the owner's rule, 2026-11-18).
# The ID check (cargo test -p xtask) fails when a spec ID has neither a test
# naming it nor a line here; when a test or a line names an ID the spec does
# not define; when an ID is listed twice; when a plain line's ID has a test;
# and when a partly built line's ID has no test or the line does not say what
# is missing. An ID the spec marks `(removed)` needs neither; a test or a line
# naming one fails. The list only shrinks, and is empty before the final
# release.
# When the spec moves on, review the IDs it added or changed, list the new
# ones that are not fully built, and record the new commit below.
";

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// The listed ID.
    pub(crate) id: Id,
    /// Its 1-based line.
    pub(crate) line: usize,
    /// On a partly built line, what is still missing; `None` on a plain
    /// line.
    pub(crate) missing: Option<String>,
}

/// The parsed list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct List {
    /// The spec commit recorded in the header.
    pub(crate) commit: Option<String>,
    /// Each listed ID.
    pub(crate) entries: Vec<Entry>,
}

/// Reads the list; lines that are neither an ID nor a partly built line
/// are reported, and so are partly built lines that do not say what is
/// missing.
pub(crate) fn parse_list(text: &str) -> (List, Vec<String>) {
    let mut problems = Vec::new();
    let mut list = List {
        commit: None,
        entries: Vec::new(),
    };
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if let Some(commit) = line.strip_prefix(COMMIT_LINE) {
            if list.commit.is_some() {
                problems.push(format!(
                    "{LIST_FILE} line {number} records a second spec commit"
                ));
            }
            list.commit = Some(commit.trim().to_owned());
            continue;
        }
        let entry = line.split_once('#').map_or(line, |(code, _)| code).trim();
        if entry.is_empty() {
            continue;
        }
        let (first, rest) = entry
            .split_once(char::is_whitespace)
            .map_or((entry, ""), |(first, rest)| (first, rest.trim()));
        let Some(id) = Id::parse(first) else {
            problems.push(format!("{LIST_FILE} line {number} is not an ID: {entry:?}"));
            continue;
        };
        let missing = if rest.is_empty() {
            None
        } else if let Some(missing) = rest.strip_prefix(PARTLY_BUILT) {
            let missing = missing.trim();
            if missing.is_empty() {
                problems.push(format!(
                    "{LIST_FILE} line {number} marks {id} partly built but does not say what is missing"
                ));
            }
            Some(missing.to_owned())
        } else {
            problems.push(format!(
                "{LIST_FILE} line {number}: after {id} expected `{PARTLY_BUILT} <what is missing>` or nothing, found {rest:?}"
            ));
            continue;
        };
        list.entries.push(Entry {
            id,
            line: number,
            missing,
        });
    }
    (list, problems)
}

/// The list's text for `commit` and `ids`.
pub(crate) fn render_list(commit: &str, ids: &BTreeSet<Id>) -> String {
    let mut text = format!("{HEADER}{COMMIT_LINE}{commit}\n\n");
    for id in ids {
        let _ = writeln!(text, "{id}");
    }
    text
}

/// Every test function in the workspace, with where it is: the Rust tests
/// under `crates/`, and the browser tests' titles in `web/tests/*.spec.ts`.
pub(crate) fn workspace_tests(root: &Path) -> Result<Vec<(TestFn, String)>, String> {
    let mut found = Vec::new();
    for path in rust_files(&root.join("crates"))? {
        let text = read(&path)?;
        for test in test_functions(&text) {
            let place = format!("{}:{}", shown(root, &path), test.line);
            found.push((test, place));
        }
    }
    let web_tests = root.join("web").join("tests");
    if web_tests.is_dir() {
        for path in files_ending(&web_tests, ".spec.ts")? {
            let text = read(&path)?;
            for (name, line) in test_titles(&ts_tokens(&text)) {
                let place = format!("{}:{line}", shown(root, &path));
                found.push((TestFn { name, line }, place));
            }
        }
    }
    Ok(found)
}

/// The IDs the spec defines.
#[derive(Debug, Default)]
pub(crate) struct SpecIds {
    /// The IDs in force.
    pub(crate) defined: BTreeSet<Id>,
    /// The IDs marked `(removed)`, which the check skips (R-36).
    pub(crate) removed: BTreeSet<Id>,
}

/// Every ID the spec at `spec_dir` defines.
pub(crate) fn spec_ids(spec_dir: &Path) -> Result<SpecIds, String> {
    let mut all = SpecIds::default();
    for (document, letter) in DOCUMENTS {
        let text = read(&spec_dir.join(document))?;
        let found = defined_ids(document, letter, &text)?;
        all.defined.extend(found.live);
        all.removed.extend(found.removed);
    }
    Ok(all)
}

/// The commit the spec checkout is at.
pub(crate) fn spec_commit(spec_dir: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(spec_dir)
        .args(["rev-parse", "HEAD"])
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git cannot read the commit of {}: {}",
            spec_dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Fails when the spec checkout has uncommitted changes.
pub(crate) fn spec_unchanged(spec_dir: &Path) -> Result<(), String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(spec_dir)
        .args(["status", "--porcelain", "--untracked-files=no"])
        .output()
        .map_err(|error| format!("cannot run git: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "git cannot read the state of {}: {}",
            spec_dir.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let changes = String::from_utf8_lossy(&output.stdout);
    if changes.trim().is_empty() {
        return Ok(());
    }
    let files: Vec<&str> = changes
        .lines()
        .map(|line| line.get(3..).unwrap_or(line))
        .collect();
    Err(format!(
        "the spec checkout {} has uncommitted changes ({}): the ID check reads only a committed spec, so commit or undo them there",
        spec_dir.display(),
        files.join(", ")
    ))
}

/// The spec checkout beside the workspace, or why it cannot be used.
pub(crate) fn spec_dir(root: &Path) -> Result<std::path::PathBuf, String> {
    let dir = root
        .parent()
        .map(|parent| parent.join("gateway-spec"))
        .ok_or_else(|| format!("{} has no parent folder", root.display()))?;
    if dir.join("SPEC.md").is_file() {
        Ok(dir)
    } else {
        Err(format!(
            "the spec checkout is missing: no SPEC.md in {}. The ID check reads the IDs from it; clone cppalliance/gateway-spec there",
            dir.display()
        ))
    }
}

/// What the comparison works on.
#[derive(Debug)]
pub(crate) struct Inputs<'a> {
    /// The IDs the spec defines, without the removed ones.
    pub(crate) defined: &'a BTreeSet<Id>,
    /// The IDs the spec marks removed.
    pub(crate) removed: &'a BTreeSet<Id>,
    /// The commit the spec checkout is at.
    pub(crate) commit: &'a str,
    /// The test functions and where they are.
    pub(crate) tests: &'a [(TestFn, String)],
    /// The list.
    pub(crate) list: &'a List,
}

/// Compares the spec, the tests and the list.
pub(crate) fn compare(inputs: &Inputs<'_>) -> Vec<String> {
    let mut problems = Vec::new();
    match inputs.list.commit.as_deref() {
        None => problems.push(format!("{LIST_FILE} does not record a spec commit")),
        Some(recorded) if recorded != inputs.commit => problems.push(format!(
            "the spec checkout is at commit {}, but {LIST_FILE} was checked against {recorded}: review the IDs the spec added or changed since, update {LIST_FILE}, then record the new commit in its header",
            inputs.commit
        )),
        Some(_) => {}
    }
    let mut tested: BTreeMap<Id, Vec<String>> = BTreeMap::new();
    for (test, place) in inputs.tests {
        let ids = match ids_in_name(&test.name) {
            Ok(ids) => ids,
            Err(why) => {
                problems.push(format!(
                    "test `{}` ({place}) names an ID wrongly: {why}",
                    test.name
                ));
                continue;
            }
        };
        for id in ids {
            if inputs.defined.contains(&id) {
                tested
                    .entry(id)
                    .or_default()
                    .push(format!("`{}` ({place})", test.name));
            } else if inputs.removed.contains(&id) {
                problems.push(format!(
                    "test `{}` ({place}) names {id}, which the spec marks removed: rename or remove the test",
                    test.name
                ));
            } else {
                problems.push(format!(
                    "test `{}` ({place}) names {id}, which the spec does not define",
                    test.name
                ));
            }
        }
    }
    let mut listed: BTreeMap<Id, usize> = BTreeMap::new();
    for Entry { id, line, missing } in &inputs.list.entries {
        if let Some(first) = listed.insert(*id, *line) {
            problems.push(format!(
                "{LIST_FILE} lists {id} twice (lines {first} and {line})"
            ));
        }
        if inputs.removed.contains(id) {
            problems.push(format!(
                "{LIST_FILE} line {line} lists {id}, which the spec marks removed: remove the line"
            ));
            continue;
        }
        if !inputs.defined.contains(id) {
            problems.push(format!(
                "{LIST_FILE} line {line} lists {id}, which the spec does not define"
            ));
            continue;
        }
        match (tested.get(id), missing) {
            (Some(tests), None) => problems.push(format!(
                "{id} is tested by {} and still listed in {LIST_FILE} (line {line}): remove the line if {id} is fully built, or write it `{id}  {PARTLY_BUILT} <what is missing>`",
                tests.join(", ")
            )),
            (None, Some(_)) => problems.push(format!(
                "{LIST_FILE} line {line} marks {id} partly built, but no test names it: write a test whose name starts with {}, or make the line just `{id}`",
                id.test_prefix()
            )),
            _ => {}
        }
    }
    for id in inputs.defined {
        if !tested.contains_key(id) && !listed.contains_key(id) {
            problems.push(format!(
                "{id} has no test and is not listed in {LIST_FILE}: write a test whose name starts with {}, or list it",
                id.test_prefix()
            ));
        }
    }
    problems
}

/// Runs the ID check on the workspace at `root`.
pub(crate) fn check(root: &Path) -> Vec<String> {
    match gather(root) {
        Ok(problems) => problems,
        Err(problem) => vec![problem],
    }
}

fn gather(root: &Path) -> Result<Vec<String>, String> {
    let tests = workspace_tests(root)?;
    let (list, mut problems) = parse_list(&read(&root.join(LIST_FILE))?);
    let sibling_exists = root
        .parent()
        .is_some_and(|parent| parent.join("gateway-spec").exists());
    if sibling_exists {
        let spec = spec_dir(root)?;
        spec_unchanged(&spec)?;
        let ids = spec_ids(&spec)?;
        let commit = spec_commit(&spec)?;
        problems.extend(compare(&Inputs {
            defined: &ids.defined,
            removed: &ids.removed,
            commit: &commit,
            tests: &tests,
            list: &list,
        }));
    } else {
        problems.extend(standalone_compare(&tests, &list));
    }
    Ok(problems)
}

fn standalone_compare(tests: &[(TestFn, String)], list: &List) -> Vec<String> {
    let mut problems = Vec::new();
    if list.commit.is_none() {
        problems.push(format!("{LIST_FILE} does not record a spec commit"));
    }
    let mut tested: BTreeMap<Id, Vec<String>> = BTreeMap::new();
    for (test, place) in tests {
        match ids_in_name(&test.name) {
            Ok(ids) => {
                for id in ids {
                    tested
                        .entry(id)
                        .or_default()
                        .push(format!("`{}` ({place})", test.name));
                }
            }
            Err(why) => problems.push(format!(
                "test `{}` ({place}) names an ID wrongly: {why}",
                test.name
            )),
        }
    }
    let mut listed: BTreeMap<Id, usize> = BTreeMap::new();
    for Entry { id, line, missing } in &list.entries {
        if let Some(first) = listed.insert(*id, *line) {
            problems.push(format!(
                "{LIST_FILE} lists {id} twice (lines {first} and {line})"
            ));
        }
        match (tested.get(id), missing) {
            (Some(found), None) => problems.push(format!(
                "{id} is tested by {} and still listed in {LIST_FILE} (line {line})",
                found.join(", ")
            )),
            (None, Some(_)) => problems.push(format!(
                "{LIST_FILE} line {line} marks {id} partly built, but no test names it"
            )),
            _ => {}
        }
    }
    problems
}

/// Writes the first `not-yet-built.txt`: every defined ID no test names.
/// Refuses to replace an existing list, which may only shrink.
pub(crate) fn init(root: &Path) -> Result<String, String> {
    let path = root.join(LIST_FILE);
    if path.exists() {
        return Err(format!(
            "{} exists already; it may only shrink",
            path.display()
        ));
    }
    let spec = spec_dir(root)?;
    spec_unchanged(&spec)?;
    let mut ids = spec_ids(&spec)?.defined;
    for (test, _) in workspace_tests(root)? {
        for id in ids_in_name(&test.name).unwrap_or_default() {
            ids.remove(&id);
        }
    }
    let commit = spec_commit(&spec)?;
    std::fs::write(&path, render_list(&commit, &ids))
        .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    Ok(format!("wrote {} with {} IDs", path.display(), ids.len()))
}

#[cfg(test)]
#[path = "coverage-tests.rs"]
mod tests;
