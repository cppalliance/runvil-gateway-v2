//! The request monitor: while `[server]
//! request_monitor` is on (a change takes effect from the next request,
//! S-2.21), every chat whose body is a JSON object is recorded as a row
//! from its arrival until its reply has been sent, refused ones with their
//! error. The record is kept in memory only: nothing is written to disk or
//! to the log, and a restart empties it.
//!
//! Recording never changes or delays a request or its reply: the prompt
//! text is built once from the parsed body (`prompt`), the reply is read
//! as its pieces pass (`watch`, `reply`), within fixed caps, and
//! nothing that goes wrong in recording reaches the caller. Keys are hidden
//! when a row is read (`row`, decision 579). `keep` says what is kept;
//! `routes` reads and clears it.

use gateway_platform::Secrets;
use serde_json::Map;
use serde_json::Value;
use std::fmt;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
use std::time::Instant;

/// Distinct terminal outcome of a monitored or unmonitored model-round request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::log) enum EndOutcome {
    /// Reply completed normally (`[DONE]`, `message_stop`, or full non-error body).
    Completed,
    /// Upstream or Gateway error response or stream error event.
    Error,
    /// Explicit cancellation (`error.code == "request_cancelled"`).
    Cancelled,
    /// Caller disconnected (dropped request or response stream before completion).
    ClientDisconnected,
}

impl EndOutcome {
    const fn row_status(self) -> Status {
        match self {
            Self::Completed => Status::Completed,
            Self::Error => Status::Error,
            Self::Cancelled | Self::ClientDisconnected => Status::Cancelled,
        }
    }
}

/// Snapshot of always-on atomic request outcome counters.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct OutcomeSnapshot {
    /// Requests that completed normally.
    pub(crate) completed: u64,
    /// Requests that ended with an upstream or gateway error.
    pub(crate) error: u64,
    /// Requests explicitly cancelled (`request_cancelled`).
    pub(crate) cancelled: u64,
    /// Requests dropped because the caller disconnected before completion.
    pub(crate) client_disconnected: u64,
}

#[derive(Debug, Default)]
struct OutcomeCounters {
    completed: AtomicU64,
    error: AtomicU64,
    cancelled: AtomicU64,
    client_disconnected: AtomicU64,
}

impl OutcomeCounters {
    fn record(&self, outcome: EndOutcome) {
        let counter = match outcome {
            EndOutcome::Completed => &self.completed,
            EndOutcome::Error => &self.error,
            EndOutcome::Cancelled => &self.cancelled,
            EndOutcome::ClientDisconnected => &self.client_disconnected,
        };
        counter.fetch_add(1, Ordering::Relaxed);
    }

    fn snapshot(&self) -> OutcomeSnapshot {
        OutcomeSnapshot {
            completed: self.completed.load(Ordering::Relaxed),
            error: self.error.load(Ordering::Relaxed),
            cancelled: self.cancelled.load(Ordering::Relaxed),
            client_disconnected: self.client_disconnected.load(Ordering::Relaxed),
        }
    }
}

/// The request monitor; one per Gateway.
pub(crate) struct Monitor {
    /// `[server] request_monitor`.
    enabled: AtomicBool,
    /// The Gateway's key, the saved keys and the sign-in cookie, hidden
    /// by value when a row is read.
    pub(crate) secrets: Secrets,
    rows: Mutex<Rows>,
    limits: Limits,
    /// What the recordings hold while gathering.
    budget: Budget,
    /// Always-on atomic end-state counters (active even when `enabled` is `false`).
    outcomes: OutcomeCounters,
}

impl fmt::Debug for Monitor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let outcomes = self.outcomes();
        f.debug_struct("Monitor")
            .field("enabled", &self.enabled())
            .field("completed", &outcomes.completed)
            .field("error", &outcomes.error)
            .field("cancelled", &outcomes.cancelled)
            .field("client_disconnected", &outcomes.client_disconnected)
            .finish_non_exhaustive()
    }
}

impl Monitor {
    /// A monitor, recording when `enabled`, hiding `secrets` when read.
    pub(crate) fn new(enabled: bool, secrets: Secrets) -> Self {
        Self {
            enabled: AtomicBool::new(enabled),
            secrets,
            rows: Mutex::new(Rows::default()),
            limits: Limits::SPEC,
            budget: Budget::default(),
            outcomes: OutcomeCounters::default(),
        }
    }

    /// Snapshot of always-on atomic request end-state counters.
    pub(in crate::log) fn outcomes(&self) -> OutcomeSnapshot {
        self.outcomes.snapshot()
    }

    /// This monitor keeping to `limits` instead of the spec's.
    #[cfg(test)]
    pub(crate) fn with_limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// The bytes the recordings hold now while gathering.
    #[cfg(test)]
    pub(crate) fn gathering(&self) -> usize {
        self.budget.used()
    }

    /// Whether new requests are recorded.
    pub(crate) fn enabled(&self) -> bool {
        self.enabled.load(Ordering::Relaxed)
    }

    /// Records new requests from now on when `on`.
    pub(crate) fn set_enabled(&self, on: bool) {
        self.enabled.store(on, Ordering::Relaxed);
    }

    /// Tracks a model-round request: full payload recording when `enabled`, or
    /// lightweight always-on atomic outcome counters when disabled.
    pub(crate) fn track(
        self: &Arc<Self>,
        route: &str,
        body: &Map<String, Value>,
        with_key: bool,
        arrived: Instant,
    ) -> Tracked {
        match self.start(route, body, with_key, arrived) {
            Some(recording) => Tracked::Full(recording),
            None => Tracked::CountsOnly(OutcomeGuard {
                monitor: Arc::clone(self),
                open: true,
            }),
        }
    }

