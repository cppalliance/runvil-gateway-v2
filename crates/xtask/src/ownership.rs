//! State ownership (STATE-OWNERSHIP.md, sprint 23): the document lists
//! every field of `Gate` (Table A) and every file of the Gateway that
//! writes through `safe_write` (Table B). The check fails, in plain
//! words, when either list is out of step with the code.
//!
//! - Table A names exactly the fields of `Gate` (`http/gate.rs`).
//! - Table B names exactly the non-test files under `crates/gateway/src`
//!   that call an atomic writer in `gateway_platform`; test files (`-tests.rs`,
//!   `test_*.rs`) and comment lines do not count.

use std::collections::BTreeSet;
use std::path::Path;

use crate::workspace::{read, rust_files};

/// The document, from the workspace root.
const DOCUMENT: &str = "STATE-OWNERSHIP.md";

/// The Gateway's sources, from the workspace root.
const SOURCES: &str = "crates/gateway/src";

/// Where `Gate` is.
const GATE: &str = "crates/gateway/src/http/gate.rs";

/// The Table B writers in `gateway_platform` / `safe_write` (`atomic_save` is
/// for area-owned discovery/record/mark files outside Table B).
const WRITERS: &[&str] = &[
    "write_atomic",
    "atomic_replace",
    "atomic_replace_private",
    "atomic_create_new",
    "atomic_link_new",
    "replace",
    "create_new",
    "temp_beside",
    "link_new",
];

/// The fields of `Gate` in `text`, whatever their visibility.
fn gate_fields(text: &str) -> BTreeSet<String> {
    let mut fields = BTreeSet::new();
    let mut inside = false;
    for line in text.lines() {
        let line = line.trim_start();
        if line.starts_with("pub(crate) struct Gate {") {
            inside = true;
        } else if inside && line.starts_with('}') {
            break;
        } else if inside && !line.starts_with("//") && !line.starts_with("#[") {
            let rest = match line.strip_prefix("pub") {
                Some(after) if after.starts_with('(') => after.split_once(')').map_or("", |s| s.1),
                Some(after) => after,
                None => line,
            };
            if let Some((name, tail)) = rest.split_once(':')
                && !tail.starts_with(':')
                && !name.trim().is_empty()
                && name.trim().chars().all(|c| c.is_alphanumeric() || c == '_')
            {
                fields.insert(name.trim().to_owned());
            }
        }
    }
    fields
}

/// The backticked first cells of the table rows under the heading that
/// starts with `heading`, up to the next heading.
fn first_cells(document: &str, heading: &str) -> BTreeSet<String> {
    let mut cells = BTreeSet::new();
    let mut inside = false;
    for line in document.lines() {
        if line.starts_with('#') {
            inside = line
                .trim_start_matches('#')
                .trim_start()
                .starts_with(heading);
        } else if inside
            && line.starts_with('|')
            && let Some(cell) = line.trim_start_matches('|').split('|').next()
            && let Some(name) = cell
                .trim()
                .strip_prefix('`')
                .and_then(|c| c.strip_suffix('`'))
        {
            cells.insert(name.to_owned());
        }
    }
    cells
}

/// Whether `text` (a non-test source file) calls or imports a writer: a
/// call or a `use` line (a name, a `{…}` list, an `as` rename), on one line
/// or split across lines.
fn writes(text: &str) -> bool {
    let stripped: String = text
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join(" ");
    let mut aliases = vec![
        "gateway_platform::".to_owned(),
        "safe_write::".to_owned(),
        "atomic_write::".to_owned(),
    ];
    for segment in stripped.split("gateway_platform as ").skip(1) {
        let alias: String = segment
            .trim_start()
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        if !alias.is_empty() {
            aliases.push(format!("{alias}::"));
        }
    }
    let code: String = stripped.split_whitespace().collect();
    let named = |names: &str| {
        names
            .split(',')
            .any(|name| WRITERS.iter().any(|writer| name.starts_with(writer)))
    };
    let glob_use = code.contains("gateway_platform::*")
        && WRITERS
            .iter()
            .any(|writer| code.contains(&format!("{writer}(")));
    code.contains("settings::create_new(")
        || glob_use
        || aliases.iter().any(|module| {
            code.split(module.as_str()).skip(1).any(|after| {
                after.strip_prefix('{').map_or_else(
                    || named(after.split(',').next().unwrap_or("")),
                    |group| named(group.split('}').next().unwrap_or("")),
                )
            })
        })
}

/// The sources that write, as paths under the Gateway's `src`.
fn writers(root: &Path) -> Result<BTreeSet<String>, String> {
    let src = root.join(SOURCES);
    let mut found = BTreeSet::new();
    for path in rust_files(&src)? {
        let relative = path
            .strip_prefix(&src)
            .unwrap_or(&path)
            .to_string_lossy()
            .replace('\\', "/");
        let name = relative.rsplit('/').next().unwrap_or(&relative);
        let test = name.ends_with("-tests.rs") || name.starts_with("test_");
        if !test && writes(&read(&path)?) {
            found.insert(relative);
        }
    }
    Ok(found)
}

/// What differs between `listed` and `actual`: a plain line for each.
fn differences(
    listed: &BTreeSet<String>,
    actual: &BTreeSet<String>,
    table: &str,
    what: &str,
    action: &str,
) -> Vec<String> {
    let mut problems = Vec::new();
    for name in actual.difference(listed) {
        problems.push(format!(
            "{DOCUMENT}: {what} `{name}` is {action}, but {table} does not list it; add a row saying who owns it"
        ));
    }
    for name in listed.difference(actual) {
        problems.push(format!(
            "{DOCUMENT}: {table} lists `{name}`, which is no longer {action}; remove or fix the row"
        ));
    }
    problems
}

/// What is out of step between `Gate`, the writers and the document.
pub(crate) fn check(root: &Path) -> Vec<String> {
    let document = match read(&root.join(DOCUMENT)) {
        Ok(text) => text,
        Err(problem) => return vec![problem],
    };
    let gate = match read(&root.join(GATE)) {
        Ok(text) => text,
        Err(problem) => return vec![problem],
    };
    let files = match writers(root) {
        Ok(files) => files,
        Err(problem) => return vec![problem],
    };
    let mut problems = differences(
        &first_cells(&document, "Table A"),
        &gate_fields(&gate),
        "Table A",
        "the Gate field",
        "a field of Gate",
    );
    problems.extend(differences(
        &first_cells(&document, "Table B"),
        &files,
        "Table B",
        "the file",
        "a file that writes through safe_write",
    ));
    problems
}

#[cfg(test)]
#[path = "ownership-tests.rs"]
mod tests;
