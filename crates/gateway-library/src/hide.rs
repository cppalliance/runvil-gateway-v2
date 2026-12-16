//! Per-boot HMAC-SHA256 `loc:` location codes, `<path>` redaction,
//! and public model name derivation.
use crate::error::LibraryError;
pub use gateway_platform::{is_location_name as is_location, public_model_name as public_name};
use hmac::{Hmac, KeyInit as _, Mac as _};
use rand::TryRng as _;
use sha2::Sha256;
use std::fmt;

const PATH: &str = "<path>";

/// Per-boot HMAC-SHA256 key generating opaque `loc:` location codes.
/// All fields are private and `Debug` redacts the secret.
pub struct Codes([u8; 32]);

impl fmt::Debug for Codes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Codes(<redacted>)")
    }
}

impl Codes {
    /// Generates a new [`Codes`] handle from OS CSPRNG bytes.
    ///
    /// # Errors
    /// Returns [`LibraryError::Codes`] if the OS RNG fails.
    pub fn new() -> Result<Self, LibraryError> {
        let mut secret = [0u8; 32];
        rand::rngs::SysRng
            .try_fill_bytes(&mut secret)
            .map_err(|error| LibraryError::Codes {
                message: error.to_string(),
            })?;
        Ok(Self(secret))
    }

    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(byte: u8) -> Self {
        Self([byte; 32])
    }

    /// Computes `loc:<32-hex>` for a non-empty `path`.
    #[must_use]
    pub fn code(&self, path: &str) -> Option<String> {
        if path.is_empty() {
            return None;
        }
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.0).ok()?;
        mac.update(path.as_bytes());
        let digits = gateway_platform::hex_encode(&mac.finalize().into_bytes()[..16]);
        Some(format!("loc:{digits}"))
    }
}

fn in_part(c: char) -> bool {
    !matches!(c, '\\' | '/' | '\n' | '\r' | '"' | ':' | ';' | ',' | '=')
}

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

fn starts_with(chars: &[char], at: usize, word: &str) -> bool {
    word.chars().enumerate().all(|(i, w)| {
        chars
            .get(at + i)
            .is_some_and(|c| c.eq_ignore_ascii_case(&w))
    })
}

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

/// Replaces every absolute path, `file:` URI, or path list in `text` with
/// `<path>`.
#[must_use]
pub fn hide_paths(text: &str) -> String {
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
