//! The chat template check (S-11.20): whether a chat template given as text
//! can be used, without running it.
//!
//! A blank template passes. Otherwise, in order:
//! 1. `{% generation %}` and `{% endgeneration %}` (with `-` or `+` marks)
//!    are read as a block: each becomes an `if` of its own, keeping every
//!    line where it was (`limits`).
//! 2. The template is parsed as Jinja, with loop controls and macros, by
//!    `minijinja` (parsing only; nothing is rendered). A parse error gives
//!    `Line <n>: syntax error: <the parser's description>`. A `break` or
//!    `continue` outside a loop is not caught (S-11.20): the template is
//!    then parsed once more inside a loop of its own, on the same lines.
//! 3. The first `with`, `autoescape`, `do`, `block`, `extends`, `include`,
//!    `import`, `from` or `raw` statement is refused: llama.cpp's own
//!    engine knows only nine statements. Mentions in text, comments and
//!    strings pass.
//!
//! Steps 1 and 3 and limits that keep a hostile template from overflowing
//! the stack or taking longer than S-11.20 allows are read from minijinja's
//! own token stream before the parse (`limits`), so they split the
//! template exactly as the parser does; the parse runs on a thread of its
//! own with a stack large enough for what the limits admit ([`STACK`]).
//!
//! The token stream comes from minijinja's `unstable_machinery` feature,
//! which is exempt from semver: any minijinja upgrade must pass these tests
//! (here and in `limits`) and get a fresh review.
//!
//! It is a plain function, quick enough for 20,000 tags of the largest
//! allowed size; callers with requests to answer run it on a blocking task
//! (S-11.21, `at_load`; S-11.22, `routes`).

use minijinja::Environment;
use minijinja::Error;
/// The stack of the thread that parses (reserved, not taken, until used).
const STACK: usize = 64 << 20;

/// Whether the template `template` can be used; else `Line <n>: ...`.
pub(crate) fn check(template: &str) -> Result<(), String> {
    if template.trim().is_empty() {
        return Ok(());
    }
    let scanned = self::scan(template)?;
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

/// Step 2: parses `text` as Jinja.
fn parsed(text: &str) -> Result<(), String> {
    let first = Environment::new().template_from_str(text).map(drop);
    match first {
        Err(error) if outside_a_loop(&error) => {
            // On the same lines: the loop's own tags add none.
            let looped = format!("{{% for gateway_loop in [0] %}}{text}{{% endfor %}}");
            Environment::new()
                .template_from_str(&looped)
                .map(drop)
                .map_err(|error| said(&error))
        }
        other => other.map_err(|error| said(&error)),
    }
}

/// Whether `error` is only a `break` or `continue` outside a loop.
fn outside_a_loop(error: &Error) -> bool {
    error
        .detail()
        .is_some_and(|detail| detail.ends_with("must be placed inside a loop"))
}

/// `error` in S-11.20's words: `Line <n>: syntax error: <detail>`.
fn said(error: &Error) -> String {
    let line = error.line().unwrap_or(1);
    match error.detail() {
        Some(detail) => format!("Line {line}: {}: {detail}", error.kind()),
        None => format!("Line {line}: {}", error.kind()),
    }
}

use crate::http::error::ApiError;
use crate::http::error::ErrorType;
use crate::llama::options::template_used;
use crate::settings::LocalModel;
use axum::http::StatusCode;
/// The check, on this thread: `Err` with S-11.21's message
/// `The chat template given for '<model>' can't be used: Line <n>: ...`.
pub(crate) fn before_load(model: &LocalModel) -> Result<(), String> {
    let Some(template) = template_used(model) else {
        return Ok(());
    };
    self::check(template).map_err(|problem| {
        format!(
            "The chat template given for '{}' can't be used: {problem}",
            model.name
        )
    })
}

/// The check on a blocking task, so it never holds up other requests
/// (S-11.20): the refusal is 400 `invalid_chat_template`.
pub(crate) async fn allowed(model: &LocalModel) -> Result<(), ApiError> {
    if template_used(model).is_none() {
        return Ok(());
    }
    let model = model.clone();
    let checked = tokio::task::spawn_blocking(move || before_load(&model))
        .await
        .map_err(|error| format!("the chat template could not be checked ({error})"))
        .and_then(|checked| checked);
    checked.map_err(|message| {
        ApiError::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            "invalid_chat_template",
            message,
        )
    })
}

use minijinja::machinery::Token;
use minijinja::machinery::tokenize;
use minijinja::syntax::SyntaxConfig;
/// The most operators, filters, attributes and subscripts in one tag.
pub(crate) const MAX_OPERATORS: usize = 500;

/// The most arithmetic operators (`+ - * / // ** % ~`, unary `-` too) in
/// one tag: a template full of tags at this limit is checked in well under
/// a third of S-11.20's 3 seconds in a test build.
pub(crate) const MAX_ARITHMETIC: usize = 200;

/// The most tokens in one tag.
pub(crate) const MAX_TOKENS: usize = 4_000;

/// The most `elif` branches open at once.
pub(crate) const MAX_ELIFS: usize = 256;

/// The words counted as operators.
const KEYWORDS: [&str; 7] = ["not", "and", "or", "if", "else", "is", "in"];

/// The statements llama.cpp's engine cannot run (S-11.20, step 3).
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

/// What the scan found.
pub(crate) struct Scanned {
    /// The template with its generation blocks read as `if` blocks.
    pub(crate) text: String,
    /// Step 3's problem, for after the parse.
    pub(crate) unsupported: Option<String>,
}

