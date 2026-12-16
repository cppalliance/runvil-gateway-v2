//! The checks on the committed OpenAPI document `docs/openapi.json`
//! (E-2.2, E-2.5): every operation has a unique snake_case name, a
//! description, a tag, an example request when it takes a body, an example
//! for each answer with a body, and its marks; and the page's generated
//! types (`web/src/types`) are what [`crate::ts_gen`] makes from it.

use std::fs;
use std::path::Path;

use serde_json::Value;

use crate::ts_gen;

/// The committed document, under the repository root.
pub(crate) const DOCUMENT: &str = "docs/openapi.json";

/// The committed settings schema (E-2.3), under the repository root.
pub(crate) const SCHEMA: &str = "docs/config.schema.json";

/// The values `x-applies` may have (E-2.2).
const APPLIES: [&str; 3] = ["none", "staged", "at_once"];

/// The values `x-scope` may have (E-2.2, E-1.18).
const SCOPES: [&str; 4] = ["none", "read", "stage", "admin"];

/// The committed document, read.
///
/// # Errors
///
/// When it cannot be read or is not JSON.
pub(crate) fn committed(root: &Path) -> Result<Value, String> {
    let path = root.join(DOCUMENT);
    let text = fs::read_to_string(&path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&text).map_err(|error| format!("{DOCUMENT} is not JSON: {error}"))
}

/// Whether `name` is snake_case: lower-case letters and digits in words
/// joined by `_`, starting with a letter.
fn snake_case(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('_').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

/// The problems with one operation, named `what`.
fn operation_problems(what: &str, operation: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let description = operation
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    if description.trim().is_empty() {
        problems.push(format!("{what}: it has no description (E-2.2)"));
    }
    let tagged = operation
        .get("tags")
        .and_then(Value::as_array)
        .is_some_and(|tags| !tags.is_empty());
    if !tagged {
        problems.push(format!("{what}: it has no tag (E-2.2)"));
    }
    let applies = operation.get("x-applies").and_then(Value::as_str);
    if !applies.is_some_and(|applies| APPLIES.contains(&applies)) {
        problems.push(format!(
            "{what}: `x-applies` is not none, staged or at_once (E-2.2)"
        ));
    }
    let scope = operation.get("x-scope").and_then(Value::as_str);
    if !scope.is_some_and(|scope| SCOPES.contains(&scope)) {
        problems.push(format!(
            "{what}: `x-scope` is not none, read, stage or admin (E-2.2)"
        ));
    }
    for mark in ["x-restart", "x-destructive", "x-this-computer-only"] {
        if !operation.get(mark).is_some_and(Value::is_boolean) {
            problems.push(format!("{what}: `{mark}` is not true or false (E-2.2)"));
        }
    }
    if let Some(body) = operation.get("requestBody") {
        let examples = body
            .get("content")
            .and_then(Value::as_object)
            .is_some_and(|content| content.values().all(|media| media.get("example").is_some()));
        if !examples {
            problems.push(format!("{what}: its request body has no example (E-2.2)"));
        }
    }
    let responses = operation.get("responses").and_then(Value::as_object);
    let mut answered = false;
    for (status, response) in responses.into_iter().flatten() {
        if status == "default" {
            continue;
        }
        answered = true;
        if let Some(content) = response.get("content").and_then(Value::as_object) {
            for (media, body) in content {
                if body.get("example").is_none() {
                    problems.push(format!(
                        "{what}: its {status} {media} answer has no example (E-2.2)"
                    ));
                }
            }
        }
    }
    if !answered {
        problems.push(format!("{what}: it documents no answer (E-2.2)"));
    }
    problems
}

/// E-2.2's rules on every operation of `document`.
pub(crate) fn operations(document: &Value) -> Vec<String> {
    let Some(paths) = document.get("paths").and_then(Value::as_object) else {
        return vec![format!("{DOCUMENT} has no `paths`")];
    };
    let mut problems = Vec::new();
    let mut ids: Vec<&str> = Vec::new();
    for (path, item) in paths {
        for (method, operation) in item.as_object().into_iter().flatten() {
            let what = format!("{} {path}", method.to_ascii_uppercase());
            match operation.get("operationId").and_then(Value::as_str) {
                Some(id) if !snake_case(id) => {
                    problems.push(format!(
                        "{what}: its operationId `{id}` is not snake_case (E-2.2)"
                    ));
                }
                Some(id) if ids.contains(&id) => {
                    problems.push(format!(
                        "{what}: its operationId `{id}` is used twice (E-2.2)"
                    ));
                }
                Some(id) => ids.push(id),
                None => problems.push(format!("{what}: it has no operationId (E-2.2)")),
            }
            problems.extend(operation_problems(&what, operation));
        }
    }
    problems
}

/// Whether the generated folder in `root` holds exactly the files the
/// generator makes from the committed document (nothing extra, nothing
/// edited by hand).
pub(crate) fn page_types(root: &Path) -> Vec<String> {
    let made = match committed(root).and_then(|document| ts_gen::generate(&document)) {
        Ok(made) => made,
        Err(problem) => return vec![problem],
    };
    let mut problems = Vec::new();
    let folder = root.join(ts_gen::FOLDER);
    match fs::read_dir(&folder) {
        Ok(entries) => {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !made.iter().any(|(known, _)| *known == name) {
                    problems.push(format!(
                        "{}/{name} is not made by `cargo xtask docs`: the folder holds only generated files",
                        ts_gen::FOLDER
                    ));
                }
            }
        }
        Err(error) => problems.push(format!("cannot list {}: {error}", folder.display())),
    }
    for (name, text) in made {
        let path = folder.join(name);
        match fs::read_to_string(&path) {
            Ok(found) if found.replace("\r\n", "\n") == text => {}
            Ok(_) => problems.push(format!(
                "{}/{name} is not what `cargo xtask docs` makes from {DOCUMENT}: run it, and never edit the file by hand",
                ts_gen::FOLDER
            )),
            Err(error) => problems.push(format!("cannot read {}: {error}", path.display())),
        }
    }
    problems
}

