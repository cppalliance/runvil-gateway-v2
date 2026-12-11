//! `cargo xtask web-check`: the page's own checks (PLAN-MVP2.md, milestone
//! 4.2 and "Page side"), on the TypeScript in `web/`.
//!
//! - Each screen or part is its own: a file outside a folder
//!   `src/screens/<name>/` or `src/parts/<name>/` never imports anything in
//!   it (the build's virtual entry imports each `register.ts`).
//! - Imports go one way: `src/core` never imports `src/services`
//!   (OVERNIGHT-DECISIONS.md, entry 2); the generated `src/types` imports
//!   nothing (`cargo xtask docs`).
//! - Every import is a relative path, a package named in `web/package.json`
//!   (or a subpath of one) or a `node:` module; any other form (`src/…`,
//!   `@/…`, `/…`) is refused, so the two rules above see every import.
//! - `registerScreen(…)` is called only in `src/screens/<name>/register.ts`
//!   and `registerPart(…)` only in `src/parts/<name>/register.ts`; each
//!   screen's `hash` is a plain string, and no two screens share one.
//! - Every test is guarded and run ([`crate::web_specs`]).
//! - The libraries ([`crate::web_licenses`]).
//! - `dist/` is what the build makes from the sources ([`crate::web_dist`]).

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};

use crate::ts::{calls, imports, property_text, renamed, ts_tokens};
use crate::workspace::{read, shown};

/// Folders under `web/` that hold no sources of the page's own.
const SKIPPED: &[&str] = &["node_modules", "dist", "test-results", "target"];

/// The folders under `web/src` whose sub-folders are screens or parts, with
/// the function each one's `register.ts` calls.
pub(crate) const KINDS: &[(&str, &str)] =
    &[("screens", "registerScreen"), ("parts", "registerPart")];

/// Every file under `dir` whose name ends with `suffix`, skipping
/// [`SKIPPED`] and hidden folders, in path order.
pub(crate) fn files_ending(dir: &Path, suffix: &str) -> Result<Vec<PathBuf>, String> {
    let mut found = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let entries = fs::read_dir(&folder)
            .map_err(|error| format!("cannot list {}: {error}", folder.display()))?;
        for entry in entries {
            let entry =
                entry.map_err(|error| format!("cannot list {}: {error}", folder.display()))?;
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            let kind = entry
                .file_type()
                .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
            if kind.is_dir() {
                if !SKIPPED.contains(&name.as_str()) && !name.starts_with('.') {
                    pending.push(path);
                }
            } else if kind.is_file() && name.ends_with(suffix) {
                found.push(path);
            }
        }
    }
    found.sort();
    Ok(found)
}

/// A TypeScript file of the page with its text.
#[derive(Debug, Clone)]
pub(crate) struct TsFile {
    /// The file.
    pub(crate) path: PathBuf,
    /// Its text.
    pub(crate) text: String,
}

/// Every `.ts` file under `web`.
pub(crate) fn ts_files(web: &Path) -> Result<Vec<TsFile>, String> {
    files_ending(web, ".ts")?
        .into_iter()
        .map(|path| read(&path).map(|text| TsFile { path, text }))
        .collect()
}

/// Script files in other languages, which the other checks would not read.
const OTHER_SCRIPTS: &[&str] = &[".js", ".mjs", ".cjs", ".jsx", ".mts", ".cts", ".tsx"];

/// The page's scripts, its build script and its tests are `.ts` files only
/// (R-91), so every rule here reads all of them.
pub(crate) fn only_typescript(root: &Path, web: &Path) -> Result<Vec<String>, String> {
    let mut problems = Vec::new();
    for path in files_ending(web, "")? {
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase());
        if name.is_some_and(|name| OTHER_SCRIPTS.iter().any(|ext| name.ends_with(ext))) {
            problems.push(format!(
                "{} is not TypeScript: the page's scripts are .ts files only (R-91)",
                shown(root, &path)
            ));
        }
    }
    Ok(problems)
}