    /// Starts a row for the request `body` sent to `route`, arrived at
    /// `arrived`, with the key or cookie when `with_key`; `None` while
    /// the monitor is off.
    pub(crate) fn start(
        self: &Arc<Self>,
        route: &str,
        body: &Map<String, Value>,
        with_key: bool,
        arrived: Instant,
    ) -> Option<Recording> {
        if !self.enabled() {
            return None;
        }
        let text = self::text(route, body);
        let head: String = text.chars().take(PREVIEW + SLACK).collect();
        let now = now_seconds();
        let row = Row {
            id: new_id(),
            route: route.to_owned(),
            model: body
                .get("model")
                .and_then(Value::as_str)
                .map(|model| self::keep(model, NAME + SLACK)),
            with_key,
            local: None,
            status: Status::Running,
            started_at: now,
            updated_at: now,
            finished_at: None,
            arrived,
            ended: None,
            prompt_whole: head.len() == text.len(),
            prompt_head: head,
            prompt: Some(Arc::new(text)),
            gathered: self::Gathered::default(),
            first_token_ms: None,
            error: None,
        };
        let row: Shared = Arc::new(Mutex::new(row));
        let mut rows = self.rows();
        rows.running.push(Arc::clone(&row));
        rows.trim(self.limits);
        drop(rows);
        Some(Recording::new(Arc::clone(self), row))
    }

    /// Ends `row` with `status` and the error message `error`, unless it
    /// has ended already; it then counts among the finished rows.
    fn finish(&self, row: &Shared, status: Status, error: Option<String>) {
        {
            let mut ended = lock(row);
            if ended.status != Status::Running {
                return;
            }
            let now = now_seconds();
            ended.status = status;
            ended.error = error.map(|message| self::keep(&message, self::ERROR + SLACK));
            ended.finished_at = Some(now);
            ended.updated_at = now;
            ended.ended = Some(Instant::now());
        }
        let mut rows = self.rows();
        if let Some(at) = rows.running.iter().position(|one| Arc::ptr_eq(one, row)) {
            let finished = rows.running.remove(at);
            rows.finished.push_front(finished);
        }
        rows.trim(self.limits);
    }

    /// Every row as shown, newest first, with the local model each was
    /// sent to.
    pub(crate) fn entries(&self) -> Vec<(Entry, Option<String>)> {
        let secrets = self.secrets.values();
        let now = Instant::now();
        self.all()
            .iter()
            .map(|row| {
                let row = lock(row);
                (row.entry(&secrets, now), row.local.clone())
            })
            .collect()
    }

    /// The row `id` as shown, its reply, and its full prompt (keys not yet
    /// hidden) unless let go; `None` when the monitor does not hold it.
    pub(crate) fn one(&self, id: &str) -> Option<(Entry, String, Option<Arc<String>>)> {
        let secrets = self.secrets.values();
        let found = self.all().into_iter().find(|row| lock(row).id == id)?;
        let row = lock(&found);
        Some((
            row.entry(&secrets, Instant::now()),
            row.reply(&secrets),
            row.prompt.clone(),
        ))
    }

    /// Drops every finished row; running rows stay.
    pub(crate) fn clear(&self) {
        self.rows().finished.clear();
    }

    /// The rows, newest first, copied out so no row is read under the
    /// list's lock.
    fn all(&self) -> Vec<Shared> {
        self.rows().newest_first().cloned().collect()
    }

    fn rows(&self) -> std::sync::MutexGuard<'_, Rows> {
        self.rows.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// A new row id: `mon-` and 32 lower-case hexadecimal digits, random, else
/// from the time and a count when the system gives no random bytes.
fn new_id() -> String {
    use rand::TryRng as _;
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut bytes = [0u8; 16];
    if rand::rngs::SysRng.try_fill_bytes(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |since| since.as_nanos());
        bytes[..8].copy_from_slice(
            &u64::try_from(nanos % u128::from(u64::MAX))
                .unwrap_or(0)
                .to_le_bytes(),
        );
        bytes[8..].copy_from_slice(&COUNT.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    }
    format!("mon-{}", gateway_platform::hex_encode(&bytes))
}

use std::collections::VecDeque;
use std::sync::atomic::AtomicUsize;

use std::sync::MutexGuard;

/// A row, shared by the monitor and its request's recording.
pub(crate) type Shared = Arc<Mutex<Row>>;

/// `row`, locked.
pub(crate) fn lock(row: &Shared) -> MutexGuard<'_, Row> {
    row.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How much is kept.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Limits {
    /// The most finished rows.
    pub(crate) finished: usize,
    /// The most bytes of full prompts, all rows together.
    pub(crate) prompts: usize,
    /// The most bytes the running rows' recordings hold together while
    /// gathering their replies.
    pub(crate) gathering: usize,
}

impl Limits {
    /// The spec's: 50 finished rows, 64 MiB of prompts.
    pub(crate) const SPEC: Self = Self {
        finished: 50,
        prompts: 64 * 1024 * 1024,
        gathering: 64 * 1024 * 1024,
    };
}

/// The bytes the running rows' recordings hold while gathering, all
/// together, within [`Limits::gathering`].
#[derive(Debug, Default)]
pub(in crate::log) struct Budget(AtomicUsize);

impl Budget {
    /// Takes `bytes` more when the total stays within `limit`.
    pub(crate) fn take(&self, bytes: usize, limit: usize) -> bool {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                used.checked_add(bytes).filter(|total| *total <= limit)
            })
            .is_ok()
    }

    /// Gives `bytes` back.
    pub(crate) fn give(&self, bytes: usize) {
        let _ = self
            .0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |used| {
                Some(used.saturating_sub(bytes))
            });
    }

    /// The bytes held now.
    #[cfg(test)]
    pub(crate) fn used(&self) -> usize {
        self.0.load(Ordering::Acquire)
    }
}

/// The rows.
#[derive(Debug, Default)]
pub(in crate::log) struct Rows {
    /// The running rows, oldest started first.
    pub(in crate::log) running: Vec<Shared>,
    /// The finished rows, newest finished first.
    pub(in crate::log) finished: VecDeque<Shared>,
}

impl Rows {
    /// Every row, newest first: running rows newest started first, then
    /// finished rows newest finished first.
    pub(crate) fn newest_first(&self) -> impl Iterator<Item = &Shared> {
        self.running.iter().rev().chain(self.finished.iter())
    }

