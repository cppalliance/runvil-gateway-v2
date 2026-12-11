//! What programs holding the key are not shown (S-3.9): paths in texts are
//! replaced with `<path>` (S-3.10), and a model name that is a location
//! (S-9.8) is given as its location code (S-3.11). Also the public name of
//! such a model (S-9.9).

use hmac::Hmac;
use hmac::KeyInit as _;
use hmac::Mac as _;
use rand::TryRng as _;
use sha2::Sha256;
use std::fmt;
/// What replaces a path.
const PATH: &str = "<path>";

/// The secret location codes are made with, chosen at each start
/// (S-3.11). Never shown by `Debug`.
pub(crate) struct Codes([u8; 32]);

impl fmt::Debug for Codes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Codes(<redacted>)")
    }
}

impl Codes {
    /// Codes with a fresh secret from the operating system's random
    /// source, or why there is none.
    pub(crate) fn new() -> Result<Self, String> {
        let mut secret = [0u8; 32];
        rand::rngs::SysRng
            .try_fill_bytes(&mut secret)
            .map_err(|error| error.to_string())?;
        Ok(Self(secret))
    }

    /// Codes with this secret, for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(byte: u8) -> Self {
        Self([byte; 32])
    }

    /// `path`'s location code: `loc:` and the first 32 lower-case
    /// hexadecimal digits of HMAC-SHA256 of its text; an empty path has
    /// none.
    pub(crate) fn code(&self, path: &str) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).ok()?;
        mac.update(path.as_bytes());
        let digits = crate::log::digest::hex_encode(&mac.finalize().into_bytes()[..16]);
        Some(format!("loc:{digits}"))
    }
}

/// Whether the model name `name` is a location (S-9.8): it starts with
/// `/` or `\`, or with a letter, `:` and `\` or `/`.
pub(crate) fn is_location(name: &str) -> bool {
    let bytes = name.as_bytes();
    name.starts_with(['/', '\\'])
        || (bytes.first().is_some_and(u8::is_ascii_alphabetic)
            && bytes.get(1) == Some(&b':')
            && matches!(bytes.get(2), Some(b'\\' | b'/')))
}

/// The public name of a model named `name` (S-9.9); a name that is not a
/// location is its own public name.
pub(crate) fn public_name(name: &str) -> String {
    if !is_location(name) {
        return name.to_owned();
    }
    let slashed = name.replace('\\', "/");
    let parts: Vec<&str> = slashed.split('/').collect();
    for pair in parts.windows(2) {
        if let [first, "snapshots"] = pair
            && let Some(rest) = first.strip_prefix("models--")
        {
            return rest.replace("--", "/");
        }
    }
    let last = slashed
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or_default();
    let stem = match last.len().checked_sub(5) {
        Some(at)
            if last
                .get(at..)
                .is_some_and(|end| end.eq_ignore_ascii_case(".gguf")) =>
        {
            last.get(..at).unwrap_or_default()
        }
        _ => last,
    };
    if stem.is_empty() {
        name.to_owned()
    } else {
        stem.to_owned()
    }
}

/// Whether `c` may be in a part of a path.
fn in_part(c: char) -> bool {
    !matches!(c, '\\' | '/' | '\n' | '\r' | '"' | ':' | ';' | ',' | '=')
}

/// The length of the part at `at`: no part starts with a space, and a
/// part's trailing spaces are not its own.
fn part(chars: &[char], at: usize) -> usize {
    if chars.get(at) == Some(&' ') {
        return 0;
    }
    let mut end = at;
    while chars.get(end).is_some_and(|c| in_part(*c)) {
        end += 1;
    }
    while end > at && chars.get(end - 1) == Some(&' ') {
        end -= 1;
    }
    end - at
}

/// Where a path whose parts start at `at` ends: a part (maybe none), then
/// `\` or `/` and a part, again and again.
fn parts_end(chars: &[char], at: usize) -> usize {
    let mut end = at + part(chars, at);
    while matches!(chars.get(end), Some('\\' | '/')) {
        let next = part(chars, end + 1);
        if next == 0 && !matches!(chars.get(end + 1), Some('\\' | '/')) {
            return if chars.get(end + 1) == Some(&' ') {
                end
            } else {
                end + 1
            };
        }
        end += 1 + next;
    }
    end
}

