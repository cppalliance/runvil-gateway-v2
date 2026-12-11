//! A model's own control words (S-5.23): text in a conversation that copies
//! them could start a new turn in the prompt, so each running model gets
//! two lists, "full" and "turn boundary", built once on its first chat from
//! its vocabulary, its chat template and its special tokens. A model with
//! no words gets the fallback lists (S-5.26). [`Cell`] holds a model's
//! lists beside its template; chats disarm with them (S-5.24, S-5.25).

use crate::library::gguf::Source;
use std::collections::HashSet;
use std::sync::Arc;
use std::sync::OnceLock;
/// Mistral's labels, which are never control words (S-5.23).
const LABELS: [&str; 3] = ["[ARGS]", "[CALL_ID]", "[TOOL_CONTENT]"];

/// The roles a template that builds `<|` + role + `|>` adds (S-5.23).
const ROLES: [&str; 8] = [
    "system",
    "user",
    "assistant",
    "tool",
    "ipython",
    "function",
    "developer",
    "human",
];

/// The most words kept for one model.
const WORD_LIMIT: usize = 30_000;

/// A model's two lists (S-5.23).
#[derive(Debug)]
pub(crate) struct Words {
    /// Every word.
    pub(crate) full: Matcher,
    /// The words that match the fallback turn-boundary list, plus any the
    /// fallback list does not know.
    pub(crate) turn: Matcher,
}

impl Words {
    /// The fallback lists (S-5.26).
    pub(crate) fn fallback() -> Self {
        Self {
            full: self::full(),
            turn: self::turn_boundary(),
        }
    }

    /// The lists of a model with `source` read from its file (`None` when
    /// it could not be read) and the chat template `template` its server
    /// reports (else the file's own).
    pub(crate) fn of(source: Option<&Source>, template: Option<&str>) -> Self {
        let known = self::full();
        let vocabulary: HashSet<&str> = source.map_or_else(HashSet::new, |source| {
            source.tokens.iter().map(String::as_str).collect()
        });
        let mut words: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut keep = |word: &str| {
            if words.len() < WORD_LIMIT && !LABELS.contains(&word) && seen.insert(word.to_owned()) {
                words.push(word.to_owned());
            }
        };
        for token in &vocabulary {
            if known.finds(token) {
                keep(token);
            }
        }
        let template = template.or_else(|| source.and_then(|source| source.template.as_deref()));
        if let Some(text) = template {
            let found = self::read(text);
            for word in &found.delimiters {
                if vocabulary.contains(word.as_str()) || known.finds(word) {
                    keep(word);
                }
            }
            for (name, token) in source.map_or(&[][..], |source| &source.specials[..]) {
                if found.variables.contains(name) {
                    keep(token);
                }
            }
            if found.builds_roles {
                for role in ROLES {
                    keep(&format!("<|{role}|>"));
                }
            }
            for prefix in &found.builds_names {
                keep(&format!("{prefix}example>"));
            }
        }
        if words.is_empty() {
            return Self::fallback();
        }
        let boundary = self::turn_boundary();
        let turn: Vec<&str> = words
            .iter()
            .map(String::as_str)
            .filter(|word| boundary.finds(word) || !known.finds(word))
            .collect();
        Self {
            full: Matcher::of(&words.iter().map(String::as_str).collect::<Vec<_>>(), false),
            turn: Matcher::of(&turn, false),
        }
    }
}

/// A model's lists, built on its first chat and kept with its running
/// server (cloned handles share them).
#[derive(Debug, Clone, Default)]
pub(crate) struct Cell(Arc<OnceLock<Arc<Words>>>);

/// A cache is not part of what an upstream is: two are always equal.
impl PartialEq for Cell {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

impl Eq for Cell {}

impl Cell {
    /// The lists, when built.
    pub(crate) fn get(&self) -> Option<Arc<Words>> {
        self.0.get().cloned()
    }

