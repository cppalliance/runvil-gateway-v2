//! Hiding keys in log lines (S-3.15, S-21.11 to S-21.13, S-21.26, S-21.28,
//! S-21.29).
//!
//! Every line is passed through these rules in order, each replacing what it
//! finds with [`REDACTED`]: the Gateway's own key and other known secrets by
//! their exact value, case kept (S-21.28); quoted name-value pairs
//! (S-21.12); a quoted value after a plain secret name (S-21.29); the
//! password in an address, the value after `Bearer `, after a key option,
//! and after a key name (S-21.11); then the well-known key shapes (S-21.13,
//! S-21.26, `shapes`).
//! Matching works on ASCII bytes only, so a line is only ever cut where a
//! character starts.
//!
//! The owner's decision (PLAN.md, 2026-11-18, "Quoted secrets in the log"):
//! a quoted value is hidden up to its closing quote, also after an option
//! or `Bearer`, with quotes written with a backslash, with spaces or tabs
//! beside `=` or `:`, and with a value quoted differently from its name.

/// What a hidden value is replaced by.
pub(crate) const REDACTED: &str = "<redacted>";

/// Names whose quoted value is hidden (S-21.12), each optionally starting
/// `x-`.
const QUOTED_NAMES: &[&str] = &[
    "api_key",
    "api-key",
    "apikey",
    "access_token",
    "hf_token",
    "token",
    "secret",
    "password",
    "passwd",
    "authorization",
    "cookie",
];

/// Options whose value is hidden (S-21.11).
const OPTIONS: &[&str] = &[
    "--api-key",
    "--hf-token",
    "--token",
    "--password",
    "--secret",
];

/// Names whose `name=value` or `name: value` is hidden (S-21.11).
const NAMES: &[&str] = &[
    "api_key",
    "access_token",
    "token",
    "secret",
    "password",
    "passwd",
    "authorization",
    "cookie",
    "sig",
];

/// Hides keys in `line`; `secrets` are hidden wherever their exact value
/// appears.
pub(crate) fn mask(line: &str, secrets: &[String]) -> String {
    let mut text = hide_values(line, secrets);
    let rules: [Rule; 6] = [
        quoted_pair,
        quoted_after_name,
        address_password,
        after_bearer,
        after_option,
        after_name,
    ];
    for rule in rules {
        text = rewrite(&text, rule);
    }
    // The key shapes last; they remember where a web token cannot start, so
    // a long line is read through once (`shapes::Seen`).
    let mut seen = self::Seen::default();
    rewrite(&text, |bytes, at| key_shape(bytes, at, &mut seen))
}

/// `text` with each of `secrets` hidden wherever its exact value appears,
/// case kept (S-21.28), and the Gateway's named keys hidden by their shape,
/// as it keeps no value of theirs (S-3.16); nothing else is changed. The
/// request monitor hides keys this way only (decision 579).
pub(crate) fn hide_values(text: &str, secrets: &[String]) -> String {
    let mut text = text.to_owned();
    for secret in secrets.iter().filter(|secret| !secret.is_empty()) {
        if text.contains(secret.as_str()) {
            text = text.replace(secret.as_str(), REDACTED);
        }
    }
    if text.contains("rvgw-") {
        text = rewrite(&text, self::named_key);
    }
    text
}

/// A rule: given a line's bytes and a position, the span `(start, end)` to
/// hide, with `start` at or after the position and `end` after `start`, or
/// `None`.
type Rule = fn(&[u8], usize) -> Option<(usize, usize)>;

/// Runs `rule` at every position of `text`, in order.
fn rewrite(text: &str, mut rule: impl FnMut(&[u8], usize) -> Option<(usize, usize)>) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match rule(bytes, at) {
            Some((start, end)) if start >= at && end > start && end <= bytes.len() => {
                out.extend_from_slice(&bytes[at..start]);
                out.extend_from_slice(REDACTED.as_bytes());
                at = end;
            }
            _ => {
                out.push(bytes[at]);
                at += 1;
            }
        }
    }
    String::from_utf8(out)
        .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// Whether `bytes` at `at` starts with `word`, letter case ignored.
