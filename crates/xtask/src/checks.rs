//! The code-rule checks of R-20: workspace lints, `unsafe`, and doctests.

use std::path::{Path, PathBuf};

use crate::lexer::{Token, tokens};
use crate::workspace::{Crate, has_section, read, rust_files, shown, value};

/// Crates, or single files (by their path from the workspace root), that
/// may contain `unsafe` code; each block is documented
/// (`clippy::undocumented_unsafe_blocks`). `gateway` holds the Windows job
/// object of S-1.22 (`llama::job`, through windows-sys, PLAN.md list). In
/// `gateway-conformance` only the `ctrl-c` helper may, to send Ctrl+C to
/// one test Gateway's own process group (S-1.24; the owner's OK,
/// 2026-11-21). In `swap-installer` only its one message-box call may
/// (16.31; Windows message boxes, OVERNIGHT-DECISIONS.md 512 item 5),
/// compiled into release builds only.
pub(crate) const UNSAFE_ALLOWED: &[&str] = &[
    "gateway",
    "crates/gateway-conformance/src/bin/ctrl-c.rs",
    "crates/swap-installer/src/window/show.rs",
];

/// Every crate inherits the workspace lints: `[lints]` with `workspace = true`.
pub(crate) fn lints_inherited(crates: &[Crate]) -> Vec<String> {
    crates
        .iter()
        .filter(|krate| value(&krate.manifest, "lints", "workspace").as_deref() != Some("true"))
        .map(|krate| {
            format!(
                "crate {} does not inherit the workspace lints: add `[lints]` with `workspace = true` to its Cargo.toml",
                krate.name
            )
        })
        .collect()
}

/// No doctests: every crate with a library has `doctest = false` under
/// `[lib]`.
pub(crate) fn doctests_off(crates: &[Crate]) -> Vec<String> {
    crates
        .iter()
        .filter(|krate| {
            krate.dir.join("src").join("lib.rs").is_file() || has_section(&krate.manifest, "lib")
        })
        .filter(|krate| value(&krate.manifest, "lib", "doctest").as_deref() != Some("false"))
        .map(|krate| {
            format!(
                "crate {} has a library with doctests on: add `[lib]` with `doctest = false` to its Cargo.toml",
                krate.name
            )
        })
        .collect()
}

/// A Rust file with the crate it belongs to.
#[derive(Debug, Clone)]
pub(crate) struct SourceFile {
    /// The crate's name.
    pub(crate) krate: String,
    /// The file.
    pub(crate) path: PathBuf,
    /// Its text.
    pub(crate) text: String,
}

/// Every Rust file of every crate.
pub(crate) fn source_files(crates: &[Crate]) -> Result<Vec<SourceFile>, String> {
    let mut files = Vec::new();
    for krate in crates {
        for path in rust_files(&krate.dir)? {
            let text = read(&path)?;
            files.push(SourceFile {
                krate: krate.name.clone(),
                path,
                text,
            });
        }
    }
    Ok(files)
}

/// Only the crates and files on `allowed` contain `unsafe`.
pub(crate) fn unsafe_only_where_allowed(
    root: &Path,
    files: &[SourceFile],
    allowed: &[&str],
) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files.iter().filter(|file| {
        !allowed.contains(&file.krate.as_str())
            && !allowed.contains(&shown(root, &file.path).as_str())
    }) {
        for token in tokens(&file.text) {
            if let Token::Ident(word, line) = token
                && word == "unsafe"
            {
                problems.push(format!(
                    "{}:{line}: `unsafe` in crate {}, which is not on the unsafe allowlist",
                    shown(root, &file.path),
                    file.krate
                ));
            }
        }
    }
    problems
}

/// The index just after the bracket that closes the one at `open_at`.
pub(crate) fn closing(found: &[Token], open_at: usize, open: char, close: char) -> usize {
    let mut depth = 0usize;
    for (index, token) in found.iter().enumerate().skip(open_at) {
        if token.is_punct(open) {
            depth += 1;
        } else if token.is_punct(close) {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return index + 1;
            }
        }
    }
    found.len()
}

#[cfg(test)]
#[path = "checks-tests.rs"]
mod tests;