    /// The lists, built by `build` when this is the first time.
    pub(crate) fn get_or_build(&self, build: impl FnOnce() -> Words) -> Arc<Words> {
        Arc::clone(self.0.get_or_init(|| Arc::new(build())))
    }
}

/// The words kept in the turn-boundary list.
const BOUNDARY: [&str; 54] = [
    "<|im_start|>",
    "<|im_end|>",
    "<|endoftext|>",
    "<|vision_start|>",
    "<tool_response>",
    "</tool_response>",
    "<|begin_of_text|>",
    "<|start_header_id|>",
    "<|end_header_id|>",
    "<|eot_id|>",
    "<|image|>",
    "<s>",
    "</s>",
    "[INST]",
    "[/INST]",
    "<<SYS>>",
    "<</SYS>>",
    "<|message|>",
    "<|end|>",
    "<|return|>",
    "<|call|>",
    "<|system|>",
    "<|user|>",
    "<|assistant|>",
    "[gMASK]",
    "<|im_user|>",
    "<|im_assistant|>",
    "<|im_system|>",
    "<|im_middle|>",
    "<｜begin▁of▁sentence｜>",
    "<｜end▁of▁sentence｜>",
    "<｜User｜>",
    "<｜Assistant｜>",
    "<｜tool▁outputs▁begin｜>",
    "<｜tool▁outputs▁end｜>",
    "<｜tool▁output▁begin｜>",
    "<｜tool▁output▁end｜>",
    "<|START_OF_TURN_TOKEN|>",
    "<|END_OF_TURN_TOKEN|>",
    "<|SYSTEM_TOKEN|>",
    "<|USER_TOKEN|>",
    "<|CHATBOT_TOKEN|>",
    "<start_of_turn>",
    "<end_of_turn>",
    "[SYSTEM_PROMPT]",
    "[AVAILABLE_TOOLS]",
    "[TOOL_RESULTS]",
    "[PREFIX]",
    "[MIDDLE]",
    "[SUFFIX]",
    "<|tool|>",
    "<start_of_image>",
    "<bos>",
    "<eos>",
];

/// The thinking, channel and tool-call words (full list only).
const CALLS: [&str; 15] = [
    "<think>",
    "</think>",
    "<|channel|>",
    "<tool_call>",
    "</tool_call>",
    "<function=",
    "<parameter=",
    "<function name=\"",
    "<|tool_calls_section_begin|>",
    "[TOOL_CALLS]",
    "<｜tool▁calls▁begin｜>",
    "<｜tool▁calls▁end｜>",
    "<｜tool▁call▁begin｜>",
    "<｜tool▁call▁end｜>",
    "<｜tool▁sep｜>",
];

/// The turn-boundary words.
fn boundary() -> Vec<&'static str> {
    BOUNDARY.to_vec()
}

/// The full list: every word.
pub(crate) fn full() -> Matcher {
    let mut words = boundary();
    words.extend(CALLS);
    Matcher::of(&words, true)
}

/// The turn-boundary list.
pub(crate) fn turn_boundary() -> Matcher {
    Matcher::of(&boundary(), true)
}

use std::collections::HashMap;
/// The longest run of "any" characters (a name or a value) a word may
/// match, so a hostile text costs a bounded scan at each place.
const ANY_LIMIT: usize = 200;

/// The separators a full-width word's name may carry, for each of its
/// separators (`▁`, `_` or a space).
const SEPARATORS: [&str; 4] = ["▁", "_", "\\_", " "];

/// One part of a word.
#[derive(Debug, Clone)]
enum Piece {
    /// This text.
    Text(String),
    /// The longest of these texts that is there.
    OneOf(Vec<String>),
    /// One or more characters that are none of these.
    Any(&'static [char]),
    /// One or more spaces.
    Spaces,
}

/// A word as its parts.
type Pattern = Vec<Piece>;

/// A list of words, ready to be found in text.
#[derive(Debug, Clone, Default)]
pub(crate) struct Matcher {
    /// The words, by the first two characters of their first text.
    index: HashMap<(char, char), Vec<Pattern>>,
}

impl Matcher {
    /// The matcher of `words`; with `either_closing`, a `<|...|>` word also
    /// matches with `>` for its closing `|>` (S-5.26).
    pub(crate) fn of(words: &[&str], either_closing: bool) -> Self {
        let mut matcher = Self::default();
        for word in words {
            let pattern = pattern(word, either_closing);
            let Some(Piece::Text(first)) = pattern.first() else {
                continue;
            };
            let mut chars = first.chars();
            if let (Some(a), Some(b)) = (chars.next(), chars.next()) {
                matcher.index.entry((a, b)).or_default().push(pattern);
            }
        }
        matcher
    }

