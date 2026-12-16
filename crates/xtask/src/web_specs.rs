//! `cargo xtask web-check`: every test of the page is guarded and run
//! (KNOWN-PROBLEMS.md, 2026-11-19: starting Chrome on an unprepared profile
//! makes a failed Windows sign-in). Doubt fails the check.
//!
//! - Only `web/tests/harness/fixtures.ts` uses Playwright itself (and
//!   `web/playwright.config.ts` its `defineConfig`); other files under
//!   `web/tests` import only its types (`import type`), and the page
//!   (`web/src`) and the other scripts never import it.
//! - No file but the fixtures names a way to start or drive a browser
//!   (`browser`, `playwright`, `browserType`, `chromium`, `launch`,
//!   `launchPersistentContext`, `connectOverCDP` and the like), overrides
//!   the fixtures (`.extend`, `.use`) or opens Playwright's inspector
//!   (`.pause`).
//! - A file under `web/tests` imports only `node:` modules, Playwright's
//!   types and files under `web/tests` or `web/src`, so every file a test
//!   reaches is checked here.
//! - Every browser test file (`*.spec.ts`) takes `test` from the guarded
//!   fixtures, and none uses `test.fail`: an expected failure passes
//!   whatever the cause, so an alarm would show as a pass.
//! - A Node test (`*.test.ts`) never reaches the browser fixtures, directly
//!   or through another file.
//! - A Node test may also sit beside the page's file it tests
//!   (`web/src/**/<name>.test.ts` beside `<name>.ts`); it imports only `node:`
//!   modules and that file. Node tests
//!   may also import the test-only document `jsdom`, which no
//!   other file may import. No file
//!   imports a test file, so no test goes into the page.
//! - Every test file is one a runner runs: `web/tests/**/*.spec.ts`
//!   (Playwright), or `web/tests/**/*.test.ts` and `web/src/**/*.test.ts`
//!   beside its file (Node's own runner, through `npm run test:unit`, which
//!   the pre-push hook runs).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::ts::{TsToken, ts_tokens};
use crate::web::{TsFile, files_ending, normalized};
use crate::workspace::{read, shown};

/// The packages that can start a browser.
const PLAYWRIGHT: &[&str] = &["@playwright/test", "playwright", "playwright-core"];

/// The one file that may use Playwright itself.
const FIXTURES: &str = "fixtures.ts";

/// The test-only document a Node test may import to check the page's
/// cleaning of model cards without Chrome (OVERNIGHT-DECISIONS.md entry
/// 66); nothing else may import it, so it never reaches the page.
const TEST_DOM: &str = "jsdom";

/// The Node test script `web/package.json` must have.
const UNIT_SCRIPT: &str =
    r#""test:unit": "node --test \"tests/**/*.test.ts\" \"src/**/*.test.ts\"""#;

/// Words that start or drive a browser, allowed only in the fixtures.
const DENIED: &[&str] = &[
    "browser",
    "playwright",
    "browserType",
    "chromium",
    "firefox",
    "webkit",
    "_electron",
    "_android",
    "launch",
    "launchServer",
    "launchPersistentContext",
    "connectOverCDP",
];

/// Methods that override the fixtures or open Playwright's inspector.
const DOTTED: &[&str] = &["extend", "use", "pause"];

/// Whether `module` is one of [`PLAYWRIGHT`] or a path inside one.
fn is_playwright(module: &str) -> bool {
    PLAYWRIGHT
        .iter()
        .any(|name| module == *name || module.starts_with(&format!("{name}/")))
}

/// Every module a file imports, with its line and whether the import is
/// of types only (`import type … from`, `export type … from`).
fn imports_with_kind(tokens: &[TsToken]) -> Vec<(String, usize, bool)> {
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let next = tokens.get(at + 1);
        if (token.is_word("from") || token.is_word("import"))
            && let Some(module) = next.and_then(TsToken::text)
        {
            let type_only = token.is_word("from") && statement_is_type_only(tokens, at);
            found.push((module.to_owned(), token.line(), type_only));
            continue;
        }
        if (token.is_word("import") || token.is_word("require"))
            && next.is_some_and(|t| t.is_punct('('))
            && let Some(module) = tokens.get(at + 2).and_then(TsToken::text)
        {
            found.push((module.to_owned(), token.line(), false));
        }
    }
    found
}

/// Whether the `import`/`export` statement whose `from` is at `from` starts
/// `import type` or `export type`.
fn statement_is_type_only(tokens: &[TsToken], from: usize) -> bool {
    let start = tokens[..from]
        .iter()
        .rposition(|t| t.is_word("import") || t.is_word("export"));
    start.is_some_and(|start| tokens.get(start + 1).is_some_and(|t| t.is_word("type")))
}