/// Writes [`ts_gen::FOLDER`] from the committed [`DOCUMENT`].
///
/// # Errors
///
/// When [`DOCUMENT`] cannot be read or generated, or a file cannot be written.
pub(crate) fn write_types(root: &Path) -> Result<String, String> {
    let document = committed(root)?;
    let folder = root.join(ts_gen::FOLDER);
    fs::create_dir_all(&folder)
        .map_err(|error| format!("cannot make {}: {error}", folder.display()))?;
    for (name, text) in ts_gen::generate(&document)? {
        let path = folder.join(name);
        fs::write(&path, text)
            .map_err(|error| format!("cannot write {}: {error}", path.display()))?;
    }
    Ok(format!("wrote {}", ts_gen::FOLDER))
}

/// `cargo xtask docs`: fetches the document and the settings schema from
/// a test Gateway into [`DOCUMENT`] and [`SCHEMA`], then writes the page's
/// types from the document.
///
/// # Errors
///
/// When the Gateway cannot be built or asked, or a file cannot be written.
pub(crate) fn refresh(root: &Path) -> Result<String, String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let status = std::process::Command::new(cargo)
        .current_dir(root)
        .args([
            "run",
            "--locked",
            "--quiet",
            "-p",
            "gateway-conformance",
            "--bin",
            "openapi-snapshot",
            "--",
        ])
        .arg(root.join(DOCUMENT))
        .arg(root.join(SCHEMA))
        .status()
        .map_err(|error| format!("cannot run cargo: {error}"))?;
    if !status.success() {
        return Err(format!("openapi-snapshot failed ({status})"));
    }
    write_types(root)?;
    Ok(format!("wrote {DOCUMENT}, {SCHEMA} and {}", ts_gen::FOLDER))
}

#[cfg(test)]
#[path = "openapi_check-tests.rs"]
mod tests;