/// Whether `chars` at `at` starts with `word`, letter case ignored.
fn starts_with(chars: &[char], at: usize, word: &str) -> bool {
    word.chars().enumerate().all(|(i, w)| {
        chars
            .get(at + i)
            .is_some_and(|c| c.eq_ignore_ascii_case(&w))
    })
}

/// Replaces every span `found` reports (its end, from a start allowed
/// after the character before it) with `<path>`.
fn replace(
    chars: &[char],
    allowed_after: impl Fn(char) -> bool,
    found: impl Fn(&[char], usize) -> Option<usize>,
) -> Vec<char> {
    let mut out = Vec::with_capacity(chars.len());
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let after_ok = at == 0
            || chars
                .get(at - 1)
                .is_some_and(|before| allowed_after(*before));
        if let Some(end) = found(chars, at).filter(|end| after_ok && *end > at) {
            out.extend(PATH.chars());
            at = end;
        } else {
            out.push(c);
            at += 1;
        }
    }
    out
}

/// Step 1: a `file:` or `filesystem:` address at `at`.
fn file_address(chars: &[char], at: usize) -> Option<usize> {
    let mut end = ["filesystem:", "file:"]
        .into_iter()
        .find(|prefix| starts_with(chars, at, prefix))
        .map(|prefix| at + prefix.len())?;
    while chars.get(end) == Some(&'/') {
        end += 1;
    }
    if starts_with(chars, end, "localhost") {
        end += "localhost".len();
    }
    if chars.get(end).is_some_and(char::is_ascii_alphabetic) && chars.get(end + 1) == Some(&':') {
        end += 2;
    }
    Some(parts_end(chars, end))
}

/// Step 2: an absolute path at `at`: `\\<computer>\`, a drive `X:\` or
/// `X:/`, or `/` and a part.
fn absolute(chars: &[char], at: usize) -> Option<usize> {
    match (chars.get(at), chars.get(at + 1), chars.get(at + 2)) {
        (Some('\\'), Some('\\'), _) => {
            let host = part(chars, at + 2);
            (host > 0 && matches!(chars.get(at + 2 + host), Some('\\' | '/')))
                .then(|| parts_end(chars, at + 2 + host))
        }
        (Some(letter), Some(':'), Some('\\' | '/')) if letter.is_ascii_alphabetic() => {
            Some(parts_end(chars, at + 2))
        }
        (Some('/'), _, _) => (part(chars, at + 1) > 0).then(|| parts_end(chars, at)),
        _ => None,
    }
}

/// Step 3: `<path>` at `at` followed by runs of a separator, an optional
/// space and a part, each followed by `\` or `/` and a part.
fn listed_after(chars: &[char], at: usize) -> Option<usize> {
    let path: Vec<char> = PATH.chars().collect();
    if chars.get(at..at + path.len()) != Some(path.as_slice()) {
        return None;
    }
    let mut end = at + path.len();
    while matches!(chars.get(end), Some(':' | ';' | ',' | '=')) {
        let mut next = end + 1;
        if chars.get(next) == Some(&' ') {
            next += 1;
        }
        let first = part(chars, next);
        if first == 0 {
            break;
        }
        next += first;
        let mut joined = false;
        while matches!(chars.get(next), Some('\\' | '/')) {
            let more = part(chars, next + 1);
            if more == 0 {
                break;
            }
            next += 1 + more;
            joined = true;
        }
        if !joined {
            break;
        }
        end = next;
    }
    (end > at + path.len()).then_some(end)
}

/// `text` with each path replaced with `<path>` (S-3.10).
pub(crate) fn hide_paths(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let chars = replace(
        &chars,
        |c| !(c.is_alphanumeric() || matches!(c, '_' | '.' | '-')),
        file_address,
    );
    let chars = replace(
        &chars,
        |c| !(c.is_alphanumeric() || matches!(c, '_' | ':' | '/' | '.')),
        absolute,
    );
    replace(&chars, |_| true, listed_after)
        .into_iter()
        .collect()
}

#[cfg(test)]
#[path = "hide-tests.rs"]
mod tests;