    /// Drops the finished rows past `limits`, and lets go of the full
    /// prompts past its budget.
    pub(crate) fn trim(&mut self, limits: Limits) {
        self.finished.truncate(limits.finished);
        let mut used = 0usize;
        for row in self.newest_first() {
            let mut row = lock(row);
            let Some(size) = row.prompt.as_ref().map(|prompt| prompt.len()) else {
                continue;
            };
            if used + size <= limits.prompts {
                used += size;
            } else {
                row.prompt = None;
            }
        }
    }
}

/// The prompt of the request `body` sent to `route`, as text.
pub(crate) fn text(route: &str, body: &Map<String, Value>) -> String {
    if route == "/v1/completions" {
        return match body.get("prompt") {
            Some(Value::String(prompt)) => prompt.clone(),
            Some(other) => other.to_string(),
            None => String::new(),
        };
    }
    let mut turns = Vec::new();
    for system in [body.get("system"), body.get("instructions")]
        .into_iter()
        .flatten()
    {
        turns.push(format!("system: {}", content(system)));
    }
    match body.get("input") {
        Some(Value::String(input)) => turns.push(format!("user: {input}")),
        Some(Value::Array(items)) => turns.extend(items.iter().map(turn)),
        _ => {}
    }
    if let Some(Value::Array(messages)) = body.get("messages") {
        turns.extend(messages.iter().map(turn));
    }
    turns.join("\n\n")
}

/// One message or Responses item as `<role>: <text>`; an item without a
/// role is named by its type.
fn turn(message: &Value) -> String {
    let role = message
        .get("role")
        .or_else(|| message.get("type"))
        .and_then(Value::as_str)
        .unwrap_or("message");
    let mut text = message.get("content").map_or_else(String::new, content);
    let calls = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .is_some_and(|calls| !calls.is_empty());
    if text.is_empty() {
        if calls {
            "[tool calls]".clone_into(&mut text);
        } else if message.get("role").is_none() {
            text = format!("[{role}]");
        }
    }
    format!("{role}: {text}")
}

/// A message's content as text: text as it is, parts joined by line
/// breaks.
fn content(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Array(parts) => parts.iter().map(part).collect::<Vec<_>>().join("\n"),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// One part of a message: its text, `[image]` for a picture, else
/// `[<its type>]`.
fn part(part: &Value) -> String {
    if let Value::String(text) = part {
        return text.clone();
    }
    let kind = part.get("type").and_then(Value::as_str).unwrap_or("part");
    match (kind, part.get("text")) {
        ("text" | "input_text" | "output_text", Some(Value::String(text))) => text.clone(),
        ("image_url" | "input_image" | "image", _) => "[image]".to_owned(),
        _ => format!("[{kind}]"),
    }
}

/// The longest event line read, in bytes; a longer one is skipped.
pub(crate) const LINE_LIMIT: usize = 1024 * 1024;

/// What the model server's `timings` gave.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub(crate) struct Timings {
    /// `prompt_n` plus `cache_n`.
    pub(crate) prompt: Option<u64>,
    /// `predicted_n`.
    pub(crate) predicted: Option<u64>,
    /// `predicted_per_second`.
    pub(crate) predicted_per_second: Option<f64>,
    /// `prompt_per_second`.
    pub(crate) prompt_per_second: Option<f64>,
    /// `predicted_ms`.
    pub(crate) predicted_ms: Option<f64>,
}

/// An error the reply carried.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// Its message.
    pub(crate) message: String,
    /// Whether it was S-8.7's or S-8.21's `request_cancelled`.
    pub(crate) cancelled: bool,
}

/// What a reply gave so far.
#[derive(Debug, Default, Clone)]
pub(crate) struct Gathered {
    /// The text, at most [`REPLY`] and [`SLACK`] characters.
    pub(crate) reply: String,
    /// How many characters [`Gathered::reply`] holds.
    kept: usize,
    /// How many characters the reply gave in all.
    pub(crate) chars: usize,
    /// The usage's prompt and completion tokens.
    pub(crate) usage: [Option<u64>; 2],
    /// The model server's timings.
    pub(in crate::log) timings: Timings,
    /// The first choice's `finish_reason`, or Anthropic's `stop_reason`.
    pub(crate) stop_reason: Option<String>,
    /// The first error event.
    pub(crate) failed: Option<Failure>,
    /// Whether gathering stopped to keep the monitor within its memory.
    pub(crate) cut: bool,
}

impl Gathered {
    /// Takes one event of a streamed reply: OpenAI chat and completion
    /// chunks, Anthropic's events and the Responses events.
    pub(crate) fn event(&mut self, data: &Value) {
        if let Some(failure) = failure(data) {
            self.failed.get_or_insert(failure);
            return;
        }
        self.numbers(data);
        if let Some(choice) = Some(&data["choices"][0]).filter(|choice| choice.is_object()) {
            if let Some(delta) = choice.get("delta") {
                self.text(delta.get("content"));
                self.calls(delta.get("tool_calls"));
            }
            self.text(choice.get("text"));
            self.stop(choice.get("finish_reason"));
        }
        match data.get("type").and_then(Value::as_str) {
            Some("content_block_start") => {
                if let Some(block) = data.get("content_block") {
                    self.block(block, false);
                }
            }
            Some("content_block_delta") => {
                let delta = &data["delta"];
                self.text(delta.get("text"));
                self.text(delta.get("partial_json"));
            }
            Some("message_start") => self.numbers(&data["message"]),
            Some("message_delta") => self.stop(data["delta"].get("stop_reason")),
            Some("response.output_text.delta" | "response.function_call_arguments.delta") => {
                self.text(data.get("delta"));
            }
            Some("response.output_item.added") => {
                let item = &data["item"];
                if item["type"] == "function_call" {
                    self.tool_call(item["name"].as_str().unwrap_or_default());
                }
            }
            Some("response.completed") => self.numbers(&data["response"]),
            _ => {}
        }
    }