fn starts_with_ignoring_case(bytes: &[u8], at: usize, word: &str) -> bool {
    bytes
        .get(at..at + word.len())
        .is_some_and(|part| part.eq_ignore_ascii_case(word.as_bytes()))
}

/// Whether the byte before `at` cannot be part of a word (so a name starts
/// at `at`): the start of the line, or anything but a letter or digit.
fn starts_word(bytes: &[u8], at: usize) -> bool {
    at == 0 || !bytes[at - 1].is_ascii_alphanumeric()
}

/// Whether `byte` may be part of a key (S-21.13): a letter, digit, `_` or
/// `-`.
fn is_key_char(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-'
}

/// The end of the run of bytes from `start` that `keep` accepts.
fn run_end(bytes: &[u8], start: usize, keep: impl Fn(u8) -> bool) -> usize {
    let mut end = start;
    while end < bytes.len() && keep(bytes[end]) {
        end += 1;
    }
    end
}

/// The position after any spaces or tabs from `at`.
fn skip_blanks(bytes: &[u8], at: usize) -> usize {
    run_end(bytes, at, |byte| byte == b' ' || byte == b'\t')
}

/// A quote mark: `"` or `'`, written plainly or with a backslash before it
/// (`\"`, as when a JSON line is logged inside another).
#[derive(Clone, Copy, PartialEq, Eq)]
struct Quote {
    /// The quote character.
    mark: u8,
    /// Whether it is written with a backslash before it.
    escaped: bool,
}

impl Quote {
    /// How many bytes the quote takes.
    fn len(self) -> usize {
        if self.escaped { 2 } else { 1 }
    }
}

/// The quote mark at `at`, if any.
fn quote_at(bytes: &[u8], at: usize) -> Option<Quote> {
    let (mark, escaped) = match *bytes.get(at)? {
        b'\\' => (*bytes.get(at + 1)?, true),
        mark => (mark, false),
    };
    matches!(mark, b'"' | b'\'').then_some(Quote { mark, escaped })
}

/// The owner's decision (PLAN.md, 2026-11-18, "Quoted secrets in the log"):
/// a value starting at `start` with a quote mark (plain or with a backslash)
/// is hidden up to its closing quote, or to the end of the line when there
/// is none, keeping both quotes. Text glued after the closing quote
/// (`"abc"def`, one value to a shell) is hidden too, up to where `rest`
/// (the rule's unquoted value end) stops; the whole value, quotes included,
/// is then hidden, so no lone quote is left for a later rule to read as
/// unclosed.
/// Gives the hidden part (empty for a bare `""`, which is left alone) and
/// where the value ends; `None` when the value does not start with a quote.
fn quoted_value(
    bytes: &[u8],
    start: usize,
    rest: impl Fn(&[u8], usize) -> usize,
) -> Option<((usize, usize), usize)> {
    let quote = quote_at(bytes, start)?;
    let inner = start + quote.len();
    let Some(close) = closing_quote(bytes, inner, quote) else {
        return Some(((inner, bytes.len()), bytes.len()));
    };
    let after = close + quote.len();
    let glued = rest(bytes, after);
    Some(if glued > after {
        ((start, glued), glued)
    } else {
        ((inner, close), after)
    })
}

/// The end of an option's value from `start`: up to white space.
fn option_value_end(bytes: &[u8], start: usize) -> usize {
    run_end(bytes, start, |byte| !byte.is_ascii_whitespace())
}