/// Whether `path` is a Node test (`*.test.ts`).
fn is_node_test(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.to_string_lossy().ends_with(".test.ts"))
}

/// The file a Node test `<name>.test.ts` sits beside: `<name>.ts`.
fn beside_file(test: &Path) -> Option<PathBuf> {
    let name = test.file_name()?.to_string_lossy().into_owned();
    let stem = name.strip_suffix(".test.ts")?;
    Some(test.with_file_name(format!("{stem}.ts")))
}

/// The files the relative imports of `file` point at.
fn relative_targets(web: &Path, file: &TsFile) -> Vec<PathBuf> {
    let folder = file.path.parent().unwrap_or(web);
    imports_with_kind(&ts_tokens(&file.text))
        .into_iter()
        .filter(|(module, _, _)| module.starts_with('.'))
        .map(|(module, _, _)| normalized(&folder.join(module)))
        .collect()
}

/// `fixtures` and every file that imports it, directly or through others.
fn reaching(web: &Path, files: &[TsFile], fixtures: &Path) -> BTreeSet<PathBuf> {
    let edges: Vec<(PathBuf, Vec<PathBuf>)> = files
        .iter()
        .map(|file| (file.path.clone(), relative_targets(web, file)))
        .collect();
    let mut reach = BTreeSet::from([fixtures.to_path_buf()]);
    loop {
        let before = reach.len();
        for (from, to) in &edges {
            if to.iter().any(|target| reach.contains(target)) {
                reach.insert(from.clone());
            }
        }
        if reach.len() == before {
            return reach;
        }
    }
}

/// The words in `tokens` that start, drive or override a browser.
fn denied_words(place: &str, tokens: &[TsToken]) -> Vec<String> {
    let mut problems = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        let TsToken::Word(word, line) = token else {
            continue;
        };
        let dotted = DOTTED.contains(&word.as_str())
            && at
                .checked_sub(1)
                .and_then(|before| tokens.get(before))
                .is_some_and(|t| t.is_punct('.'));
        if DENIED.contains(&word.as_str()) || dotted {
            problems.push(format!(
                "{place}:{line}: `{word}` can start, drive or override a browser outside the guarded fixtures (.extend and .use override them, .pause opens Playwright's inspector); only web/tests/harness/fixtures.ts may"
            ));
        }
    }
    problems
}

/// The import rules for one file's import of `module` (see the module's notes).
struct ImportRules<'a> {
    tests: &'a Path,
    src: &'a Path,
    fixtures: &'a Path,
    config: &'a Path,
    reach: &'a BTreeSet<PathBuf>,
}

impl ImportRules<'_> {
    /// The problems with `file` importing `module` (resolved to `target`) at `line`.
    fn check(
        &self,
        file: &TsFile,
        place: &str,
        (module, line, type_only): (&str, usize, bool),
        target: Option<&PathBuf>,
    ) -> Option<String> {
        let in_tests = file.path.starts_with(self.tests);
        let node_test = is_node_test(&file.path);
        if target.is_some_and(|t| is_node_test(t)) {
            return Some(format!(
                "{place}:{line}: imports {module:?}, a test file; tests are run by their runner, never imported, so none goes into the page"
            ));
        }
        if node_test && target.is_some_and(|t| self.reach.contains(t)) {
            return Some(format!(
                "{place}:{line}: a Node test must not use the browser fixtures, directly or through {module:?}; it runs without Chrome"
            ));
        }
        if module == TEST_DOM || module.starts_with(&format!("{TEST_DOM}/")) {
            return (!node_test || module != TEST_DOM).then(|| format!(
                "{place}:{line}: imports {module:?}; only a Node test (`*.test.ts`) may import the test-only document `jsdom`, and only by that name, so it never reaches the page"
            ));
        }
        if is_playwright(module) {
            let allowed =
                file.path == self.fixtures || file.path == self.config || (in_tests && type_only);
            return (!allowed).then(|| format!(
                "{place}:{line}: imports {module:?}; only web/tests/harness/fixtures.ts may use Playwright itself, so every test goes through its guard (tests use `import type` for types, and `expect` from the fixtures; the page and scripts never import it)"
            ));
        }
        if node_test && file.path.starts_with(self.src) {
            let beside = beside_file(&file.path);
            let allowed =
                module.starts_with("node:") || target.is_some_and(|t| Some(t) == beside.as_ref());
            return (!allowed).then(|| format!(
                "{place}:{line}: imports {module:?}; a test in web/src imports only `node:` modules and the file beside it, which it tests"
            ));
        }
        let inside = target.is_some_and(|t| t.starts_with(self.tests) || t.starts_with(self.src));
        (in_tests && !module.starts_with("node:") && !inside).then(|| format!(
            "{place}:{line}: imports {module:?} from outside web/tests and web/src; a test may import only those, `node:` modules and Playwright's types"
        ))
    }
}

