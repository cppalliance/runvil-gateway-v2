//! `minijinja` AST chat-template validator and
//! thinking / tool-use capability inspection.
//!
//! Isolates `minijinja`'s semver-exempt `unstable_machinery` token stream inside
//! `gateway-llama`.

use crate::error::LlamaError;
use crate::options::effective_chat_template;
use minijinja::machinery::{Token, tokenize};
use minijinja::syntax::SyntaxConfig;
use minijinja::{Environment, Error};
use schemars::JsonSchema;
use serde::Serialize;

const STACK: usize = 64 << 20;
pub(crate) const MAX_OPERATORS: usize = 500;
pub(crate) const MAX_ARITHMETIC: usize = 200;
pub(crate) const MAX_TOKENS: usize = 4_000;
pub(crate) const MAX_ELIFS: usize = 256;

const KEYWORDS: [&str; 7] = ["not", "and", "or", "if", "else", "is", "in"];
const UNSUPPORTED: [&str; 9] = [
    "with",
    "autoescape",
    "do",
    "block",
    "extends",
    "include",
    "import",
    "from",
    "raw",
];

/// Validates a Jinja `chat_template` string against `llama.cpp`'s supported
/// subset and complexity bounds.
///
/// # Errors
/// Returns [`LlamaError::InvalidChatTemplate`] with `Line <n>:...` on failure.
pub fn validate(template: &str) -> Result<(), LlamaError> {
    check(template).map_err(|message| LlamaError::InvalidChatTemplate { message })
}

/// Validates a model's effective inline `chat_template` (`None` when blank or
/// overridden by `extra_args`), prefixing any error with the model's `name`.
///
/// # Errors
/// Returns [`LlamaError::InvalidChatTemplate`] on failure.
pub fn validate_for_model(
    name: &str,
    chat_template: Option<&str>,
    extra_args: &[String],
) -> Result<(), LlamaError> {
    let Some(template) = effective_chat_template(chat_template, extra_args) else {
        return Ok(());
    };
    check(template).map_err(|problem| LlamaError::InvalidChatTemplate {
        message: format!("The chat template given for '{name}' can't be used: {problem}"),
    })
}

pub(crate) fn check(template: &str) -> Result<(), String> {
    if template.trim().is_empty() {
        return Ok(());
    }
    let scanned = scan(template)?;
    let text = scanned.text;
    std::thread::Builder::new()
        .name("chat-template-check".to_owned())
        .stack_size(STACK)
        .spawn(move || parsed(&text))
        .map_err(|error| format!("the template could not be checked ({error})"))?
        .join()
        .map_err(|_| "the template could not be checked".to_owned())??;
    scanned.unsupported.map_or(Ok(()), Err)
}

fn parsed(text: &str) -> Result<(), String> {
    let first = Environment::new().template_from_str(text).map(drop);
    match first {
        Err(error) if outside_a_loop(&error) => {
            let looped = format!("{{% for gateway_loop in [0] %}}{text}{{% endfor %}}");
            Environment::new()
                .template_from_str(&looped)
                .map(drop)
                .map_err(|error| said(&error))
        }
        other => other.map_err(|error| said(&error)),
    }
}

fn outside_a_loop(error: &Error) -> bool {
    error
        .detail()
        .is_some_and(|detail| detail.ends_with("must be placed inside a loop"))
}

fn said(error: &Error) -> String {
    let line = error.line().unwrap_or(1);
    match error.detail() {
        Some(detail) => format!("Line {line}: {}: {detail}", error.kind()),
        None => format!("Line {line}: {}", error.kind()),
    }
}

pub(crate) struct Scanned {
    pub(crate) text: String,
    pub(crate) unsupported: Option<String>,
}

struct Tag<'a> {
    line: usize,
    statement: bool,
    tokens: usize,
    operators: usize,
    arithmetic: usize,
    first: Option<(&'a str, usize, usize)>,
}

struct Lines<'a> {
    text: &'a str,
    offset: usize,
    line: usize,
}