    /// Takes a whole reply: an OpenAI chat or completion, an Anthropic
    /// message or a Responses answer.
    pub(crate) fn whole(&mut self, data: &Value) {
        self.numbers(data);
        if let Some(choice) = Some(&data["choices"][0]).filter(|choice| choice.is_object()) {
            if let Some(message) = choice.get("message") {
                self.text(message.get("content"));
                self.calls(message.get("tool_calls"));
            }
            self.text(choice.get("text"));
            self.stop(choice.get("finish_reason"));
        }
        for block in data["content"].as_array().into_iter().flatten() {
            self.block(block, true);
        }
        self.stop(data.get("stop_reason"));
        for item in data["output"].as_array().into_iter().flatten() {
            match item["type"].as_str() {
                Some("message") => {
                    for part in item["content"].as_array().into_iter().flatten() {
                        if part["type"] == "output_text" {
                            self.text(part.get("text"));
                        }
                    }
                }
                Some("function_call") => {
                    self.tool_call(item["name"].as_str().unwrap_or_default());
                    self.text(item.get("arguments"));
                }
                _ => {}
            }
        }
    }

    /// Adds `text` when it is text, keeping at most [`REPLY`] and [`SLACK`]
    /// characters and counting all.
    fn text(&mut self, text: Option<&Value>) {
        let Some(Value::String(text)) = text else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let count = text.chars().count();
        self.chars = self.chars.saturating_add(count);
        let room = (REPLY + SLACK).saturating_sub(self.kept);
        if room == 0 {
            return;
        }
        if count <= room {
            self.reply.push_str(text);
        } else {
            self.reply.extend(text.chars().take(room));
        }
        self.kept += count.min(room);
    }

    /// Starts a tool call named `name`, on a line of its own.
    fn tool_call(&mut self, name: &str) {
        if self.chars > 0 {
            self.text(Some(&Value::from("\n")));
        }
        self.text(Some(&Value::from(format!("Tool call: {name}("))));
    }

    /// OpenAI's tool calls, whole or as stream pieces.
    fn calls(&mut self, calls: Option<&Value>) {
        for call in calls.and_then(Value::as_array).into_iter().flatten() {
            if let Some(name) = call["function"].get("name").and_then(Value::as_str) {
                self.tool_call(name);
            }
            self.text(call["function"].get("arguments"));
        }
    }

    /// An Anthropic content block; a whole one's tool input comes with it.
    fn block(&mut self, block: &Value, whole: bool) {
        match block["type"].as_str() {
            Some("text") => self.text(block.get("text")),
            Some("tool_use") => {
                self.tool_call(block["name"].as_str().unwrap_or_default());
                if whole && let Some(input) = block.get("input") {
                    self.text(Some(&Value::from(input.to_string())));
                }
            }
            _ => {}
        }
    }

    /// The first stop reason given.
    fn stop(&mut self, reason: Option<&Value>) {
        if self.stop_reason.is_none()
            && let Some(Value::String(reason)) = reason
        {
            self.stop_reason = Some(keep(reason, NAME + SLACK));
        }
    }

    /// The `usage` and `timings` in `data`, each count as last given.
    fn numbers(&mut self, data: &Value) {
        let whole = |value: &Value, names: [&str; 2]| {
            names
                .iter()
                .find_map(|name| value.get(*name).and_then(Value::as_u64))
        };
        if let Some(usage) = data.get("usage").filter(|usage| usage.is_object()) {
            if let Some(prompt) = whole(usage, ["prompt_tokens", "input_tokens"]) {
                self.usage[0] = Some(prompt);
            }
            if let Some(completion) = whole(usage, ["completion_tokens", "output_tokens"]) {
                self.usage[1] = Some(completion);
            }
        }
        if let Some(timings) = data.get("timings").filter(|timings| timings.is_object()) {
            let count = |name: &str| timings.get(name).and_then(Value::as_u64);
            let rate = |name: &str| timings.get(name).and_then(Value::as_f64);
            if let Some(prompt) = count("prompt_n") {
                self.timings.prompt = Some(prompt.saturating_add(count("cache_n").unwrap_or(0)));
            }
            let found = &mut self.timings;
            found.predicted = count("predicted_n").or(found.predicted);
            found.predicted_per_second =
                rate("predicted_per_second").or(found.predicted_per_second);
            found.prompt_per_second = rate("prompt_per_second").or(found.prompt_per_second);
            found.predicted_ms = rate("predicted_ms").or(found.predicted_ms);
        }
    }
}

/// Whether an SSE JSON object marks the terminal event of a non-`[DONE]` stream.
fn is_stream_end(value: &Value) -> bool {
    matches!(
        value.get("type").and_then(Value::as_str),
        Some("message_stop" | "response.completed" | "response.incomplete" | "response.failed")
    )
}

/// The error an event's `data` carries, if any.
fn failure(data: &Value) -> Option<Failure> {
    let error = data.get("error").or_else(|| {
        (data.get("type").and_then(Value::as_str) == Some("response.failed"))
            .then(|| data.get("response").and_then(|resp| resp.get("error")))
            .flatten()
    })?;
    let message = match error {
        Value::String(message) => message.clone(),
        Value::Object(fields) => fields
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        _ => return None,
    };
    Some(Failure {
        message,
        cancelled: error["code"] == "request_cancelled",
    })
}

/// The error a reply with status `status` and body `body` carried: its
/// message, else the status.
pub(crate) fn error_body(status: u16, body: &[u8]) -> Failure {
    serde_json::from_slice::<Value>(body)
        .ok()
        .as_ref()
        .and_then(failure)
        .filter(|failure| !failure.message.is_empty())
        .unwrap_or_else(|| Failure {
            message: format!("The reply's status was {status}."),
            cancelled: false,
        })
}

/// Splits an event stream into its events' data, line by line, whatever
/// the pieces it comes in. A line longer than [`LINE_LIMIT`] is skipped,
/// and an event's data past it is dropped.
#[derive(Debug, Default)]
pub(crate) struct Events {
    line: Vec<u8>,
    skipping: bool,
    data: Option<String>,
}

impl Events {
    /// The bytes it holds.
    pub(crate) fn held(&self) -> usize {
        self.line.len() + self.data.as_ref().map_or(0, String::len)
    }