/// S-21.12: `"name": "value"` for a key name; the value inside its quotes,
/// backslash escapes allowed. The owner's decision (PLAN.md, 2026-11-18,
/// "Quoted secrets in the log"): the quotes may be single or double, written
/// with a backslash (`\"name\": \"value\"`), and the value's quote kind may
/// differ from the name's. Its follow-up answers: `=` may stand for `:`
/// (`"password"="x"`), and a value with no closing quote is hidden to the
/// end of the line.
fn quoted_pair(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let quote = quote_at(bytes, at)?;
    let name_start = at + quote.len();
    let name_end = run_end(bytes, name_start, is_key_char);
    if quote_at(bytes, name_end) != Some(quote) {
        return None;
    }
    let name = bytes[name_start..name_end].to_ascii_lowercase();
    let name = name.strip_prefix(b"x-").unwrap_or(&name);
    if !QUOTED_NAMES.iter().any(|known| known.as_bytes() == name) {
        return None;
    }
    let name_close = name_end + quote.len();
    let separator = skip_blanks(bytes, name_close);
    let equals = match bytes.get(separator) {
        Some(b':') => false,
        Some(b'=') => true,
        _ => return None,
    };
    let open = skip_blanks(bytes, separator + 1);
    // With `=`, a quoted name is treated like a plain one (S-21.11): text
    // glued after the closing quote is hidden, and so is an unquoted value
    // written with no spaces.
    if equals {
        let spaced = separator > name_close || open > separator + 1;
        return value_span(bytes, open, spaced);
    }
    let (hidden, _) = quoted_value(bytes, open, |_, after| after)?;
    non_empty(hidden)
}

/// S-21.29 (DECISIONS.md D-106, D-125): a quoted value after a name of
/// S-21.11's or S-21.12's list (each optionally starting `x-`, letter case
/// ignored, matched as a whole word) and `=` or `:` with any spaces around
/// it is hidden whole, quotes kept, backslash escapes allowed; a quote left
/// open hides the rest of the line. Runs before S-21.11's rules, which
/// stop a value at a quote. Options are [`after_option`]'s.
fn quoted_after_name(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if at > 0 && is_key_char(bytes[at - 1]) {
        return None;
    }
    let name_end = run_end(bytes, at, is_key_char);
    let name = bytes[at..name_end].to_ascii_lowercase();
    let bare = name.strip_prefix(b"x-").unwrap_or(&name);
    if !QUOTED_NAMES
        .iter()
        .chain(NAMES)
        .any(|known| known.as_bytes() == bare)
    {
        return None;
    }
    let separator = skip_blanks(bytes, name_end);
    if !matches!(bytes.get(separator), Some(b'=' | b':')) {
        return None;
    }
    let open = skip_blanks(bytes, separator + 1);
    let (hidden, _) = quoted_value(bytes, open, value_end)?;
    non_empty(hidden)
}

/// The position of the `quote` that closes a value starting at `start`,
/// backslash escapes allowed, or `None` when the line ends first. For a
/// quote written `\"`, the text is itself escaped once more: `\\` stands for
/// a backslash, which escapes what follows it.
fn closing_quote(bytes: &[u8], start: usize, quote: Quote) -> Option<usize> {
    let mut end = start;
    while end < bytes.len() {
        match bytes[end] {
            b'\\' if quote.escaped => match bytes.get(end + 1) {
                Some(&mark) if mark == quote.mark => return Some(end),
                Some(b'\\') => {
                    end += 2;
                    end += if bytes.get(end) == Some(&b'\\') { 2 } else { 1 };
                }
                _ => end += 2,
            },
            b'\\' => end += 2,
            byte if byte == quote.mark && !quote.escaped => return Some(end),
            _ => end += 1,
        }
    }
    None
}

/// S-21.11: the password in `<user>:<password>@` inside an address.
fn address_password(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if bytes.get(at..at + 3) != Some(b"://") {
        return None;
    }
    let start = at + 3;
    let end = run_end(bytes, start, |byte| {
        !matches!(byte, b'/' | b'?' | b'#' | b'"' | b'\'' | b'<' | b'>')
            && !byte.is_ascii_whitespace()
    });
    let authority = &bytes[start..end];
    let at_sign = authority.iter().rposition(|&byte| byte == b'@')?;
    let colon = authority[..at_sign].iter().position(|&byte| byte == b':')?;
    let password = (start + colon + 1, start + at_sign);
    (password.1 > password.0).then_some(password)
}

/// The end of a value from `start`: up to white space, `&`, `,`, `;` or a
/// quote.
fn value_end(bytes: &[u8], start: usize) -> usize {
    run_end(bytes, start, |byte| {
        !byte.is_ascii_whitespace() && !matches!(byte, b'&' | b',' | b';' | b'"' | b'\'')
    })
}

