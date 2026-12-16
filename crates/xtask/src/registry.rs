//! The route registry's rules (R-25.1), in the
//! `gateway` crate's `src` folder. The areas are the modules `main.rs`
//! declares; `http` is one of them for its own route (`/health`).
//!
//! - The `http` module (the dispatcher and the registry) names no other
//!   area: not as `crate::<area>`, as `super::…::<area>` or
//!   `self::super::…::<area>` reaching the crate root, as a bare
//!   `<area>::`, in a `{…}` group, and it neither glob-imports the crate
//!   root nor gives it another name (`crate as`, `super as`,
//!   `extern crate`).
//! - Its one exception is `http/state.rs`, the shared state that holds each
//!   area's service: it may name areas, but re-exports nothing
//!   (`pub use`) and has no route path.
//! - A route or refused path is signed up (`distributed_slice(ROUTES)`,
//!   `distributed_slice(REFUSED_PATHS)`) only in a `routes.rs` inside an
//!   area's own folder (`src/<area>/…/routes.rs`). Each `handler:` there is
//!   the area's own code: a function the file defines, or a path through
//!   `super::`, `self::` or `crate::<area>::` that stays in the area.
//! - No other file lists route paths: outside those `routes.rs`, a file
//!   has at most one string literal shaped like a route path (`/v1/models`,
//!   or without its first `/`, like `v1/health`, MIME types left out).
//!
//! Test code is left out of the rules on `http`, handlers and path lists:
//! `*-tests.rs` files, and each inline `#[cfg(test)] mod name { … }`.

use std::path::Path;

use crate::checks::closing;
use crate::lexer::{Literal, Token, scan};
use crate::workspace::{read, rust_files, shown};

/// The slices a route or refused path is signed up in.
pub(crate) const SLICES: &[&str] = &["ROUTES", "REFUSED_PATHS"];

/// The one file of `http` that may name areas, relative to `src`.
pub(crate) const SHARED_STATE: &str = "http/state.rs";

/// The file a route is signed up in.
pub(crate) const ROUTES_FILE: &str = "routes.rs";

/// The MIME top-level types, whose `type/subtype` strings are not paths.
const MIME_TYPES: &[&str] = &[
    "application",
    "font",
    "image",
    "message",
    "multipart",
    "text",
    "video",
];

/// A file's code: its tokens and string literals, maybe without tests.
struct Code {
    tokens: Vec<Token>,
    strings: Vec<Literal>,
}

impl Code {
    /// All of `text`.
    fn all(text: &str) -> Self {
        let (tokens, strings) = scan(text);
        Self { tokens, strings }
    }

    /// `text` without its inline `#[cfg(test)] mod name { … }` modules.
    fn without_tests(text: &str) -> Self {
        let all = Self::all(text);
        let spans = test_spans(&all.tokens);
        let inside = |at: usize| spans.iter().any(|&(start, end)| start <= at && at < end);
        let tokens = all
            .tokens
            .into_iter()
            .enumerate()
            .filter(|(at, _)| !inside(*at))
            .map(|(_, token)| token)
            .collect();
        let strings = all
            .strings
            .into_iter()
            .filter(|literal| {
                !spans.iter().any(|&(start, end)| {
                    start < literal.tokens_before && literal.tokens_before < end
                })
            })
            .collect();
        Self { tokens, strings }
    }
}