/// The guard rules on every TypeScript file of `web` (see the module's notes).
pub(crate) fn guarded_specs(root: &Path, web: &Path, files: &[TsFile]) -> Vec<String> {
    let tests = web.join("tests");
    let src = web.join("src");
    let fixtures = tests.join("harness").join(FIXTURES);
    let config = web.join("playwright.config.ts");
    let reach = reaching(web, files, &fixtures);
    let rules = ImportRules {
        tests: &tests,
        src: &src,
        fixtures: &fixtures,
        config: &config,
        reach: &reach,
    };
    let mut problems = Vec::new();
    for file in files {
        let place = shown(root, &file.path);
        let tokens = ts_tokens(&file.text);
        let folder = file.path.parent().unwrap_or(web);
        let mut takes_fixtures = false;
        for (module, line, type_only) in imports_with_kind(&tokens) {
            let target = module
                .starts_with('.')
                .then(|| normalized(&folder.join(&module)));
            takes_fixtures |= target.as_ref() == Some(&fixtures);
            problems.extend(rules.check(file, &place, (&module, line, type_only), target.as_ref()));
        }
        if file.path != fixtures {
            problems.extend(denied_words(&place, &tokens));
        }
        let spec = file
            .path
            .file_name()
            .is_some_and(|name| name.to_string_lossy().ends_with(".spec.ts"));
        if !file.path.starts_with(&tests) || !spec {
            continue;
        }
        for (at, token) in tokens.iter().enumerate() {
            if token.is_word("test")
                && tokens.get(at + 1).is_some_and(|t| t.is_punct('.'))
                && tokens.get(at + 2).is_some_and(|t| t.is_word("fail"))
            {
                problems.push(format!(
                    "{place}:{}: test.fail passes when a test fails for any reason, so a Chrome alarm would show as a pass; check the failure itself",
                    token.line()
                ));
            }
        }
        if !takes_fixtures {
            problems.push(format!(
                "{place}: a browser test file must take `test` from the guarded fixtures (./harness/fixtures.ts)"
            ));
        }
    }
    problems
}

/// Every test file under `web` is one a runner runs: `tests/**/*.spec.ts`,
/// `tests/**/*.test.ts`, or `src/**/<name>.test.ts` beside `<name>.ts`.
pub(crate) fn test_files_run(root: &Path, web: &Path) -> Result<Vec<String>, String> {
    let tests = web.join("tests");
    let src = web.join("src");
    let mut problems = Vec::new();
    for path in files_ending(web, "")? {
        let name = path
            .file_name()
            .map_or_else(String::new, |name| name.to_string_lossy().to_lowercase());
        if !name.contains(".spec") && !name.contains(".test") {
            continue;
        }
        let in_tests =
            path.starts_with(&tests) && (name.ends_with(".spec.ts") || name.ends_with(".test.ts"));
        let beside_its_file = path.starts_with(&src)
            && name.ends_with(".test.ts")
            && beside_file(&path).is_some_and(|file| file.is_file());
        if !in_tests && !beside_its_file {
            problems.push(format!(
                "{} is a test file no runner runs: browser tests are web/tests/**/*.spec.ts, Node tests web/tests/**/*.test.ts or web/src/**/<name>.test.ts beside <name>.ts",
                shown(root, &path)
            ));
        }
    }
    Ok(problems)
}

/// The runners cover every test file: Playwright takes `tests/**/*.spec.ts`,
/// `npm run test:unit` takes `tests/**/*.test.ts`, and the pre-push hook
/// runs the Node tests.
pub(crate) fn runners(root: &Path) -> Vec<String> {
    let web = root.join("web");
    let checks: [(&Path, &str, &str); 4] = [
        (
            &web.join("package.json"),
            UNIT_SCRIPT,
            "does not run every Node test: its scripts need",
        ),
        (
            &web.join("playwright.config.ts"),
            r#"testDir: "tests""#,
            "does not keep testDir:",
        ),
        (
            &web.join("playwright.config.ts"),
            r#"testMatch: "**/*.spec.ts""#,
            "does not keep testMatch:",
        ),
        (
            &root.join(".githooks").join("pre-push"),
            "npm run test:unit",
            "does not run the Node tests:",
        ),
    ];
    let mut problems = Vec::new();
    for (path, needed, problem) in checks {
        match read(path) {
            Ok(text) if text.contains(needed) => {}
            Ok(_) => problems.push(format!("{} {problem} {needed}", shown(root, path))),
            Err(error) => problems.push(error),
        }
    }
    problems
}

#[cfg(test)]
#[path = "web_specs-tests.rs"]
mod tests;