    /// Takes `bytes`, giving `each` the data of every event they end.
    pub(crate) fn push(&mut self, bytes: &[u8], each: &mut dyn FnMut(&str)) {
        for piece in bytes.split_inclusive(|byte| *byte == b'\n') {
            if !self.skipping {
                if self.line.len() + piece.len() > LINE_LIMIT {
                    self.skipping = true;
                    self.line.clear();
                } else {
                    self.line.extend_from_slice(piece);
                }
            }
            if piece.ends_with(b"\n") {
                if self.skipping {
                    self.skipping = false;
                } else {
                    let line = std::mem::take(&mut self.line);
                    self.line_ended(&line, each);
                }
            }
        }
    }

    /// The stream ended: the data of an event left unended.
    pub(crate) fn end(&mut self, each: &mut dyn FnMut(&str)) {
        if !self.skipping && !self.line.is_empty() {
            let line = std::mem::take(&mut self.line);
            self.line_ended(&line, each);
        }
        if let Some(data) = self.data.take() {
            each(&data);
        }
    }

    /// One whole line: a blank one ends the event.
    fn line_ended(&mut self, line: &[u8], each: &mut dyn FnMut(&str)) {
        let line = line.strip_suffix(b"\n").unwrap_or(line);
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.is_empty() {
            if let Some(data) = self.data.take() {
                each(&data);
            }
            return;
        }
        let Some(value) = line.strip_prefix(b"data:") else {
            return;
        };
        let value = value.strip_prefix(b" ").unwrap_or(value);
        let value = String::from_utf8_lossy(value);
        match &mut self.data {
            Some(data) if data.len() + value.len() < LINE_LIMIT => {
                data.push('\n');
                data.push_str(&value);
            }
            Some(_) => {}
            None => self.data = Some(value.into_owned()),
        }
    }
}

use schemars::JsonSchema;
use serde::Serialize;
use std::time::SystemTime;
use std::time::UNIX_EPOCH;

use gateway_platform::hide_secret_values as hide_values;
/// The longest preview, in characters.
pub(crate) const PREVIEW: usize = 360;

/// The longest reply kept, in characters.
pub(crate) const REPLY: usize = 12_000;

/// The longest error kept, in characters.
pub(crate) const ERROR: usize = 1_000;

/// The longest model name or stop reason shown, in characters.
pub(crate) const NAME: usize = 256;

/// How many characters more than shown are kept, so a key at the cut is
/// hidden whole before cutting.
pub(crate) const SLACK: usize = 1_024;

/// Where a row stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Status {
    /// Its reply has not been sent yet.
    Running,
    /// The reply ended normally.
    Completed,
    /// The reply was an error, carried an error event or broke.
    Error,
    /// The request was stopped, or the caller went away first.
    Cancelled,
}

/// One recorded request, as kept in memory.
#[derive(Debug)]
pub(crate) struct Row {
    /// `mon-` and 32 hexadecimal digits.
    pub(crate) id: String,
    /// The path asked.
    pub(crate) route: String,
    /// The `model` the request sent.
    pub(crate) model: Option<String>,
    /// Whether it came with the key or the sign-in cookie.
    pub(crate) with_key: bool,
    /// The local model chosen for it, for the queue; never shown.
    pub(crate) local: Option<String>,
    /// Where it stands.
    pub(crate) status: Status,
    /// When it arrived, in seconds since 1970.
    pub(crate) started_at: f64,
    /// When it last changed.
    pub(crate) updated_at: f64,
    /// When it ended.
    pub(crate) finished_at: Option<f64>,
    /// When it arrived, for the durations.
    pub(crate) arrived: Instant,
    /// When it ended, for the duration.
    pub(crate) ended: Option<Instant>,
    /// The full prompt text, until let go.
    pub(crate) prompt: Option<Arc<String>>,
    /// The prompt's first characters, enough for the preview with a key
    /// at its cut hidden whole.
    pub(crate) prompt_head: String,
    /// Whether [`Row::prompt_head`] is the whole prompt.
    pub(crate) prompt_whole: bool,
    /// What its reply gave so far.
    pub(in crate::log) gathered: Gathered,
    /// For a stream: milliseconds from arrival to the first text.
    pub(crate) first_token_ms: Option<u64>,
    /// The error's message, at most [`ERROR`] and [`SLACK`] characters.
    pub(crate) error: Option<String>,
}

/// A row as the routes show it.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct Entry {
    /// `mon-` and 32 lower-case hexadecimal digits.
    pub(crate) id: String,
    /// The path asked.
    pub(crate) route: String,
    /// `POST`.
    pub(crate) method: String,
    /// The `model` the request sent, or null.
    pub(crate) model: Option<String>,
    /// Whether it came with the key or the sign-in cookie.
    pub(crate) with_key: bool,
    /// `request`.
    pub(crate) kind: String,
    /// `running`, `completed`, `error` or `cancelled`.
    pub(crate) status: Status,
    /// When it arrived, in seconds since 1970.
    pub(crate) started_at: f64,
    /// When it last changed, in seconds since 1970.
    pub(crate) updated_at: f64,
    /// When it ended, in seconds since 1970; null while running.
    pub(crate) finished_at: Option<f64>,
    /// Milliseconds to its end, or to now while running.
    pub(crate) duration_ms: u64,
    /// The prompt's first 360 characters.
    pub(crate) prompt_preview: String,
    /// The reply's first 360 characters.
    pub(crate) reply_preview: String,
    /// Whether the preview is shorter than the prompt, or the full prompt
    /// was let go.
    pub(crate) prompt_truncated: bool,
    /// Whether the reply passed 12,000 characters, or its gathering
    /// stopped to keep the monitor's memory within its limit.
    pub(crate) reply_truncated: bool,
    /// From the reply's usage, else the model server's timings.
    pub(crate) prompt_tokens: Option<u64>,
    /// From the reply's usage, else the model server's timings.
    pub(crate) completion_tokens: Option<u64>,
    /// Their sum when either is known.
    pub(crate) total_tokens: Option<u64>,
    /// The model server's `predicted_per_second`.
    pub(crate) tokens_per_second: Option<f64>,
    /// The model server's `prompt_per_second`.
    pub(crate) prompt_tokens_per_second: Option<f64>,
    /// The model server's `predicted_ms`.
    pub(crate) decode_ms: Option<f64>,
    /// For a stream: milliseconds from arrival to the first text.
    pub(crate) first_token_ms: Option<u64>,
    /// The first choice's `finish_reason`, or Anthropic's `stop_reason`.
    pub(crate) stop_reason: Option<String>,
    /// The error's message, at most 1,000 characters.
    pub(crate) error: Option<String>,
}