/// S-21.11: the value after `Bearer `.
fn after_bearer(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if !starts_word(bytes, at) || !starts_with_ignoring_case(bytes, at, "bearer") {
        return None;
    }
    let start = skip_blanks(bytes, at + "bearer".len());
    if start == at + "bearer".len() {
        return None;
    }
    if let Some((hidden, _)) = quoted_value(bytes, start, value_end) {
        return non_empty(hidden);
    }
    let end = value_end(bytes, start);
    (end > start).then_some((start, end))
}

/// `span` unless it is empty.
fn non_empty(span: (usize, usize)) -> Option<(usize, usize)> {
    (span.1 > span.0).then_some(span)
}

/// Where a value after `=` (or, when `colon`, `:`) at `after` starts, and
/// whether spaces or tabs were written beside the separator other than the
/// usual ones after `:`. The owner's decision (PLAN.md, 2026-11-18, and its
/// follow-up answers): such spaces are allowed only before a quoted value,
/// so engine lines like `BOS token = 151643` stay readable.
fn after_separator(bytes: &[u8], after: usize, colon: bool) -> Option<(usize, bool)> {
    let separator = skip_blanks(bytes, after);
    let is_colon = match bytes.get(separator) {
        Some(b'=') => false,
        Some(b':') if colon => true,
        _ => return None,
    };
    let start = skip_blanks(bytes, separator + 1);
    let spaced = separator > after || (!is_colon && start > separator + 1);
    Some((start, spaced))
}

/// The hidden part of a key name's value from `start`: a quoted value as
/// [`quoted_value`] says; otherwise `None` when `spaced`, or up to
/// [`value_end`].
fn value_span(bytes: &[u8], start: usize, spaced: bool) -> Option<(usize, usize)> {
    if let Some((hidden, _)) = quoted_value(bytes, start, value_end) {
        return non_empty(hidden);
    }
    if spaced {
        return None;
    }
    non_empty((start, value_end(bytes, start)))
}

/// S-21.11: the value after `--api-key` and the other key options, written
/// after a space or `=`.
fn after_option(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let option = OPTIONS
        .iter()
        .find(|option| starts_with_ignoring_case(bytes, at, option))?;
    let after = at + option.len();
    let start = match bytes.get(after) {
        Some(b'=') => skip_blanks(bytes, after + 1),
        Some(b' ' | b'\t') => skip_blanks(bytes, after),
        _ => return None,
    };
    // A quoted value, `=` with spaces beside it allowed, is hidden inside its
    // quotes; any other value is hidden as the spec says, never less.
    if let Some((separated, _)) = after_separator(bytes, after, false)
        && let Some((hidden, _)) = quoted_value(bytes, separated, option_value_end)
    {
        return non_empty(hidden);
    }
    if let Some((hidden, _)) = quoted_value(bytes, start, option_value_end) {
        return non_empty(hidden);
    }
    let end = option_value_end(bytes, start);
    non_empty((start, end))
}

/// S-21.11: the value of a key name written `name=value` or `name: value`.
/// For `authorization`, a scheme word and the credentials after it are both
/// hidden.
fn after_name(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    if !starts_word(bytes, at) {
        return None;
    }
    let name = NAMES
        .iter()
        .find(|name| starts_with_ignoring_case(bytes, at, name))?;
    let (start, spaced) = after_separator(bytes, at + name.len(), true)?;
    let quoted = quote_at(bytes, start).is_some();
    let (start, mut end) = value_span(bytes, start, spaced)?;
    let scheme = &bytes[start..end];
    if *name == "authorization"
        && !quoted
        && scheme.iter().all(u8::is_ascii_alphabetic)
        && bytes.get(end) == Some(&b' ')
    {
        let credentials = match quoted_value(bytes, end + 1, value_end) {
            Some((hidden, value_end)) if hidden.1 > hidden.0 => value_end,
            _ => value_end(bytes, end + 1),
        };
        if credentials > end + 1 {
            end = credentials;
        }
    }
    Some((start, end))
}