impl Lines<'_> {
    fn at(&mut self, offset: usize) -> usize {
        if offset < self.offset {
            self.offset = 0;
            self.line = 1;
        }
        let between = self.text.get(self.offset..offset).unwrap_or_default();
        self.line += between.matches('\n').count();
        self.offset = offset;
        self.line
    }
}

fn is_operator(token: &Token<'_>) -> bool {
    match token {
        Token::Ident(word) => KEYWORDS.contains(word),
        Token::Plus
        | Token::Minus
        | Token::Mul
        | Token::Div
        | Token::FloorDiv
        | Token::Pow
        | Token::Mod
        | Token::Dot
        | Token::Tilde
        | Token::Assign
        | Token::Pipe
        | Token::Eq
        | Token::Ne
        | Token::Gt
        | Token::Gte
        | Token::Lt
        | Token::Lte
        | Token::BracketOpen
        | Token::ParenOpen
        | Token::BraceOpen => true,
        _ => false,
    }
}

fn is_arithmetic(token: &Token<'_>) -> bool {
    matches!(
        token,
        Token::Plus
            | Token::Minus
            | Token::Mul
            | Token::Div
            | Token::FloorDiv
            | Token::Pow
            | Token::Mod
            | Token::Tilde
    )
}

fn unsupported(word: &str, line: usize) -> String {
    format!(
        "Line {line}: '{word}' can't be used: llama-server's template engine doesn't support it (only set, if, for, macro, call, filter, break, continue, and generation)."
    )
}

pub(crate) fn scan(template: &str) -> Result<Scanned, String> {
    let mut lines = Lines {
        text: template,
        offset: 0,
        line: 1,
    };
    let mut edits: Vec<(usize, usize, &str)> = Vec::new();
    let mut found: Option<String> = None;
    let mut elifs = Elifs::default();
    let mut previous_end = 0_usize;
    let mut open: Option<Tag<'_>> = None;
    for item in tokenize(template, false, SyntaxConfig::default()) {
        let Ok((token, span)) = item else {
            break;
        };
        let (start, end) = (span.start_offset as usize, span.end_offset as usize);
        match token {
            Token::BlockStart | Token::VariableStart => {
                open = Some(Tag {
                    line: lines.at(start),
                    statement: matches!(token, Token::BlockStart),
                    tokens: 0,
                    operators: 0,
                    arithmetic: 0,
                    first: None,
                });
            }
            Token::BlockEnd | Token::VariableEnd => {
                if let Some(tag) = open.take() {
                    closed(&tag, &mut elifs, &mut edits, &mut found)?;
                }
            }
            Token::TemplateData(_) => {
                let gap = template.get(previous_end..start).unwrap_or_default();
                if found.is_none() && gap.trim_end().ends_with("%}") {
                    let at = previous_end + gap.rfind("{%").unwrap_or_default();
                    found = Some(unsupported("raw", lines.at(at)));
                }
            }
            other => {
                if let Some(tag) = open.as_mut() {
                    read(tag, &other, start, end)?;
                }
            }
        }
        previous_end = end;
    }
    let mut text = String::with_capacity(template.len());
    let mut copied = 0;
    for (start, end, word) in edits {
        text.push_str(template.get(copied..start).unwrap_or_default());
        text.push_str(word);
        copied = end;
    }
    text.push_str(template.get(copied..).unwrap_or_default());
    Ok(Scanned {
        text,
        unsupported: found,
    })
}

fn read<'a>(tag: &mut Tag<'a>, token: &Token<'a>, start: usize, end: usize) -> Result<(), String> {
    tag.tokens += 1;
    if tag.tokens == 1
        && let Token::Ident(word) = token
    {
        tag.first = Some((word, start, end));
    }
    if is_operator(token) {
        tag.operators += 1;
    }
    if is_arithmetic(token) {
        tag.arithmetic += 1;
    }
    let line = tag.line;
    if tag.arithmetic > MAX_ARITHMETIC {
        return Err(format!(
            "Line {line}: syntax error: this tag is too complex to check (more than {MAX_ARITHMETIC} arithmetic operators: + - * / // ** % ~)"
        ));
    }
    if tag.operators > MAX_OPERATORS {
        return Err(format!(
            "Line {line}: syntax error: this tag is too complex to check (more than {MAX_OPERATORS} operators, filters, attributes and subscripts)"
        ));
    }
    if tag.tokens > MAX_TOKENS {
        return Err(format!(
            "Line {line}: syntax error: this tag is too long to check (more than {MAX_TOKENS} tokens)"
        ));
    }
    Ok(())
}