/// One row in full.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub(crate) struct Full {
    /// The row.
    #[serde(flatten)]
    pub(crate) entry: Entry,
    /// The gathered reply, at most 12,000 characters.
    pub(crate) reply: String,
    /// The prompt text, or null when not asked for or let go.
    pub(crate) prompt: Option<String>,
}

impl Row {
    /// The row as shown, keys `secrets` hidden, its duration to `now`
    /// while running.
    pub(crate) fn entry(&self, secrets: &[String], now: Instant) -> Entry {
        let head = hide_values(&self.prompt_head, secrets);
        let reply = hide_values(&self.gathered.reply, secrets);
        let numbers = &self.gathered;
        let prompt_tokens = numbers.usage[0].or(numbers.timings.prompt);
        let completion_tokens = numbers.usage[1].or(numbers.timings.predicted);
        let total_tokens = (prompt_tokens.is_some() || completion_tokens.is_some()).then(|| {
            prompt_tokens
                .unwrap_or(0)
                .saturating_add(completion_tokens.unwrap_or(0))
        });
        let to = self.ended.unwrap_or(now);
        Entry {
            id: self.id.clone(),
            route: self.route.clone(),
            method: "POST".to_owned(),
            model: self
                .model
                .as_deref()
                .map(|model| cut(&hide_values(model, secrets), NAME)),
            with_key: self.with_key,
            kind: "request".to_owned(),
            status: self.status,
            started_at: self.started_at,
            updated_at: self.updated_at,
            finished_at: self.finished_at,
            duration_ms: u64::try_from(to.saturating_duration_since(self.arrived).as_millis())
                .unwrap_or(u64::MAX),
            prompt_truncated: self.prompt.is_none()
                || !self.prompt_whole
                || head.chars().nth(PREVIEW).is_some(),
            prompt_preview: cut(&head, PREVIEW),
            reply_preview: cut(&reply, PREVIEW),
            reply_truncated: numbers.chars > REPLY || numbers.cut,
            prompt_tokens,
            completion_tokens,
            total_tokens,
            tokens_per_second: numbers.timings.predicted_per_second,
            prompt_tokens_per_second: numbers.timings.prompt_per_second,
            decode_ms: numbers.timings.predicted_ms,
            first_token_ms: self.first_token_ms,
            stop_reason: numbers
                .stop_reason
                .as_deref()
                .map(|reason| cut(&hide_values(reason, secrets), NAME)),
            error: self
                .error
                .as_deref()
                .map(|error| cut(&hide_values(error, secrets), ERROR)),
        }
    }

    /// The gathered reply as shown, keys `secrets` hidden.
    pub(crate) fn reply(&self, secrets: &[String]) -> String {
        cut(&hide_values(&self.gathered.reply, secrets), REPLY)
    }
}

/// `text` cut to `limit` characters: the first `limit - 3` and `...`.
pub(crate) fn cut(text: &str, limit: usize) -> String {
    if text.chars().nth(limit).is_none() {
        return text.to_owned();
    }
    let end = text
        .char_indices()
        .nth(limit.saturating_sub(3))
        .map_or(text.len(), |(at, _)| at);
    format!("{}...", &text[..end])
}

/// At most `limit` characters of `text`.
pub(crate) fn keep(text: &str, limit: usize) -> String {
    text.char_indices()
        .nth(limit)
        .map_or_else(|| text.to_owned(), |(at, _)| text[..at].to_owned())
}

/// Now, in seconds since 1970.
pub(crate) fn now_seconds() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |since| since.as_secs_f64())
}

use std::pin::Pin;

use axum::body::Body;
use axum::body::Bytes;
use axum::body::HttpBody;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use hyper::body::Frame;
use hyper::body::SizeHint;
use std::task::Context;
use std::task::Poll;

/// The header naming a reply's row.
pub(crate) const HEADER: &str = "x-runvil-monitor-id";

/// The most of a whole reply read for the monitor;
/// a longer one passes on, its text not gathered.
const WHOLE_LIMIT: usize = 4 * 1024 * 1024;

/// The most of an error answer read for its message.
const ERROR_LIMIT: usize = 64 * 1024;

/// The recording of one request, from its arrival until its reply has been
/// sent; dropped before that, its row ends `cancelled`.
#[derive(Debug)]
pub(crate) struct Recording {
    monitor: Arc<Monitor>,
    row: Shared,
    open: bool,
    /// The bytes it holds of the monitor's gathering budget.
    held: usize,
}

impl Recording {
    /// The recording of `row`.
    pub(crate) fn new(monitor: Arc<Monitor>, row: Shared) -> Self {
        Self {
            monitor,
            row,
            open: true,
            held: 0,
        }
    }

    /// Its row's id.
    pub(crate) fn id(&self) -> String {
        lock(&self.row).id.clone()
    }

    /// The request goes to the local model `name`.
    pub(crate) fn chose_local(&self, name: &str) {
        lock(&self.row).local = Some(name.to_owned());
    }

    /// `response` with the row's id, its body recorded as it passes.
    pub(crate) fn reply(self, response: Response) -> Response {
        let (mut parts, body) = response.into_parts();
        if let Ok(id) = HeaderValue::from_str(&self.id()) {
            parts.headers.insert(HEADER, id);
        }
        let streamed = parts
            .headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"));
        let read = if !parts.status.is_success() {
            Read::Failed(parts.status, Vec::new())
        } else if streamed {
            Read::Stream(Events::default())
        } else {
            Read::Whole(Some(Vec::new()))
        };
        // The server stops reading at a known length and drops the body
        // without asking for its end, so the row ends at the last byte.
        let left = parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        let mut watched = Watched {
            body,
            left,
            read,
            recording: Some(self),
        };
        // An empty body is never read: the row ends now.
        if watched.body.is_end_stream() {
            watched.ended(false);
        }
        // A body, not a stream, so its exact size (and Content-Length)
        // is kept for whole replies.
        Response::from_parts(parts, Body::new(watched))
    }