    /// The length in bytes of the longest word at the start of `text`.
    fn longest(&self, text: &str) -> Option<usize> {
        let mut chars = text.chars();
        let key = (chars.next()?, chars.next()?);
        self.index
            .get(&key)?
            .iter()
            .filter_map(|pattern| length(pattern, text))
            .max()
    }

    /// Whether a word is anywhere in `text`.
    pub(crate) fn finds(&self, text: &str) -> bool {
        text.char_indices()
            .any(|(at, _)| self.longest(&text[at..]).is_some())
    }

    /// `text` with one plain space after the first character of each word
    /// found in it (S-5.24).
    pub(crate) fn disarm(&self, text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        let (mut at, mut copied) = (0, 0);
        while at < text.len() {
            let rest = &text[at..];
            let first = rest.chars().next().map_or(1, char::len_utf8);
            match self.longest(rest) {
                Some(found) => {
                    out.push_str(&text[copied..at]);
                    out.push_str(&rest[..first]);
                    out.push(' ');
                    out.push_str(&rest[first..found]);
                    at += found;
                    copied = at;
                }
                None => at += first,
            }
        }
        out.push_str(&text[copied..]);
        out
    }
}

/// The length in bytes `pattern` matches at the start of `text`.
fn length(pattern: &[Piece], text: &str) -> Option<usize> {
    let mut at = 0;
    for piece in pattern {
        let rest = &text[at..];
        at += match piece {
            Piece::Text(text) => rest.starts_with(text.as_str()).then_some(text.len())?,
            Piece::OneOf(texts) => texts
                .iter()
                .filter(|text| rest.starts_with(text.as_str()))
                .map(String::len)
                .max()?,
            Piece::Any(stops) => {
                let run: usize = rest
                    .chars()
                    .take(ANY_LIMIT)
                    .take_while(|c| !stops.contains(c))
                    .map(char::len_utf8)
                    .sum();
                (run > 0).then_some(run)?
            }
            Piece::Spaces => {
                let run = rest.bytes().take_while(|byte| *byte == b' ').count();
                (run > 0).then_some(run)?
            }
        };
    }
    Some(at)
}

/// `word` as parts.
fn pattern(word: &str, either_closing: bool) -> Pattern {
    full_width(word)
        .or_else(|| named(word))
        .or_else(|| attribute_pattern(word))
        .or_else(|| {
            if either_closing
                && let Some(open) = word.strip_suffix("|>")
                && word.starts_with("<|")
            {
                return Some(vec![
                    Piece::Text(open.to_owned()),
                    Piece::OneOf(vec!["|>".to_owned(), ">".to_owned()]),
                ]);
            }
            None
        })
        .unwrap_or_else(|| vec![Piece::Text(word.to_owned())])
}

/// A full-width word (`<｜name｜>`) whose name has separators.
fn full_width(word: &str) -> Option<Pattern> {
    let name = word.strip_prefix("<｜")?.strip_suffix("｜>")?;
    if !name.contains(['▁', '_', ' ']) {
        return None;
    }
    let mut pattern = Vec::new();
    let mut text = "<｜".to_owned();
    for c in name.chars() {
        if matches!(c, '▁' | '_' | ' ') {
            pattern.push(Piece::Text(std::mem::take(&mut text)));
            pattern.push(Piece::OneOf(SEPARATORS.map(str::to_owned).to_vec()));
        } else {
            text.push(c);
        }
    }
    text.push_str("｜>");
    pattern.push(Piece::Text(text));
    Some(pattern)
}

/// A `<NAME=example>` word: `<NAME=`, any name, `>`.
fn named(word: &str) -> Option<Pattern> {
    let inner = word.strip_prefix('<')?.strip_suffix('>')?;
    let (name, value) = inner.split_once('=')?;
    let plain = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_');
    (plain && !value.is_empty() && !value.contains([' ', '<', '>'])).then(|| {
        vec![
            Piece::Text(format!("<{name}=")),
            Piece::Any(&[' ', '<', '>']),
            Piece::Text(">".to_owned()),
        ]
    })
}

/// An `<a b="x">` word: `<a`, spaces, `b="`, any value, `"`, and so on.
fn attribute_pattern(word: &str) -> Option<Pattern> {
    let inner = word.strip_prefix('<')?.strip_suffix('>')?;
    let (name, mut rest) = inner.split_once(' ')?;
    let word_char = |c: char| !c.is_whitespace() && !"=\"<>".contains(c);
    if name.is_empty() || !name.chars().all(word_char) {
        return None;
    }
    let mut pattern = vec![Piece::Text(format!("<{name}"))];
    loop {
        rest = rest.trim_start_matches(' ');
        let (attribute, after) = rest.split_once("=\"")?;
        let (value, after) = after.split_once('"')?;
        if attribute.is_empty() || !attribute.chars().all(word_char) || value.contains(['<', '>']) {
            return None;
        }
        pattern.push(Piece::Spaces);
        pattern.push(Piece::Text(format!("{attribute}=\"")));
        pattern.push(Piece::Any(&['"', '<', '>']));
        pattern.push(Piece::Text("\"".to_owned()));
        if after.is_empty() {
            break;
        }
        if !after.starts_with(' ') {
            return None;
        }
        rest = after;
    }
    pattern.push(Piece::Text(">".to_owned()));
    Some(pattern)
}

/// The most delimiters kept from one template.
const DELIMITER_LIMIT: usize = 4096;

/// The longest name or value a delimiter may hold.
const INNER_LIMIT: usize = 200;

/// The template variables S-5.23's step 3 looks for.
const VARIABLES: [&str; 7] = [
    "bos_token",
    "eos_token",
    "pad_token",
    "unk_token",
    "sep_token",
    "cls_token",
    "mask_token",
];

/// What was read.
#[derive(Debug, Default)]
pub(crate) struct Found {
    /// The delimiters, in order of appearance.
    pub(crate) delimiters: Vec<String>,
    /// The special-token variables the code names.
    pub(crate) variables: Vec<&'static str>,
    /// Whether it builds `<|` + role + `|>` from pieces.
    pub(crate) builds_roles: bool,
    /// The `<NAME=` prefixes it builds a name onto.
    pub(crate) builds_names: Vec<String>,
}

/// `template` read.
pub(crate) fn read(template: &str) -> Found {
    let text = without_comments(template);
    let mut found = Found::default();
    let mut roles = (false, false);
    let mut rest = text.as_str();
    loop {
        let next = ["{{", "{%"]
            .iter()
            .filter_map(|open| rest.find(open).map(|at| (at, *open)))
            .min();
        let Some((at, open)) = next else {
            chunk(&mut found, rest, &mut roles);
            break;
        };
        chunk(&mut found, &rest[..at], &mut roles);
        let close = if open == "{{" { "}}" } else { "%}" };
        let body = &rest[at + 2..];
        let used = code(&mut found, body, close, &mut roles);
        rest = &body[used..];
    }
    found.builds_roles = roles.0 && roles.1;
    found
}

/// `template` without its `{# ... #}` comments.
fn without_comments(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(at) = rest.find("{#") {
        out.push_str(&rest[..at]);
        match rest[at..].find("#}") {
            Some(end) => rest = &rest[at + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// Reads the code `body` up to `close`; the bytes used, `close` included.
fn code(found: &mut Found, body: &str, close: &str, roles: &mut (bool, bool)) -> usize {
    let mut quote: Option<char> = None;
    let (mut literal, mut ident) = (String::new(), String::new());
    let mut chars = body.char_indices();
    while let Some((at, c)) = chars.next() {
        if let Some(open) = quote {
            if c == '\\' {
                literal.extend(chars.next().map(|(_, escaped)| escaped));
            } else if c == open {
                quote = None;
                chunk(found, &literal, roles);
                literal.clear();
            } else {
                literal.push(c);
            }
            continue;
        }
        if c == '\'' || c == '"' {
            variable(found, &mut ident);
            quote = Some(c);
        } else if body[at..].starts_with(close) {
            variable(found, &mut ident);
            return at + close.len();
        } else if c.is_alphanumeric() || c == '_' {
            ident.push(c);
        } else {
            variable(found, &mut ident);
        }
    }
    if quote.is_some() {
        chunk(found, &literal, roles);
    }
    variable(found, &mut ident);
    body.len()
}

/// Notes `ident` when it is one of the special-token variables.
fn variable(found: &mut Found, ident: &mut String) {
    if let Some(name) = VARIABLES.iter().find(|name| **name == ident.as_str())
        && !found.variables.contains(name)
    {
        found.variables.push(name);
    }
    ident.clear();
}

/// Reads one piece of text (template text outside code, or a string
/// literal): its delimiters, and whether it ends a built word's start or
/// starts a built word's end.
fn chunk(found: &mut Found, text: &str, roles: &mut (bool, bool)) {
    if found.delimiters.len() < DELIMITER_LIMIT {
        delimiters(text, &mut found.delimiters);
    }
    roles.0 |= text.ends_with("<|");
    roles.1 |= text.starts_with("|>");
    if let Some(at) = text.rfind('<') {
        let tail = &text[at..];
        let name = tail.strip_prefix('<').and_then(|t| t.strip_suffix('='));
        if name.is_some_and(|name| {
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        }) && !found.builds_names.iter().any(|known| known == tail)
            && found.builds_names.len() < DELIMITER_LIMIT
        {
            found.builds_names.push(tail.to_owned());
        }
    }
}

/// Adds the delimiters in `text` to `out`.
fn delimiters(text: &str, out: &mut Vec<String>) {
    let mut at = 0;
    while at < text.len() && out.len() < DELIMITER_LIMIT {
        let rest = &text[at..];
        let found = match rest.chars().next() {
            Some('<') => angle(rest),
            Some('[') => square(rest),
            _ => None,
        };
        if let Some(length) = found {
            out.push(rest[..length].to_owned());
            at += length;
        } else {
            at += rest.chars().next().map_or(1, char::len_utf8);
        }
    }
}

/// The length of the `<...>` delimiter at the start of `rest`.
fn angle(rest: &str) -> Option<usize> {
    double(rest)
        .or_else(|| attributes(rest))
        .or_else(|| plain(rest))
}

/// `<<NAME>>`.
fn double(rest: &str) -> Option<usize> {
    let inner = rest.strip_prefix("<<")?;
    let name: usize = inner
        .chars()
        .take(INNER_LIMIT)
        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>'))
        .map(char::len_utf8)
        .sum();
    (name > 0 && inner[name..].starts_with(">>")).then_some(2 + name + 2)
}

/// `<...>` with no spaces or quotes inside.
fn plain(rest: &str) -> Option<usize> {
    let inner = &rest[1..];
    let name: usize = inner
        .chars()
        .take(INNER_LIMIT)
        .take_while(|c| !c.is_whitespace() && !matches!(c, '<' | '>' | '"' | '\''))
        .map(char::len_utf8)
        .sum();
    (name > 0 && inner[name..].starts_with('>')).then_some(1 + name + 1)
}

/// `<name attr="value" ...>`.
fn attributes(rest: &str) -> Option<usize> {
    let word = |text: &str| -> usize {
        text.chars()
            .take(INNER_LIMIT)
            .take_while(|c| !c.is_whitespace() && !"=\"'<>".contains(*c))
            .map(char::len_utf8)
            .sum()
    };
    let mut at = 1;
    let name = word(&rest[at..]);
    if name == 0 {
        return None;
    }
    at += name;
    let mut count = 0;
    loop {
        let spaces = rest[at..].bytes().take_while(|byte| *byte == b' ').count();
        if spaces == 0 {
            break;
        }
        let attribute = word(&rest[at + spaces..]);
        let after = at + spaces + attribute;
        if attribute == 0 || !rest[after..].starts_with("=\"") {
            return None;
        }
        let value = rest[after + 2..]
            .chars()
            .take(INNER_LIMIT)
            .take_while(|c| !matches!(c, '"' | '<' | '>'))
            .map(char::len_utf8)
            .sum::<usize>();
        let end = after + 2 + value;
        if !rest[end..].starts_with('"') {
            return None;
        }
        at = end + 1;
        count += 1;
    }
    (count > 0 && rest[at..].starts_with('>')).then_some(at + 1)
}

/// The length of the `[NAME]` delimiter at the start of `rest`.
fn square(rest: &str) -> Option<usize> {
    let inner = &rest[1..];
    let name: usize = inner
        .chars()
        .take(INNER_LIMIT)
        .take_while(|c| !c.is_whitespace() && !matches!(c, '[' | ']'))
        .map(char::len_utf8)
        .sum();
    (name > 0 && inner[name..].starts_with(']')).then_some(1 + name + 1)
}

#[cfg(test)]
#[path = "words-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "words-fallback-tests.rs"]
mod fallback_tests;

#[cfg(test)]
#[path = "words-matcher-tests.rs"]
mod matcher_tests;

#[cfg(test)]
#[path = "words-template-tests.rs"]
mod template_tests;