#[derive(Default)]
struct Elifs {
    open: Vec<usize>,
    total: usize,
}

fn closed(
    tag: &Tag<'_>,
    elifs: &mut Elifs,
    edits: &mut Vec<(usize, usize, &'static str)>,
    found: &mut Option<String>,
) -> Result<(), String> {
    let (true, Some((word, start, end))) = (tag.statement, tag.first) else {
        return Ok(());
    };
    if word == "generation" && tag.tokens == 1 {
        edits.push((start, end, "if true"));
    }
    if word == "endgeneration" && tag.tokens == 1 {
        edits.push((start, end, "endif"));
    }
    match word {
        "if" | "generation" => elifs.open.push(0),
        "endif" | "endgeneration" => {
            let closed = elifs.open.pop().unwrap_or_default();
            elifs.total = elifs.total.saturating_sub(closed);
        }
        "elif" => {
            if let Some(branches) = elifs.open.last_mut() {
                *branches += 1;
                elifs.total += 1;
            }
            if elifs.total > MAX_ELIFS {
                return Err(format!(
                    "Line {}: syntax error: this template has more than {MAX_ELIFS} elif branches open at once",
                    tag.line
                ));
            }
        }
        word if found.is_none() && UNSUPPORTED.contains(&word) => {
            *found = Some(unsupported(word, tag.line));
        }
        _ => {}
    }
    Ok(())
}

/// Ordered reasoning effort levels recognized in chat templates.
pub const LEVELS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

/// Reasoning/thinking control style supported by a model's chat template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Supports both `enable_thinking` and `reasoning_effort`.
    OnOffAndEffort,
    /// Supports `enable_thinking` only.
    OnOffOnly,
    /// Supports `reasoning_effort` only.
    EffortOnly,
    /// Emits `<think>` / `reasoning_content` unconditionally.
    AlwaysThinks,
    /// No reasoning markers detected.
    CannotThink,
}

/// Extracted capabilities and raw text of a reported `llama-server` chat
/// template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    /// Thinking control style.
    pub kind: Kind,
    /// Supported `reasoning_effort` levels, weakest first.
    pub levels: Vec<String>,
    /// Whether the template references `preserve_thinking`.
    pub keeps_thinking: bool,
    /// Whether the template accepts tool definitions.
    pub takes_tools: bool,
    /// Raw template text.
    pub text: String,
}

impl Template {
    /// Inspects `template` text and classifies its thinking and tool capabilities.
    #[must_use]
    pub fn read(template: &str) -> Self {
        let kind = kind(template);
        let levels = match kind {
            Kind::OnOffAndEffort => quoted_levels(template),
            Kind::EffortOnly => checked_levels(template).unwrap_or_else(|| {
                if quotes(template, "low") && quotes(template, "high") {
                    quoted_levels(template)
                } else {
                    Vec::new()
                }
            }),
            Kind::OnOffOnly | Kind::AlwaysThinks | Kind::CannotThink => Vec::new(),
        };
        Self {
            kind,
            levels,
            keeps_thinking: template.contains("preserve_thinking"),
            takes_tools: takes_tools(template),
            text: template.to_owned(),
        }
    }
}

fn quotes(template: &str, word: &str) -> bool {
    template.contains(&format!("'{word}'")) || template.contains(&format!("\"{word}\""))
}

fn quoted_levels(template: &str) -> Vec<String> {
    LEVELS
        .iter()
        .filter(|level| quotes(template, level))
        .map(|level| (*level).to_owned())
        .collect()
}