/// Key prefixes followed by at least 16 key characters (S-21.13, S-21.26),
/// longest first where one starts another.
const PREFIXES: &[&str] = &[
    "github_pat_",
    "ghp_",
    "gho_",
    "ghu_",
    "ghs_",
    "ghr_",
    "glpat-",
    "hf_",
    "sk-",
    "gsk_",
    "xai-",
    NAMED_KEY,
];

/// The Gateway's own named keys (S-3.16): `rvgw-` and 48 hexadecimal
/// digits. The Gateway keeps only their hash, so it hides them by their
/// shape (proposed decision 2 of PLAN-27.md).
const NAMED_KEY: &str = "rvgw-";

/// A named key at `at`, for the places that otherwise hide keys by their
/// value only (the request monitor).
pub(crate) fn named_key(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    bytes[at..]
        .starts_with(NAMED_KEY.as_bytes())
        .then(|| min_run(bytes, at, at + NAMED_KEY.len()))
        .flatten()
}

/// How many key characters must follow a prefix.
const MIN_KEY_RUN: usize = 16;

/// What one line's reading has learnt so far: before which place no web
/// token can start. A web token's first part runs to the end of its run of
/// key characters, so every `eyJ` inside the same run reaches the same
/// parts: when one fails, the others do too, and are not read again.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    no_token_before: usize,
}

/// S-21.13 and S-21.26: a well-known key shape starting at `at`, the
/// places of one line asked in order with the same `seen`.
pub(crate) fn key_shape(bytes: &[u8], at: usize, seen: &mut Seen) -> Option<(usize, usize)> {
    let rest = &bytes[at..];
    for prefix in PREFIXES {
        if rest.starts_with(prefix.as_bytes()) {
            return min_run(bytes, at, at + prefix.len());
        }
    }
    if rest.starts_with(b"xox")
        && rest.get(3).is_some_and(u8::is_ascii_alphabetic)
        && rest.get(4) == Some(&b'-')
    {
        return min_run(bytes, at, at + 5);
    }
    if rest.starts_with(b"AIza") {
        return fixed_run(bytes, at, at + 4, 35, is_key_char);
    }
    if rest.starts_with(b"AKIA") || rest.starts_with(b"ASIA") {
        return fixed_run(bytes, at, at + 4, 16, |byte| {
            byte.is_ascii_uppercase() || byte.is_ascii_digit()
        });
    }
    if rest.starts_with(b"eyJ") {
        if at < seen.no_token_before {
            return None;
        }
        let found = web_token(bytes, at);
        if found.is_none() {
            seen.no_token_before = run_end(bytes, at, is_key_char);
        }
        return found;
    }
    None
}

/// A prefix at `at` followed, from `start`, by at least [`MIN_KEY_RUN`] key
/// characters, taken to the end of the run.
fn min_run(bytes: &[u8], at: usize, start: usize) -> Option<(usize, usize)> {
    let end = run_end(bytes, start, is_key_char);
    (end - start >= MIN_KEY_RUN).then_some((at, end))
}

/// A prefix at `at` followed, from `start`, by exactly `length` characters
/// `keep` accepts.
fn fixed_run(
    bytes: &[u8],
    at: usize,
    start: usize,
    length: usize,
    keep: impl Fn(u8) -> bool,
) -> Option<(usize, usize)> {
    let part = bytes.get(start..start + length)?;
    part.iter()
        .all(|&byte| keep(byte))
        .then_some((at, start + length))
}

/// A JSON web token at `at`: three base64url parts joined by `.`.
fn web_token(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    let mut end = at;
    for part in 0..3 {
        if part > 0 {
            if bytes.get(end) != Some(&b'.') {
                return None;
            }
            end += 1;
        }
        let part_end = run_end(bytes, end, is_key_char);
        if part_end == end {
            return None;
        }
        end = part_end;
    }
    Some((at, end))
}

#[cfg(test)]
#[path = "mask-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "mask-speed-tests.rs"]
mod speed_tests;