/// Checks the `gateway` crate under `root`.
pub(crate) fn check(root: &Path) -> Vec<String> {
    let src = root.join("crates").join("gateway").join("src");
    let mut files = Vec::new();
    let listed = rust_files(&src).and_then(|paths| {
        for path in paths {
            let text = read(&path)?;
            let relative = path.strip_prefix(&src).unwrap_or(&path);
            files.push((relative.to_string_lossy().replace('\\', "/"), text));
        }
        Ok(())
    });
    if let Err(problem) = listed {
        return vec![problem];
    }
    let Some((_, main)) = files.iter().find(|(path, _)| path == "main.rs") else {
        return vec![format!("{} has no main.rs", shown(root, &src))];
    };
    let modules = declared_modules(&Code::without_tests(main).tokens);
    let areas: Vec<String> = modules.iter().filter(|m| *m != "http").cloned().collect();
    let mut problems = Vec::new();
    for (relative, text) in &files {
        let name = format!("{}/{relative}", shown(root, &src));
        let owner = relative
            .split_once('/')
            .map(|(first, _)| first)
            .filter(|first| modules.iter().any(|m| m == first));
        let is_routes = owner.is_some() && relative.rsplit('/').next() == Some(ROUTES_FILE);
        signed_up_only_in_routes(&name, &Code::all(text).tokens, is_routes, &mut problems);
        if relative.ends_with("-tests.rs") {
            continue;
        }
        let code = Code::without_tests(text);
        let depth = relative.matches('/').count() + 1;
        if relative == SHARED_STATE {
            only_holds_services(&name, &code, &mut problems);
        } else if relative == "http.rs" || relative.starts_with("http/") {
            names_no_area(&name, &code.tokens, depth, &areas, &mut problems);
        }
        match owner.filter(|_| is_routes) {
            Some(area) => own_handlers(&name, &code.tokens, depth, area, &mut problems),
            None => lists_no_paths(&name, &code.strings, &mut problems),
        }
    }
    problems
}

/// The modules declared with `mod name;`, whatever their visibility.
fn declared_modules(found: &[Token]) -> Vec<String> {
    found
        .windows(3)
        .filter_map(|window| match window {
            [first, Token::Ident(name, _), last] if first.is_ident("mod") && last.is_punct(';') => {
                Some(name.clone())
            }
            _ => None,
        })
        .collect()
}

/// The token ranges of the inline `#[cfg(test)] mod name { … }` modules,
/// other attributes and a visibility between included.
fn test_spans(found: &[Token]) -> Vec<(usize, usize)> {
    let cfg_test = ["#", "[", "cfg", "(", "test", ")", "]"];
    let is = |at: usize, text: &str| {
        found.get(at).is_some_and(|token| match token {
            Token::Ident(word, _) => word == text,
            Token::Punct(c) => text.chars().eq([*c]),
        })
    };
    let mut spans = Vec::new();
    let mut at = 0;
    while at < found.len() {
        if !cfg_test
            .iter()
            .enumerate()
            .all(|(i, text)| is(at + i, text))
        {
            at += 1;
            continue;
        }
        let mut next = at + cfg_test.len();
        while is(next, "#") && is(next + 1, "[") {
            next = closing(found, next + 1, '[', ']');
        }
        if is(next, "pub") {
            next += 1;
            if is(next, "(") {
                next = closing(found, next, '(', ')');
            }
        }
        let inline = is(next, "mod")
            && matches!(found.get(next + 1), Some(Token::Ident(..)))
            && is(next + 2, "{");
        if inline {
            let end = closing(found, next + 2, '{', '}');
            spans.push((at, end));
            at = end;
        } else {
            at += 1;
        }
    }
    spans
}

/// Whether `found[at]` and `found[at + 1]` are `::`.
fn colons(found: &[Token], at: usize) -> bool {
    found.get(at).is_some_and(|t| t.is_punct(':'))
        && found.get(at + 1).is_some_and(|t| t.is_punct(':'))
}

/// A route or refused path signed up outside an area's own `routes.rs`.
fn signed_up_only_in_routes(
    name: &str,
    found: &[Token],
    is_routes: bool,
    problems: &mut Vec<String>,
) {
    if is_routes {
        return;
    }
    for (at, token) in found.iter().enumerate() {
        let Token::Ident(word, line) = token else {
            continue;
        };
        if word != "distributed_slice" || !found.get(at + 1).is_some_and(|t| t.is_punct('(')) {
            continue;
        }
        let end = closing(found, at + 1, '(', ')');
        let slice = found[at + 1..end].iter().rev().find_map(|t| match t {
            Token::Ident(name, _) => Some(name.as_str()),
            Token::Punct(_) => None,
        });
        if let Some(slice) = slice.filter(|slice| SLICES.contains(slice)) {
            problems.push(format!(
                "{name}:{line}: `distributed_slice({slice})` outside a {ROUTES_FILE} in an area's own folder: an area signs up its routes in `src/<area>/…/{ROUTES_FILE}`"
            ));
        }
    }
}