    /// Holds `wanted` bytes of the monitor's gathering budget, giving back
    /// what it held over; false, holding as before, when the budget has no
    /// room for more.
    fn hold(&mut self, wanted: usize) -> bool {
        let budget = &self.monitor.budget;
        if wanted <= self.held {
            budget.give(self.held - wanted);
        } else if !budget.take(wanted - self.held, self.monitor.limits.gathering) {
            return false;
        }
        self.held = wanted;
        true
    }

    /// Stops gathering: the row is marked cut and holds only its reply.
    fn cut(&mut self, reply: usize) {
        lock(&self.row).gathered.cut = true;
        tracing::debug!("the request monitor stopped gathering a reply: its memory is full");
        self.hold(reply.min(self.held));
    }

    /// Ends the row with `outcome` and `error`, giving back what it held.
    fn finish(&mut self, outcome: EndOutcome, error: Option<String>) {
        self.monitor.budget.give(std::mem::take(&mut self.held));
        if self.open {
            self.open = false;
            self.monitor.outcomes.record(outcome);
            self.monitor.finish(&self.row, outcome.row_status(), error);
        }
    }

    /// Ends the row as `failure` says, or completed.
    fn end(mut self, failure: Option<Failure>) {
        match failure {
            None => self.finish(EndOutcome::Completed, None),
            Some(failure) if failure.cancelled => {
                self.finish(EndOutcome::Cancelled, Some(failure.message));
            }
            Some(failure) => self.finish(EndOutcome::Error, Some(failure.message)),
        }
    }
}

impl Drop for Recording {
    fn drop(&mut self) {
        self.finish(EndOutcome::ClientDisconnected, None);
    }
}

/// Active request tracker: either a full [`Recording`] (`request_monitor = true`)
/// or a zero-buffering [`OutcomeGuard`] (`request_monitor = false`).
#[derive(Debug)]
pub(crate) enum Tracked {
    Full(Recording),
    CountsOnly(OutcomeGuard),
}

impl Tracked {
    pub(crate) const fn recording(&self) -> Option<&Recording> {
        match self {
            Self::Full(recording) => Some(recording),
            Self::CountsOnly(_) => None,
        }
    }

    pub(crate) fn reply(self, response: Response) -> Response {
        match self {
            Self::Full(recording) => recording.reply(response),
            Self::CountsOnly(guard) => guard.reply(response),
        }
    }
}

/// Lightweight end-state guard used when full request monitoring is off.
#[derive(Debug)]
pub(crate) struct OutcomeGuard {
    monitor: Arc<Monitor>,
    open: bool,
}

impl OutcomeGuard {
    fn finish(&mut self, outcome: EndOutcome) {
        if self.open {
            self.open = false;
            self.monitor.outcomes.record(outcome);
        }
    }

    fn reply(mut self, response: Response) -> Response {
        let (parts, body) = response.into_parts();
        let streamed = parts
            .headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("text/event-stream"));
        let left = parts
            .headers
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok())
            .and_then(|value| value.parse::<usize>().ok());
        if !parts.status.is_success() {
            let mut counted = CountedBody {
                body,
                left,
                mode: CountMode::Failed(parts.status, Vec::new()),
                guard: Some(self),
            };
            if counted.body.is_end_stream() || left == Some(0) {
                counted.ended(false);
            }
            return Response::from_parts(parts, Body::new(counted));
        }
        if !streamed && (body.is_end_stream() || left == Some(0)) {
            self.finish(EndOutcome::Completed);
            return Response::from_parts(parts, body);
        }
        let mode = if streamed {
            CountMode::Stream {
                events: Events::default(),
                failed: None,
            }
        } else {
            CountMode::Whole
        };
        let mut counted = CountedBody {
            body,
            left,
            mode,
            guard: Some(self),
        };
        if counted.body.is_end_stream() || left == Some(0) {
            counted.ended(false);
        }
        Response::from_parts(parts, Body::new(counted))
    }
}

impl Drop for OutcomeGuard {
    fn drop(&mut self) {
        self.finish(EndOutcome::ClientDisconnected);
    }
}

enum CountMode {
    Whole,
    Failed(StatusCode, Vec<u8>),
    Stream {
        events: Events,
        failed: Option<bool>,
    },
}

struct CountedBody {
    body: Body,
    left: Option<usize>,
    mode: CountMode,
    guard: Option<OutcomeGuard>,
}

impl CountedBody {
    fn seen(&mut self, bytes: &[u8]) {
        if self.guard.is_none() {
            return;
        }
        match &mut self.mode {
            CountMode::Whole => {}
            CountMode::Failed(_, buffer) => {
                let room = ERROR_LIMIT.saturating_sub(buffer.len());
                buffer.extend_from_slice(&bytes[..bytes.len().min(room)]);
            }
            CountMode::Stream { events, failed } => {
                let mut done = false;
                events.push(bytes, &mut |data| {
                    if data == "[DONE]" {
                        done = true;
                    } else if let Ok(value) = serde_json::from_str::<Value>(data) {
                        done |= is_stream_end(&value);
                        if let Some(err) = failure(&value) {
                            failed.get_or_insert(err.cancelled);
                        }
                    }
                });
                if done {
                    self.ended(false);
                }
            }
        }
    }

    fn ended(&mut self, broke: bool) {
        let Some(mut guard) = self.guard.take() else {
            return;
        };
        let outcome = match &mut self.mode {
            CountMode::Failed(status, buffer) => {
                if error_body(status.as_u16(), buffer).cancelled {
                    EndOutcome::Cancelled
                } else {
                    EndOutcome::Error
                }
            }
            _ if broke => EndOutcome::Error,
            CountMode::Whole => EndOutcome::Completed,
            CountMode::Stream { events, failed } => {
                events.end(&mut |data| {
                    if let Ok(value) = serde_json::from_str::<Value>(data)
                        && let Some(err) = failure(&value)
                    {
                        failed.get_or_insert(err.cancelled);
                    }
                });
                match *failed {
                    Some(true) => EndOutcome::Cancelled,
                    Some(false) => EndOutcome::Error,
                    None => EndOutcome::Completed,
                }
            }
        };
        guard.finish(outcome);
    }
}

