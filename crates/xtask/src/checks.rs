//! The code-rule checks of R-20: workspace lints, `unsafe`, and doctests.

use std::path::{Path, PathBuf};

use crate::lexer::{Token, tokens};
use crate::workspace::{Crate, has_section, read, rust_files, shown, value};

/// Explicit files (by path from the workspace root) that may contain `unsafe`
/// code; no entire crate is blanket-allowlisted, and each block carries a
/// `// SAFETY:` comment (`clippy::undocumented_unsafe_blocks`).
pub(crate) const UNSAFE_ALLOWED: &[&str] = &[
    "crates/gateway-conformance/src/bin/ctrl-c.rs",
    "crates/gateway-platform/src/atomic_write.rs",
    "crates/gateway-platform/src/owner_only_windows.rs",
    "crates/gateway-platform/src/path_safety.rs",
    "crates/gateway-platform/src/process.rs",
    "crates/gateway-platform/src/process/linux.rs",
    "crates/gateway-platform/src/process/windows.rs",
    "crates/gateway-platform/src/system/hardware.rs",
    "crates/gateway-platform/src/system/machine/linux.rs",
    "crates/gateway-platform/src/system/machine/windows.rs",
    "crates/gateway-speech/src/whisper-params-tests.rs",
    "crates/gateway-speech/src/whisper.rs",
    "crates/gateway-speech/src/whisper/context.rs",
    "crates/gateway-speech/src/whisper/raw.rs",
    "crates/gateway-speech/src/whisper/real-tests.rs",
    "crates/gateway/src/main.rs",
    "crates/gateway/src/startup/tray-keep_open-tests.rs",
    "crates/gateway/src/startup/tray/windows.rs",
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

/// Internal synchronization or handle types that must never appear in a `pub`
/// struct field of an extracted `gateway-*` library crate.
const STATEFUL_TYPES: &[&str] = &[
    "Mutex",
    "RwLock",
    "AtomicBool",
    "AtomicU8",
    "AtomicU32",
    "AtomicU64",
    "AtomicUsize",
    "OnceLock",
    "Condvar",
    "Child",
    "JoinHandle",
    "File",
    "Sender",
    "Receiver",
    "SyncSender",
    "UnboundedSender",
    "UnboundedReceiver",
    "Notify",
    "Semaphore",
    "Barrier",
];

fn is_internal_library_crate(krate: &str) -> bool {
    krate.starts_with("gateway-") && !matches!(krate, "gateway-conformance" | "gateway-fakes")
}

/// Verifies that internal `gateway-*` library crates expose narrow flat facades:
/// no `pub mod` (other than `test_support`), no `pub use ...::*`, and no `pub`
/// fields holding stateful synchronization/process handles.
pub(crate) fn library_public_surface(root: &Path, files: &[SourceFile]) -> Vec<String> {
    let mut problems = Vec::new();
    for file in files
        .iter()
        .filter(|file| is_internal_library_crate(&file.krate))
        .filter(|file| {
            !file
                .path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().ends_with("-tests.rs"))
        })
    {
        let found = tokens(&file.text);
        let path = shown(root, &file.path);
        for index in 0..found.len() {
            let Token::Ident(word, line) = &found[index] else {
                continue;
            };
            if word != "pub" {
                continue;
            }
            // Note: `pub(crate)` / `pub(super)` has `(` immediately after `pub`.
            match found.get(index + 1) {
                Some(Token::Ident(kind, _)) if kind == "mod" => {
                    if let Some(Token::Ident(name, _)) = found.get(index + 2) {
                        if name != "test_support" {
                            problems.push(format!(
                                "{path}:{line}: `pub mod {name}` in library crate {}: keep internal modules private and re-export a flat facade from `src/lib.rs`",
                                file.krate
                            ));
                        } else if !has_cfg_attribute_before(&found[..index]) {
                            problems.push(format!(
                                "{path}:{line}: `pub mod test_support` in library crate {} must be gated with `#[cfg(any(test, feature = \"test-support\"))]`",
                                file.krate
                            ));
                        }
                    }
                }
                Some(Token::Ident(kind, _)) if kind == "use" => {
                    let mut scan = index + 2;
                    while let Some(tok) = found.get(scan) {
                        if tok.is_punct(';') {
                            break;
                        }
                        if tok.is_punct('*') {
                            problems.push(format!(
                                "{path}:{line}: wildcard `pub use` in library crate {}: list exported items explicitly",
                                file.krate
                            ));
                            break;
                        }
                        scan += 1;
                    }
                }
                _ => {}
            }
        }
        check_stateful_pub_fields(&path, &file.krate, &found, &mut problems);
    }
    problems
}