/// Where a path starting with `crate`, `self` or `super` leads.
enum Lead {
    /// Into the http module itself.
    Inside,
    /// To the crate root, followed by the token at this index.
    Root(usize),
    /// To the crate root, then the path ends (at this index).
    RootEnds(usize),
}

/// Where the path starting at `at` leads from a file `depth` modules deep.
fn lead(found: &[Token], at: usize, depth: usize) -> Lead {
    let (mut k, mut supers, mut root) = (at, 0, false);
    loop {
        match found.get(k) {
            Some(Token::Ident(word, _)) if word == "crate" && k == at => root = true,
            Some(Token::Ident(word, _)) if word == "self" && k == at => {}
            Some(Token::Ident(word, _)) if word == "super" => supers += 1,
            _ if root || supers >= depth => return Lead::Root(k),
            _ => return Lead::Inside,
        }
        if colons(found, k + 1) {
            k += 3;
        } else if root || (supers > 0 && supers >= depth) {
            return Lead::RootEnds(k + 1);
        } else {
            return Lead::Inside;
        }
    }
}

/// The first token of each entry of the `{…}` group opening at `at`.
fn group_firsts(found: &[Token], at: usize) -> Vec<&Token> {
    let end = closing(found, at, '{', '}');
    let mut firsts = Vec::new();
    let (mut depth, mut expecting) = (0usize, true);
    for token in &found[at + 1..end.saturating_sub(1)] {
        match token {
            Token::Punct('{') => depth += 1,
            Token::Punct('}') => depth = depth.saturating_sub(1),
            Token::Punct(',') if depth == 0 => expecting = true,
            _ if depth == 0 && expecting => {
                firsts.push(token);
                expecting = false;
            }
            _ => {}
        }
    }
    firsts
}

/// The http module naming an area, or reaching the crate root otherwise.
fn names_no_area(
    name: &str,
    found: &[Token],
    depth: usize,
    areas: &[String],
    problems: &mut Vec<String>,
) {
    let mut say = |line: usize, what: String| {
        let problem = format!("{name}:{line}: the http module {what}");
        if !problems.contains(&problem) {
            problems.push(problem);
        }
    };
    let area = |what: &str| {
        format!(
            "names the area `{what}`: the dispatcher and the registry name no area; each area signs up its own routes"
        )
    };
    let alias = || {
        "gives the crate root another name (`crate as`, `super as`, `extern crate`), which would hide the areas it names".to_owned()
    };
    let glob = || "imports everything from the crate root (`*`), which names every area".to_owned();
    for (at, token) in found.iter().enumerate() {
        let Token::Ident(word, line) = token else {
            continue;
        };
        if (at >= 2 && colons(found, at - 2)) || (at >= 1 && found[at - 1].is_punct('.')) {
            continue;
        }
        if word == "extern" && found.get(at + 1).is_some_and(|t| t.is_ident("crate")) {
            say(*line, alias());
            continue;
        }
        if areas.contains(word) && colons(found, at + 1) {
            say(*line, area(word));
            continue;
        }
        if !matches!(word.as_str(), "crate" | "self" | "super") {
            continue;
        }
        match lead(found, at, depth) {
            Lead::Inside => {}
            Lead::RootEnds(next) => {
                if found.get(next).is_some_and(|t| t.is_ident("as")) {
                    say(*line, alias());
                }
            }
            Lead::Root(next) => {
                let firsts = match found.get(next) {
                    Some(open) if open.is_punct('{') => group_firsts(found, next),
                    Some(token) => vec![token],
                    None => Vec::new(),
                };
                for first in firsts {
                    match first {
                        Token::Ident(what, _) if areas.contains(what) => say(*line, area(what)),
                        Token::Ident(what, _) if what == "self" => say(*line, alias()),
                        Token::Punct('*') => say(*line, glob()),
                        _ => {}
                    }
                }
            }
        }
    }
}