/// A tag being read.
struct Tag<'a> {
    /// Its line.
    line: usize,
    /// Whether it is a statement (`{% %}`).
    statement: bool,
    /// Its tokens so far.
    tokens: usize,
    /// Its operators so far.
    operators: usize,
    /// Its arithmetic operators so far.
    arithmetic: usize,
    /// Its first token, when a word, with where it is.
    first: Option<(&'a str, usize, usize)>,
}

/// The line of each offset asked, in order (from 1).
struct Lines<'a> {
    /// The template.
    text: &'a str,
    /// The last offset asked.
    offset: usize,
    /// Its line.
    line: usize,
}

impl Lines<'_> {
    /// The line of `offset`.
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

/// Whether `token` counts as an operator.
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

/// Whether `token` is an arithmetic operator.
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

/// Step 3's problem with the statement `word` on `line`.
fn unsupported(word: &str, line: usize) -> String {
    format!(
        "Line {line}: '{word}' can't be used: llama-server's template engine doesn't support it (only set, if, for, macro, call, filter, break, continue, and generation)."
    )
}

/// Scans `template`: the first limit it breaks, or what was found.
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
                // Only a raw block's text follows a tag no token covers.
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

/// Counts the token `token` (from `start` to `end`) of the tag `tag`.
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

/// The `elif` branches of the `if`s not yet closed.
#[derive(Default)]
struct Elifs {
    /// Each open `if`'s, innermost last.
    open: Vec<usize>,
    /// All of them.
    total: usize,
}

/// What the closed statement `tag` means: an `if` opened or closed, an
/// `elif` counted, a generation tag read as an `if`, an unsupported
/// statement noted.
fn closed(
    tag: &Tag<'_>,
    elifs: &mut Elifs,
    edits: &mut Vec<(usize, usize, &'static str)>,
    found: &mut Option<String>,
) -> Result<(), String> {
    let (true, Some((word, start, end))) = (tag.statement, tag.first) else {
        return Ok(());
    };
    // A generation block is read as an `if` (step 1), so it opens and
    // closes like one here too (the 13.3 re-review).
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

use crate::llama::models::ModelKind;
use schemars::JsonSchema;
use serde::Serialize;
/// The thinking levels a template may quote, weakest first (S-6.14).
pub(crate) const LEVELS: [&str; 6] = ["minimal", "low", "medium", "high", "xhigh", "max"];

/// What a chat template understands (S-6.14).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// On/off and effort.
    OnOffAndEffort,
    /// On/off only.
    OnOffOnly,
    /// Effort only.
    EffortOnly,
    /// Always thinks.
    AlwaysThinks,
    /// Cannot think.
    CannotThink,
}

/// Everything S-6.14 reads from a reported chat template.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Template {
    /// Its kind.
    pub(crate) kind: Kind,
    /// Its levels: for "on/off and effort" the quoted ones of [`LEVELS`],
    /// for "effort only" those its own check lists (else the quoted ones
    /// when both `low` and `high` are quoted); otherwise none.
    pub(crate) levels: Vec<String>,
    /// Whether it keeps earlier thinking (it holds `preserve_thinking`).
    pub(crate) keeps_thinking: bool,
    /// Whether it can use tools ([`takes_tools`], S-5.12).
    pub(crate) takes_tools: bool,
    /// The template itself, kept for S-5.23 (the model's control words).
    pub(crate) text: String,
}

impl Template {
    /// Reads `template` by S-6.14's plain text checks.
    pub(crate) fn read(template: &str) -> Self {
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

/// Whether `template` quotes `word` in single or double quotes.
fn quotes(template: &str, word: &str) -> bool {
    template.contains(&format!("'{word}'")) || template.contains(&format!("\"{word}\""))
}

/// The levels of [`LEVELS`] that `template` quotes, weakest first.
fn quoted_levels(template: &str) -> Vec<String> {
    LEVELS
        .iter()
        .filter(|level| quotes(template, level))
        .map(|level| (*level).to_owned())
        .collect()
}

/// The levels an effort-only template's own check lists: the quoted words
/// of the list in `{% if reasoning_effort not in [...] %}` when the `if`
/// leads to `raise_exception(` (before its `endif`).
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

/// Whether `template` can use tools (S-5.12): it contains `tool`, and at
/// least one piece of its template code (`{% ... %}` or `{{ ... }}`;
/// comments and the text around them do not count) mentions `tools`,
/// `tool_calls`, or a quoted `'tool'` or `"tool"`.
pub(crate) fn takes_tools(template: &str) -> bool {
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

/// The kind of `template`, by S-6.14's plain text checks.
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

/// `thinking` in the model list (S-6.21, C-5.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Thinking {
    /// It never thinks.
    Never,
    /// It always thinks.
    Always,
    /// A request can switch it on and off.
    Switchable,
}

impl Thinking {
    /// `never` for a model of a `model_kind` that never thinks (S-6.21:
    /// embedding and classifier models), whatever its key or template; else
    /// the model's `thinking` key when set (already checked, S-6.21);
    /// otherwise from the chat template the model server reported at load,
    /// `never` when it reported none.
    pub(crate) fn of(model_kind: ModelKind, setting: Option<&str>, template: Option<&str>) -> Self {
        Self::of_kind(model_kind, setting, template.map(kind))
    }

    /// [`Self::of`] with the template's kind as read at load.
    pub(crate) fn of_kind(
        model_kind: ModelKind,
        setting: Option<&str>,
        template: Option<Kind>,
    ) -> Self {
        if model_kind.never_thinks() {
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
#[path = "template_check-at_load-tests.rs"]
mod at_load_tests;

#[cfg(test)]
#[path = "template_check-limits-limits-templates-tests.rs"]
mod templates;

#[cfg(test)]
#[path = "template_check-limits-tests.rs"]
mod limits_tests;

#[cfg(test)]
#[path = "template_check-template-tests.rs"]
mod template_tests;