/// `path` with `.` and `..` worked out, without touching the disk.
pub(crate) fn normalized(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// The screen or part folder (`web/src/screens/<name>`) `path` is in.
fn owner(web: &Path, path: &Path) -> Option<PathBuf> {
    let src = web.join("src");
    let inside = path.strip_prefix(&src).ok()?;
    let mut parts = inside.components();
    let kind = parts.next()?.as_os_str().to_string_lossy().into_owned();
    let name = parts.next()?;
    KINDS
        .iter()
        .any(|(folder, _)| *folder == kind)
        .then(|| src.join(kind).join(name))
}

/// No file outside a screen's or part's folder imports anything in it.
pub(crate) fn own_imports(root: &Path, web: &Path, files: &[TsFile]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files {
        let from = owner(web, &file.path);
        let folder = file.path.parent().unwrap_or(web);
        for (module, line) in imports(&ts_tokens(&file.text)) {
            if !module.starts_with('.') {
                continue;
            }
            let target = normalized(&folder.join(&module));
            if let Some(part) = owner(web, &target)
                && from.as_ref() != Some(&part)
            {
                problems.push(format!(
                    "{}:{line}: imports {module:?} from {}; only files in that folder may import it (the build imports its register.ts)",
                    shown(root, &file.path),
                    shown(root, &part)
                ));
            }
        }
    }
    problems
}

/// Imports go one way (OVERNIGHT-DECISIONS.md, entry 2): `core` (the base)
/// never uses `services`, the shared state; screens and parts use both; the
/// generated types in `types` (`cargo xtask docs`) import only each other.
/// (`core` and `services` reaching into a screen or part is refused by
/// [`own_imports`].)
pub(crate) fn layers(root: &Path, web: &Path, files: &[TsFile]) -> Vec<String> {
    let core = web.join("src").join("core");
    let services = web.join("src").join("services");
    let types = web.join("src").join("types");
    let mut problems = Vec::new();
    for file in files.iter().filter(|file| file.path.starts_with(&types)) {
        let folder = file.path.parent().unwrap_or(web);
        for (module, line) in imports(&ts_tokens(&file.text)) {
            // Only one another, in their own folder (`api.ts` and
            // `operations.ts`, split for the 500-line limit).
            let own = module.starts_with("./")
                && normalized(&folder.join(&module)).parent() == Some(types.as_path());
            if !own {
                problems.push(format!(
                    "{}:{line}: imports {module:?}; the generated types (`cargo xtask docs`) import only each other",
                    shown(root, &file.path)
                ));
            }
        }
    }
    for file in files.iter().filter(|file| file.path.starts_with(&core)) {
        let folder = file.path.parent().unwrap_or(web);
        for (module, line) in imports(&ts_tokens(&file.text)) {
            if module.starts_with('.') && normalized(&folder.join(&module)).starts_with(&services) {
                problems.push(format!(
                    "{}:{line}: imports {module:?}; imports go one way: core, then services, then screens and parts, so core never uses services",
                    shown(root, &file.path)
                ));
            }
        }
    }
    problems
}

/// The package names `web/package.json` lists (dependencies and
/// devDependencies).
fn listed_packages(web: &Path) -> Result<Vec<String>, String> {
    let text = read(&web.join("package.json"))?;
    let json: serde_json::Value = serde_json::from_str(&text)
        .map_err(|error| format!("web/package.json is not JSON: {error}"))?;
    Ok(["dependencies", "devDependencies"]
        .iter()
        .filter_map(|field| json.get(field).and_then(|table| table.as_object()))
        .flat_map(|table| table.keys().cloned())
        .collect())
}

/// Whether `module` is a package in `packages` (or a subpath of one).
fn is_listed_package(packages: &[String], module: &str) -> bool {
    packages.iter().any(|name| {
        module == name
            || module
                .strip_prefix(name.as_str())
                .is_some_and(|rest| rest.starts_with('/'))
    })
}

/// Every import is relative, a package `web/package.json` lists, or a
/// `node:` module; nothing else, so [`own_imports`] and [`layers`] see
/// every import the page makes.
pub(crate) fn foreign_imports(root: &Path, web: &Path, files: &[TsFile]) -> Vec<String> {
    let packages = match listed_packages(web) {
        Ok(packages) => packages,
        Err(problem) => return vec![problem],
    };
    let mut problems = Vec::new();
    for file in files {
        for (module, line) in imports(&ts_tokens(&file.text)) {
            if module.starts_with('.')
                || module.starts_with("node:")
                || is_listed_package(&packages, &module)
            {
                continue;
            }
            problems.push(format!(
                "{}:{line}: imports {module:?}; only relative paths, packages listed in web/package.json and node: modules may be imported",
                shown(root, &file.path)
            ));
        }
    }
    problems
}

/// Each screen and part of the page (`web/src`) signs up only from its own
/// `register.ts`, and no two screens share a hash.
pub(crate) fn registrations(root: &Path, web: &Path, files: &[TsFile]) -> Vec<String> {
    let mut problems = Vec::new();
    let mut hashes: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let page = web.join("src");
    // The browser tests call the registries to check them; they sign up
    // nothing in the page.
    for file in files.iter().filter(|file| file.path.starts_with(&page)) {
        let tokens = ts_tokens(&file.text);
        let place = shown(root, &file.path);
        for (kind, function) in KINDS {
            for line in renamed(&tokens, function) {
                problems.push(format!(
                    "{place}:{line}: {function} is renamed (`as`); use its own name, so each sign-up can be checked"
                ));
            }
            let found = calls(&tokens, function);
            let own_register = file
                .path
                .file_name()
                .is_some_and(|name| name == "register.ts")
                && owner(web, &file.path).is_some_and(|folder| {
                    file.path.parent() == Some(folder.as_path())
                        && folder.parent() == Some(web.join("src").join(kind).as_path())
                });
            for (line, start) in found {
                if !own_register {
                    problems.push(format!(
                        "{place}:{line}: {function}(…) is called outside a src/{kind}/<name>/register.ts"
                    ));
                }
                if *function != "registerScreen" {
                    continue;
                }
                match property_text(&tokens, start, "hash") {
                    Some(hash) => hashes
                        .entry(hash)
                        .or_default()
                        .push(format!("{place}:{line}")),
                    None => problems.push(format!(
                        "{place}:{line}: the screen's `hash` must be a plain string, so it can be checked"
                    )),
                }
            }
        }
    }
    for (hash, places) in hashes {
        if places.len() > 1 {
            problems.push(format!(
                "the screen hash {hash:?} is signed up more than once: {}",
                places.join(", ")
            ));
        }
    }
    problems
}

/// The checks that need no Node.js: imports, sign-ups and libraries.
pub(crate) fn static_checks(root: &Path) -> Vec<(&'static str, Vec<String>)> {
    let web = root.join("web");
    let files = match ts_files(&web) {
        Ok(files) => files,
        Err(problem) => return vec![("the page's TypeScript files can be read", vec![problem])],
    };
    vec![
        (
            "the page's scripts are TypeScript only",
            only_typescript(root, &web).unwrap_or_else(|problem| vec![problem]),
        ),
        (
            "no file imports a screen or part from outside its folder",
            own_imports(root, &web, &files),
        ),
        (
            "imports go one way: core, then services, then screens and parts",
            layers(root, &web, &files),
        ),
        (
            "every import is relative, a listed package or a node: module",
            foreign_imports(root, &web, &files),
        ),
        (
            "screens and parts sign up in their own register.ts, with unique hashes",
            registrations(root, &web, &files),
        ),
        (
            "shared state lives in services: no loose module-level let or var in the page",
            crate::web_loose::loose_state(root, &files),
        ),
        (
            "screens and parts undo timers, page listeners and watches through core/cleanup.ts",
            crate::web_cleanup::bare_clean_up(root, &files),
        ),
        (
            "replies are read through the generated types, not hand-written shapes",
            crate::web_replies::reply_shapes(root, &files),
        ),
        (
            "every browser test goes through the guarded fixtures",
            crate::web_specs::guarded_specs(root, &web, &files),
        ),
        (
            "every test file is one a runner runs",
            crate::web_specs::test_files_run(root, &web).unwrap_or_else(|problem| vec![problem]),
        ),
        (
            "the runners cover every test file",
            crate::web_specs::runners(root),
        ),
        (
            "every web library has an allowed license and an exact version",
            crate::web_licenses::check(root),
        ),
    ]
}

#[cfg(test)]
#[path = "web-tests.rs"]
mod tests;