impl HttpBody for CountedBody {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.body).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                let Some(bytes) = frame.data_ref() else {
                    return polled;
                };
                self.seen(bytes);
                if let Some(left) = &mut self.left {
                    *left = left.saturating_sub(bytes.len());
                    if *left == 0 {
                        self.ended(false);
                    }
                }
            }
            Poll::Ready(Some(Err(_))) => self.ended(true),
            Poll::Ready(None) => self.ended(false),
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

/// How a reply's body is read.
enum Read {
    /// An event stream, event by event.
    Stream(Events),
    /// A whole reply, read at its end; `None` once past [`WHOLE_LIMIT`].
    Whole(Option<Vec<u8>>),
    /// An error answer, read at its end for its message.
    Failed(StatusCode, Vec<u8>),
    /// Not read: gathering stopped (with the status of an error answer).
    Off(Option<StatusCode>),
}

impl Read {
    /// The bytes it holds.
    fn held(&self) -> usize {
        match self {
            Self::Stream(events) => events.held(),
            Self::Whole(Some(buffer)) | Self::Failed(_, buffer) => buffer.len(),
            Self::Whole(None) | Self::Off(_) => 0,
        }
    }
}

/// A reply's body, passed on unchanged, its size included, while its
/// recording reads it.
struct Watched {
    body: Body,
    /// The bytes still to come, when the reply's length is known.
    left: Option<usize>,
    read: Read,
    recording: Option<Recording>,
}

impl Watched {
    /// Reads `bytes` as they pass.
    fn seen(&mut self, bytes: &[u8]) {
        let Some(recording) = self.recording.as_mut() else {
            return;
        };
        if matches!(self.read, Read::Off(_)) {
            return;
        }
        // Reading `bytes` grows what is held by at most twice their size.
        let reply = lock(&recording.row).gathered.reply.len();
        let wanted = (self.read.held() + reply).saturating_add(bytes.len().saturating_mul(2));
        if !recording.hold(wanted) {
            recording.cut(reply);
            let status = match &self.read {
                Read::Failed(status, _) => Some(*status),
                _ => None,
            };
            self.read = Read::Off(status);
            return;
        }
        let mut done = false;
        match &mut self.read {
            Read::Stream(events) => {
                let mut row = lock(&recording.row);
                let before = row.gathered.chars;
                events.push(bytes, &mut |data| {
                    if data == "[DONE]" {
                        done = true;
                    } else if let Ok(value) = serde_json::from_str::<Value>(data) {
                        done |= is_stream_end(&value);
                        row.gathered.event(&value);
                    }
                });
                if row.first_token_ms.is_none() && row.gathered.chars > before {
                    let elapsed = row.arrived.elapsed().as_millis();
                    row.first_token_ms = Some(u64::try_from(elapsed).unwrap_or(u64::MAX));
                }
                row.updated_at = now_seconds();
            }
            Read::Whole(kept) => {
                if let Some(buffer) = kept {
                    if buffer.len() + bytes.len() > WHOLE_LIMIT {
                        tracing::debug!(
                            "the request monitor did not gather a whole reply over {WHOLE_LIMIT} bytes"
                        );
                        *kept = None;
                    } else {
                        buffer.extend_from_slice(bytes);
                    }
                }
            }
            Read::Failed(_, buffer) => {
                let room = ERROR_LIMIT.saturating_sub(buffer.len());
                buffer.extend_from_slice(&bytes[..bytes.len().min(room)]);
            }
            Read::Off(_) => {}
        }
        let held = self.read.held() + lock(&recording.row).gathered.reply.len();
        recording.hold(held);
        // A stream past its end counts as ended, even if the caller leaves
        // before asking for the rest.
        if done {
            self.ended(false);
        }
    }

    /// The body ended, or broke with `broke`: the row ends.
    fn ended(&mut self, broke: bool) {
        let Some(recording) = self.recording.take() else {
            return;
        };
        let failure = match &mut self.read {
            Read::Failed(status, buffer) => Some(error_body(status.as_u16(), buffer)),
            Read::Off(Some(status)) => Some(error_body(status.as_u16(), &[])),
            _ if broke => Some(Failure {
                message: "The reply broke off before its end.".to_owned(),
                cancelled: false,
            }),
            Read::Off(None) => lock(&recording.row).gathered.failed.clone(),
            Read::Stream(events) => {
                let mut row = lock(&recording.row);
                events.end(&mut |data| {
                    if let Ok(value) = serde_json::from_str::<Value>(data) {
                        row.gathered.event(&value);
                    }
                });
                row.gathered.failed.clone()
            }
            Read::Whole(kept) => {
                if let Some(value) = kept
                    .take()
                    .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
                {
                    lock(&recording.row).gathered.whole(&value);
                }
                None
            }
        };
        recording.end(failure);
    }
}

impl HttpBody for Watched {
    type Data = Bytes;
    type Error = axum::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, axum::Error>>> {
        let polled = Pin::new(&mut self.body).poll_frame(cx);
        match &polled {
            Poll::Ready(Some(Ok(frame))) => {
                let Some(bytes) = frame.data_ref() else {
                    return polled;
                };
                self.seen(bytes);
                if let Some(left) = &mut self.left {
                    *left = left.saturating_sub(bytes.len());
                    if *left == 0 {
                        self.ended(false);
                    }
                }
            }
            Poll::Ready(Some(Err(_))) => self.ended(true),
            Poll::Ready(None) => self.ended(false),
            Poll::Pending => {}
        }
        polled
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

#[cfg(test)]
#[path = "monitor-tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "monitor-keep-tests.rs"]
mod keep_tests;

#[cfg(test)]
#[path = "monitor-prompt-tests.rs"]
mod prompt_tests;

#[cfg(test)]
#[path = "monitor-reply-tests.rs"]
mod reply_tests;

#[cfg(test)]
#[path = "monitor-watch-tests.rs"]
mod watch_tests;