/// Each `handler:` of an area's `routes.rs` is the area's own code.
fn own_handlers(name: &str, found: &[Token], depth: usize, area: &str, problems: &mut Vec<String>) {
    for (at, token) in found.iter().enumerate() {
        let Token::Ident(word, line) = token else {
            continue;
        };
        let is_field = word == "handler"
            && found.get(at + 1).is_some_and(|t| t.is_punct(':'))
            && !found.get(at + 2).is_some_and(|t| t.is_punct(':'));
        if !is_field {
            continue;
        }
        let mut segments = Vec::new();
        let mut k = at + 2;
        while let Some(Token::Ident(segment, _)) = found.get(k) {
            segments.push(segment.as_str());
            if !colons(found, k + 1) {
                break;
            }
            k += 3;
        }
        let own = match segments.as_slice() {
            [] => true,
            [single] => found
                .windows(2)
                .any(|pair| pair[0].is_ident("fn") && pair[1].is_ident(single)),
            ["crate", next, ..] => *next == area,
            [first, ..] if matches!(*first, "self" | "super") => {
                let start = usize::from(*first == "self");
                let supers = segments[start..]
                    .iter()
                    .take_while(|s| **s == "super")
                    .count();
                supers < depth || segments.get(start + supers) == Some(&area)
            }
            _ => false,
        };
        if !own {
            problems.push(format!(
                "{name}:{line}: the handler `{}` is not this area's own code (`{area}`): a {ROUTES_FILE} signs up a function it defines, or one reached through `super::`, `self::` or `crate::{area}::`",
                segments.join("::")
            ));
        }
    }
}

/// `http/state.rs` doing more than holding the areas' services.
fn only_holds_services(name: &str, code: &Code, problems: &mut Vec<String>) {
    let found = &code.tokens;
    let rule = "it may name areas only to hold their services in `AppState`";
    for (at, token) in found.iter().enumerate() {
        let Token::Ident(word, line) = token else {
            continue;
        };
        if word != "pub" {
            continue;
        }
        let mut next = at + 1;
        if found.get(next).is_some_and(|t| t.is_punct('(')) {
            next = closing(found, next, '(', ')');
        }
        if found.get(next).is_some_and(|t| t.is_ident("use")) {
            problems.push(format!(
                "{name}:{line}: {SHARED_STATE} re-exports with `pub use`: {rule}"
            ));
        }
    }
    for literal in code.strings.iter().filter(|l| is_route_path(&l.text)) {
        problems.push(format!(
            "{name}:{}: {SHARED_STATE} has the route path `{}`: {rule}",
            literal.line, literal.text
        ));
    }
}

/// More than one route path in a file that is not an area's `routes.rs`.
fn lists_no_paths(name: &str, strings: &[Literal], problems: &mut Vec<String>) {
    let paths: Vec<&Literal> = strings.iter().filter(|l| is_route_path(&l.text)).collect();
    if let [first, _, ..] = paths.as_slice() {
        let named: Vec<String> = paths.iter().map(|l| format!("`{}`", l.text)).collect();
        problems.push(format!(
            "{name}:{}: a list of route paths ({}) outside a {ROUTES_FILE}: each area signs up its own routes in its own {ROUTES_FILE}",
            first.line,
            named.join(", ")
        ));
    }
}

/// Whether `text` is shaped like a route path: letters, digits and
/// `-_./{}*`, with a letter, and either starting with `/`, or starting
/// with a letter or digit and holding a `/` but no `.`, no `{}` and no
/// MIME type.
fn is_route_path(text: &str) -> bool {
    let path_chars = |rest: &str| {
        rest.chars().any(|c| c.is_ascii_alphabetic())
            && rest
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./{}*".contains(c))
    };
    match text.strip_prefix('/') {
        Some(rest) => path_chars(rest),
        None => {
            text.starts_with(|c: char| c.is_ascii_alphanumeric())
                && text.contains('/')
                && !text.contains('.')
                && !text.contains("{}")
                && !text
                    .split_once('/')
                    .is_some_and(|(top, _)| MIME_TYPES.contains(&top))
                && path_chars(text)
        }
    }
}

#[cfg(test)]
#[path = "registry-tests.rs"]
mod tests;