fn checked_levels(template: &str) -> Option<Vec<String>> {
    const CHECK: &str = "reasoning_effort not in [";
    let start = template.find(CHECK)? + CHECK.len();
    let rest = template.get(start..)?;
    let end = rest.find(']')?;
    let body = rest.get(end..)?;
    let body = body.get(..body.find("endif").unwrap_or(body.len()))?;
    if !body.contains("raise_exception(") {
        return None;
    }
    let list = rest.get(..end)?;
    let levels: Vec<String> = list
        .split(',')
        .map(|item| item.trim().trim_matches(['\'', '"']).to_owned())
        .filter(|item| !item.is_empty())
        .collect();
    (!levels.is_empty()).then_some(levels)
}

/// Whether `template` references `tools`, `tool_calls`, `'tool'`, or `"tool"`
/// inside Jinja tags (`{%... %}` / `{{... }}`).
#[must_use]
pub fn takes_tools(template: &str) -> bool {
    if !template.contains("tool") {
        return false;
    }
    let mentions = |code: &str| {
        code.contains("tools")
            || code.contains("tool_calls")
            || code.contains("'tool'")
            || code.contains("\"tool\"")
    };
    let mut rest = template;
    while let Some(at) = rest.find('{') {
        let after = &rest[at + 1..];
        let close = match after.chars().next() {
            Some('%') => "%}",
            Some('{') => "}}",
            Some('#') => "#}",
            _ => {
                rest = after;
                continue;
            }
        };
        let body = &after[1..];
        let end = body.find(close).unwrap_or(body.len());
        if close != "#}" && mentions(&body[..end]) {
            return true;
        }
        rest = &body[(end + close.len()).min(body.len())..];
    }
    false
}

pub(crate) fn kind(template: &str) -> Kind {
    let has = |text: &str| template.contains(text);
    let quotes_a_level = LEVELS.iter().any(|level| quotes(template, level));
    if has("reasoning_effort") && has("enable_thinking") && quotes_a_level {
        Kind::OnOffAndEffort
    } else if has("enable_thinking") {
        Kind::OnOffOnly
    } else if has("reasoning_effort") {
        Kind::EffortOnly
    } else if (has("<think>") && has("</think>")) || has("reasoning_content") {
        Kind::AlwaysThinks
    } else {
        Kind::CannotThink
    }
}

/// `thinking` in the model list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Thinking {
    /// It never thinks.
    Never,
    /// It always thinks.
    Always,
    /// A request can switch it on and off.
    Switchable,
}

impl Thinking {
    /// Resolves [`Thinking`] given whether the model's kind `never_thinks`
    /// (`embedding` or `classifier`), an explicit `setting` override, and an
    /// optional raw `template`.
    #[must_use]
    pub fn of(never_thinks: bool, setting: Option<&str>, template: Option<&str>) -> Self {
        Self::of_kind(never_thinks, setting, template.map(kind))
    }

    /// Resolves [`Thinking`] from pre-classified [`Kind`].
    #[must_use]
    pub fn of_kind(never_thinks: bool, setting: Option<&str>, template: Option<Kind>) -> Self {
        if never_thinks {
            return Self::Never;
        }
        match setting {
            Some("never") => return Self::Never,
            Some("always") => return Self::Always,
            Some("switchable") => return Self::Switchable,
            _ => {}
        }
        match template {
            Some(Kind::OnOffAndEffort | Kind::OnOffOnly | Kind::EffortOnly) => Self::Switchable,
            Some(Kind::AlwaysThinks) => Self::Always,
            Some(Kind::CannotThink) | None => Self::Never,
        }
    }
}

#[cfg(test)]
#[path = "template_check-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "template_check-limits-limits-templates-tests.rs"]
mod templates;

#[cfg(test)]
#[path = "template_check-limits-tests.rs"]
mod limits_tests;

#[cfg(test)]
#[path = "template_check-template-tests.rs"]
mod template_tests;