/// Checks whether the attribute list immediately preceding an item contains a
/// `#[cfg(...)]` gate.
fn has_cfg_attribute_before(before: &[Token]) -> bool {
    let mut bracket_depth = 0usize;
    for tok in before.iter().rev() {
        if tok.is_punct(']') {
            bracket_depth += 1;
        } else if tok.is_punct('[') {
            bracket_depth = bracket_depth.saturating_sub(1);
        } else if bracket_depth == 0 && (tok.is_punct(';') || tok.is_punct('}')) {
            break;
        } else if bracket_depth > 0
            && let Token::Ident(word, _) = tok
            && word == "cfg"
        {
            return true;
        }
    }
    false
}

fn check_stateful_pub_fields(path: &str, krate: &str, found: &[Token], problems: &mut Vec<String>) {
    let mut index = 0;
    while index < found.len() {
        let Some(Token::Ident(word, _)) = found.get(index) else {
            index += 1;
            continue;
        };
        if word != "struct" {
            index += 1;
            continue;
        }
        let Some(Token::Ident(struct_name, _)) = found.get(index + 1) else {
            index += 1;
            continue;
        };
        let mut cursor = index + 2;
        let mut seen_where = false;
        while let Some(tok) = found.get(cursor) {
            if let Token::Ident(w, _) = tok
                && w == "where"
            {
                seen_where = true;
                cursor += 1;
                continue;
            }
            if tok.is_punct(';') {
                cursor += 1;
                break;
            }
            if tok.is_punct('(') {
                let end = closing(found, cursor, '(', ')');
                if seen_where {
                    cursor = end;
                    continue;
                }
                check_tuple_fields(
                    path,
                    krate,
                    struct_name,
                    &found[(cursor + 1)..end.saturating_sub(1)],
                    problems,
                );
                cursor = end;
                break;
            }
            if tok.is_punct('{') {
                let end = closing(found, cursor, '{', '}');
                check_named_fields(path, krate, struct_name, found, cursor + 1, end, problems);
                cursor = end;
                break;
            }
            cursor += 1;
        }
        index = cursor;
    }
}

fn check_tuple_fields(
    path: &str,
    krate: &str,
    struct_name: &str,
    slice: &[Token],
    problems: &mut Vec<String>,
) {
    for (idx, tok) in slice.iter().enumerate() {
        if let Token::Ident(w, line) = tok
            && w == "pub"
            && !slice.get(idx + 1).is_some_and(|next| next.is_punct('('))
        {
            for token in &slice[(idx + 1)..] {
                if token.is_punct(',') {
                    break;
                }
                if let Token::Ident(ty, _) = token
                    && STATEFUL_TYPES.contains(&ty.as_str())
                {
                    problems.push(format!(
                        "{path}:{line}: `pub` tuple field on `{struct_name}` in library crate {krate} exposes `{ty}`; keep stateful handle fields private"
                    ));
                    break;
                }
            }
        }
    }
}

fn check_named_fields(
    path: &str,
    krate: &str,
    struct_name: &str,
    found: &[Token],
    start: usize,
    end: usize,
    problems: &mut Vec<String>,
) {
    let mut field = start;
    while field < end.saturating_sub(1) {
        if found[field].is_punct('{') {
            field = closing(found, field, '{', '}');
            continue;
        }
        if let Token::Ident(w, line) = &found[field]
            && w == "pub"
            && !found.get(field + 1).is_some_and(|next| next.is_punct('('))
            && let Some(Token::Ident(field_name, _)) = found.get(field + 1)
            && found
                .get(field + 2)
                .is_some_and(|colon| colon.is_punct(':'))
        {
            let mut ty_idx = field + 3;
            let mut angle = 0usize;
            while ty_idx < end.saturating_sub(1) {
                if found[ty_idx].is_punct('<') {
                    angle += 1;
                } else if found[ty_idx].is_punct('>') {
                    angle = angle.saturating_sub(1);
                } else if angle == 0 && found[ty_idx].is_punct(',') {
                    break;
                } else if let Token::Ident(ty, _) = &found[ty_idx]
                    && STATEFUL_TYPES.contains(&ty.as_str())
                {
                    problems.push(format!(
                        "{path}:{line}: `pub {field_name}` on `{struct_name}` in library crate {krate} exposes `{ty}`; keep stateful handle fields private"
                    ));
                    break;
                }
                ty_idx += 1;
            }
        }
        field += 1;
    }
}

#[cfg(test)]
#[path = "checks-tests.rs"]
mod tests;
