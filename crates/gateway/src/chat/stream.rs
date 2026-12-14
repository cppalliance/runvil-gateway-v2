//! Passing a model server's reply body on as it arrives (S-4.2).
//!
//! A task of its own reads the model server's body; when the caller goes
//! away, or a time limit ends the reply, the task drops the model server's
//! reply, so the model server stops working on it (S-4.2, S-8.6).
//!
//! An event stream is split into its events (each ends at a blank line,
//! `\n\n` or `\r\n\r\n`), and each whole event is passed on as it came, so
//! the Gateway can add comments between events and replace error events:
//! - `: keep-alive` after each keep-alive interval without anything from
//!   the model server, only between events (S-8.1);
//! - the model server's own error event in the contract's shape, which then
//!   ends the stream (S-8.8, C-4.3);
//! - a stream that breaks, or ends without `data: [DONE]` and without an
//!   error event of its own, ends with the Gateway's `upstream_transport`
//!   error event (S-8.7, C-4.3);
//! - a first word that is late, or a stall between pieces, ends it with the
//!   Gateway's `first_token_timeout` or `stream_stall_timeout` error event
//!   (S-8.5, S-8.6, S-8.7; [`super::limits`]).
//!
//! A plain reply is passed on as it arrives; one that breaks, or runs out
//! of time the same way, is cut off. A streamed request whose reply is slow
//! gets an early stream first ([`early()`], S-8.2).
//!
//! A provider's stream in another format goes through a [`Translation`]
//! instead of being split and passed on (S-16.17, S-16.23): its chunks get
//! the same keep-alives, time limits, caller-gone stop and error events. Any
//! whole event from the provider carrying `data:` is its first word
//! (decision 464, S-8.5, D-129); a stream
//! the translation ends (its ending, or the provider's error event) ends
//! well, and one that breaks ends with `upstream_transport` (S-8.7).

use crate::chat::limits::Clock;
use crate::chat::limits::Expired;
use crate::chat::limits::sleep_until;
use crate::chat::sse::Splitter;
use crate::chat::sse::data;
use axum::body::Body;
use axum::body::Bytes;
use gateway_platform::causes;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::fmt;
use std::io;
use tokio::sync::mpsc;
use tokio::time::Instant;
/// A provider's stream translated into OpenAI chunks as it arrives.
pub(super) trait Translation: Send + fmt::Debug {
    /// Takes the provider's `bytes`: whether they completed any event
    /// carrying `data:` (the first word, S-8.5), and the text to send.
    fn push(&mut self, bytes: &[u8]) -> (bool, Vec<String>);
    /// The provider's stream ended: the text left to send.
    fn end(&mut self) -> Vec<String>;
    /// Whether the translated stream is over, so nothing more is read.
    fn finished(&self) -> bool;
}

/// The comment sent while the model server is silent (S-8.1).
const KEEP_ALIVE: &[u8] = b": keep-alive\n\n";

/// How many pieces of the model server's body may wait unread.
const BACKLOG: usize = 16;

/// What the reading task hands on.
#[derive(Debug)]
enum Piece {
    /// More of the body.
    Bytes(Bytes),
    /// The body broke, for this reason.
    Broke(String),
    /// The body ended.
    End,
}

/// Starts the task reading `reply`'s body; the pieces come out of the
/// receiver. Closing or dropping the receiver drops `reply`.
fn read(mut reply: reqwest::Response) -> mpsc::Receiver<Piece> {
    let (sender, receiver) = mpsc::channel(BACKLOG);
    tokio::spawn(async move {
        loop {
            let piece = tokio::select! {
                () = sender.closed() => return,
                chunk = reply.chunk() => match chunk {
                    Ok(Some(bytes)) => Piece::Bytes(bytes),
                    Ok(None) => Piece::End,
                    Err(error) => Piece::Broke(causes(&error)),
                },
            };
            let last = !matches!(piece, Piece::Bytes(_));
            if sender.send(piece).await.is_err() || last {
                return;
            }
        }
    });
    receiver
}

/// A plain reply's body, passed on as it arrives within `clock`'s limits,
/// changed as `shape` says; one that breaks or runs out of time is cut off
/// (the connection is closed mid-body).
pub(super) fn plain(reply: reqwest::Response, clock: Clock, shape: Shape) -> Body {
    let state = Plain::new(read(reply), clock, shape);
    let stream = futures_util::stream::unfold(Some(state), |state| async move {
        let mut state = state?;
        match state.next().await? {
            Ok(bytes) => Some((Ok(bytes), Some(state))),
            Err(error) => Some((Err(error), None)),
        }
    });
    Body::from_stream(stream)
}

/// The state of a plain reply's body.
#[derive(Debug)]
struct Plain {
    pieces: mpsc::Receiver<Piece>,
    clock: Clock,
    /// The ids changed as it passes, for old-style completions (S-4.4).
    ids: Option<Ids>,
}

impl Plain {
    fn new(pieces: mpsc::Receiver<Piece>, clock: Clock, shape: Shape) -> Self {
        Self {
            pieces,
            clock,
            ids: shape.changes_plain().then(Ids::default),
        }
    }

    /// The next bytes; an error to cut the body off; `None` at its end.
    async fn next(&mut self) -> Option<Result<Bytes, io::Error>> {
        loop {
            let limit = self.clock.next();
            tokio::select! {
                biased;
                piece = self.pieces.recv() => return match piece? {
                    Piece::Bytes(bytes) if bytes.is_empty() => continue,
                    Piece::Bytes(bytes) => {
                        // A plain reply's bytes are all words: the first
                        // stops the first-word limit, each holds off a stall.
                        self.clock.first_word(Instant::now());
                        let Some(ids) = self.ids.as_mut() else {
                            return Some(Ok(bytes));
                        };
                        let changed = ids.push(&bytes);
                        if changed.is_empty() {
                            continue;
                        }
                        Some(Ok(Bytes::from(changed)))
                    }
                    Piece::Broke(reason) => Some(Err(io::Error::other(reason))),
                    Piece::End => self
                        .ids
                        .as_mut()
                        .map(Ids::end)
                        .filter(|rest| !rest.is_empty())
                        .map(|rest| Ok(Bytes::from(rest))),
                },
                () = sleep_until(limit.map(|(at, _)| at)) => {
                    self.pieces.close();
                    let (message, _) = self.clock.message(limit.map_or(Expired::Stall, |(_, which)| which));
                    return Some(Err(io::Error::other(message)));
                }
            }
        }
    }
}

/// An event-stream reply's body for the model `model`, within `clock`'s
/// limits (S-8.1, S-8.5 to S-8.8), through `translation` when given, else
/// changed as `shape` says.
pub(super) fn events(
    reply: reqwest::Response,
    clock: Clock,
    model: &str,
    translation: Option<Box<dyn Translation>>,
    shape: Shape,
) -> Body {
    let mut state = Events::new(read(reply), clock, model, shape);
    state.translation = translation;
    let stream = futures_util::stream::unfold(state, |mut state| async move {
        let bytes = state.next().await?;
        Some((Ok::<Bytes, Infallible>(bytes), state))
    });
    Body::from_stream(stream)
}

/// The state of a relayed event stream.
#[derive(Debug)]
struct Events {
    pieces: mpsc::Receiver<Piece>,
    clock: Clock,
    model: String,
    splitter: Splitter,
    out: VecDeque<Bytes>,
    /// Since when nothing came and nothing was said (S-8.1).
    quiet_since: Instant,
    /// Whether the last bytes passed on ended an event.
    at_boundary: bool,
    /// Whether `data: [DONE]` or an error event was passed on.
    ended_well: bool,
    /// Whether nothing more is to be read.
    finished: bool,
    /// The translation the provider's stream goes through, if any.
    translation: Option<Box<dyn Translation>>,
    /// What the route changes in each event, and which end it well.
    shape: Shape,
}

impl Events {
    fn new(pieces: mpsc::Receiver<Piece>, clock: Clock, model: &str, shape: Shape) -> Self {
        Self {
            pieces,
            clock,
            model: model.to_owned(),
            splitter: Splitter::default(),
            out: VecDeque::new(),
            quiet_since: Instant::now(),
            at_boundary: true,
            ended_well: false,
            finished: false,
            translation: None,
            shape,
        }
    }

    /// The same stream, through `translation`.
    fn translating(mut self, translation: Box<dyn Translation>) -> Self {
        self.translation = Some(translation);
        self
    }

    /// The next bytes to send; `None` at the end.
    async fn next(&mut self) -> Option<Bytes> {
        loop {
            if let Some(bytes) = self.out.pop_front() {
                return Some(bytes);
            }
            if self.finished {
                return None;
            }
            let keepalive_at = self.quiet_since.checked_add(self.clock.keepalive());
            let limit = self.clock.next();
            let wake = match (keepalive_at, limit) {
                (Some(keepalive_at), Some((at, _))) => Some(keepalive_at.min(at)),
                (keepalive_at, limit) => keepalive_at.or(limit.map(|(at, _)| at)),
            };
            tokio::select! {
                biased;
                piece = self.pieces.recv() => {
                    let now = Instant::now();
                    self.quiet_since = now;
                    match piece {
                        Some(Piece::Bytes(bytes)) => self.bytes(&bytes, now),
                        Some(Piece::Broke(reason)) => self.broke(&reason),
                        Some(Piece::End) | None => self.end(),
                    }
                }
                () = sleep_until(wake) => {
                    let now = Instant::now();
                    match limit {
                        Some((at, expired)) if at <= now => self.time_out(expired),
                        // Silence: a comment, only between events (S-8.1).
                        _ => {
                            if self.at_boundary && self.splitter.is_empty() {
                                self.send(Bytes::from_static(KEEP_ALIVE));
                            }
                            self.quiet_since = now;
                        }
                    }
                }
            }
        }
    }

    /// Takes `bytes` from the model server, come at `now`.
    fn bytes(&mut self, bytes: &[u8], now: Instant) {
        if bytes.is_empty() {
            return;
        }
        self.clock.piece(now);
        if let Some(translation) = self.translation.as_mut() {
            let (any, sent) = translation.push(bytes);
            let over = translation.finished();
            if any {
                self.clock.first_word(now);
            }
            self.send_all(sent);
            if over {
                self.ended_well = true;
                self.finished = true;
                self.pieces.close();
            }
            return;
        }
        for event in self.splitter.push(bytes) {
            self.event(event, now);
            if self.finished {
                break;
            }
        }
    }

    /// Queues each of `texts` to be sent.
    fn send_all(&mut self, texts: Vec<String>) {
        for text in texts {
            self.send(Bytes::from(text));
        }
    }

    /// Queues `bytes` to be sent.
    fn send(&mut self, bytes: Bytes) {
        if !bytes.is_empty() {
            self.at_boundary = bytes.ends_with(b"\n\n") || bytes.ends_with(b"\r\n\r\n");
            self.out.push_back(bytes);
        }
    }

    /// Passes on one event from the model server, come at `now`, changed
    /// as the route's shape says; an ending event of the route's own counts
    /// as `data: [DONE]` does (the conductor's ruling on S-8.7).
    fn event(&mut self, event: Vec<u8>, now: Instant) {
        let data = data(&event);
        self.clock.event(&event, now);
        match data.as_deref() {
            Some("[DONE]") => {
                self.ended_well = true;
                self.send(Bytes::from(event));
            }
            Some(data) => {
                if let Some(replaced) = self.shape.error_event(&event, data) {
                    self.send(Bytes::from(replaced));
                    self.ended_well = true;
                    self.finished = true;
                    return;
                }
                self.ended_well |= self.shape.ends(&event);
                if let Some(event) = self.shape.event(event) {
                    self.send(Bytes::from(event));
                }
            }
            None => self.send(Bytes::from(event)),
        }
    }

    /// The model server's body broke: the Gateway's error event (S-8.7),
    /// unless `data: [DONE]` or an error event was already passed on. An
    /// unfinished event was never passed on and is dropped.
    fn broke(&mut self, reason: &str) {
        self.splitter = Splitter::default();
        if !self.ended_well {
            self.transport_error(reason);
        }
        self.finished = true;
    }

    /// The model server's body ended: what is left is passed on, then the
    /// Gateway's error event when it ended without `data: [DONE]` (S-8.7).
    fn end(&mut self) {
        if let Some(translation) = self.translation.as_mut() {
            // A translated stream's ending is the translation's (S-16.17).
            let sent = translation.end();
            self.send_all(sent);
            self.ended_well = true;
            self.finished = true;
            return;
        }
        let rest = self.splitter.take();
        if !rest.is_empty() {
            self.event(rest, Instant::now());
        }
        if !self.ended_well {
            self.transport_error("its reply ended without data: [DONE]");
        }
        self.finished = true;
    }

    /// A limit ran out: the model server's reply is dropped, and the
    /// Gateway's error event is sent (S-8.5 to S-8.7), unless `data: [DONE]`
    /// or an error event was already passed on. An unfinished event was
    /// never passed on and is dropped.
    fn time_out(&mut self, expired: Expired) {
        self.pieces.close();
        self.splitter = Splitter::default();
        if !self.ended_well {
            let (message, code) = self.clock.message(expired);
            self.error_event(&message, code);
        }
        self.finished = true;
    }

    /// Queues the `upstream_transport` error event (S-8.7).
    fn transport_error(&mut self, detail: &str) {
        let message = format!("could not reach {}: {detail}", self.model);
        self.error_event(&message, "upstream_transport");
    }

    /// Queues the Gateway's error event with `message` and `code` (S-8.7),
    /// after a blank line when the last bytes did not end an event.
    fn error_event(&mut self, message: &str, code: &str) {
        if !self.at_boundary {
            let last_newline = self.out.back().is_some_and(|bytes| bytes.ends_with(b"\n"));
            self.send(Bytes::from_static(if last_newline {
                b"\n"
            } else {
                b"\n\n"
            }));
        }
        let event = self.shape.own_error(message, code);
        self.send(Bytes::from(event));
    }
}

use crate::chat::upstream::Fetched;
use crate::chat::upstream::Pending;
/// Where an early stream is (S-8.2).
#[derive(Debug)]
enum Early {
    /// Just started: a keep-alive goes out at once, with the headers.
    Start(Pending, Clock, String),
    /// Waiting for the model server's reply or error.
    Waiting(Pending, Clock, String),
    /// Relaying its event stream.
    Events(Events),
    /// Relaying a reply that is not a stream, as its bytes.
    Plain(Plain),
    /// Sending what is left.
    Ending(VecDeque<Bytes>),
}

/// The body of an early stream (S-8.2) on the route `shape` names, `model`
/// naming what is reached (`llama-server for model <name>`, or the
/// provider): a keep-alive at once and after each keep-alive interval
/// while `pending` is on its way; then the reply's stream, relayed as
/// `super::events` relays it, or a reply that is not a stream as its
/// bytes, within `clock`'s limits; or the error (a late first word's 504
/// included, S-8.5) as the route's one error event ([`Shape::early_error`]).
pub(in crate::chat) fn early(pending: Pending, clock: Clock, model: &str, shape: Shape) -> Body {
    let state = Early::Start(pending, clock, model.to_owned());
    let stream = futures_util::stream::unfold(Some(state), move |state| async move {
        let mut state = state?;
        loop {
            state = match state {
                Early::Start(pending, clock, model) => {
                    let next = Early::Waiting(pending, clock, model);
                    return Some((Ok(Bytes::from_static(KEEP_ALIVE)), Some(next)));
                }
                Early::Waiting(mut pending, clock, model) => {
                    match pending.wait(clock.keepalive()).await {
                        None => {
                            let next = Early::Waiting(pending, clock, model);
                            return Some((Ok(Bytes::from_static(KEEP_ALIVE)), Some(next)));
                        }
                        Some(Ok(Fetched::Passed { reply, streamed })) => {
                            let shape = shape.for_status(reply.status().as_u16());
                            if streamed {
                                Early::Events(Events::new(read(reply), clock, &model, shape))
                            } else {
                                Early::Plain(Plain::new(read(reply), clock, shape))
                            }
                        }
                        Some(Ok(Fetched::Translated { reply, translation })) => Early::Events(
                            Events::new(read(reply), clock, &model, shape).translating(translation),
                        ),
                        Some(Ok(Fetched::Whole(bytes))) => Early::Ending(VecDeque::from([bytes])),
                        Some(Err(error)) => {
                            Early::Ending(VecDeque::from(shape.early_error(&error)))
                        }
                    }
                }
                Early::Events(mut events) => {
                    let bytes = events.next().await?;
                    return Some((Ok(bytes), Some(Early::Events(events))));
                }
                Early::Plain(mut plain) => {
                    return match plain.next().await? {
                        Ok(bytes) => Some((Ok(bytes), Some(Early::Plain(plain)))),
                        Err(error) => Some((Err(error), None)),
                    };
                }
                Early::Ending(mut left) => {
                    let bytes = left.pop_front()?;
                    return Some((Ok(bytes), Some(Early::Ending(left))));
                }
            };
        }
    });
    Body::from_stream(stream)
}

use serde_json::Map;
use serde_json::Value;
/// `event` with its data `data` in the contract's shape, when it is the
/// model server's error event (S-8.8); `None` otherwise. Its other lines
/// keep their places, and its data becomes one line.
pub(crate) fn error_event(event: &[u8], data: &str) -> Option<Vec<u8>> {
    let Ok(Value::Object(mut object)) = serde_json::from_str::<Value>(data) else {
        return None;
    };
    let error = object.get_mut("error")?;
    *error = contract_error(error);
    let mut out = String::new();
    let mut placed = false;
    for line in String::from_utf8_lossy(event).lines() {
        if line.is_empty() {
            continue;
        }
        if line.starts_with("data:") {
            if !placed {
                out.push_str("data: ");
                out.push_str(&Value::Object(object.clone()).to_string());
                out.push('\n');
                placed = true;
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push('\n');
    Some(out.into_bytes())
}

/// The model server's error object `error` in the contract's shape
/// (S-8.8): its own message, `type` and `code` by S-4.18's rule read from
/// its numeric `code` (else its `type`), its other fields kept.
pub(crate) fn contract_error(error: &Value) -> Value {
    let mut object = match error {
        Value::Object(object) => object.clone(),
        other => {
            let mut object = Map::new();
            object.insert("message".to_owned(), other.clone());
            object
        }
    };
    let numeric = object.get("code").and_then(Value::as_u64);
    let named = object.get("type").and_then(Value::as_str);
    let (kind, code) = match (numeric, named) {
        (Some(429), _) => ("rate_limit_error", "upstream_rate_limited"),
        (Some(401 | 403), _) => ("authentication_error", "upstream_client_error"),
        (Some(400..=499), _)
        | (None, Some("invalid_request_error" | "exceed_context_size_error")) => {
            ("invalid_request_error", "upstream_client_error")
        }
        _ => ("server_error", "upstream_error"),
    };
    let message = match object.get("message") {
        Some(Value::String(message)) => message.clone(),
        Some(other) => other.to_string(),
        None => error.to_string(),
    };
    object.insert("message".to_owned(), Value::String(message));
    object.insert("type".to_owned(), Value::String(kind.to_owned()));
    object.insert("code".to_owned(), Value::String(code.to_owned()));
    Value::Object(object)
}

use crate::http::error::ApiError;
use serde_json::json;
/// The route whose reply is relayed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::chat) enum Shape {
    /// Chat completions, and old-style completions passed on as they come
    /// (an online model's, S-16.7).
    Chat,
    /// A local model's old-style completions (S-4.4): `usage` when the
    /// request asked for it with `stream_options.include_usage`.
    Completions {
        /// Whether the stream keeps its usage.
        usage: bool,
    },
    /// OpenAI Responses (S-4.9).
    Responses,
    /// Anthropic Messages (S-4.6): errors as `event: error` (S-4.8).
    Messages,
}

/// The Responses events that end its stream (the conductor's ruling on
/// S-8.7 for 19.12).
const RESPONSES_ENDINGS: [&str; 3] = [
    "response.completed",
    "response.incomplete",
    "response.failed",
];

/// The Anthropic event that ends its stream (the conductor's ruling for
/// 19.13).
const MESSAGES_ENDING: &str = "message_stop";

/// An id the model server writes, and the old-style id it becomes (S-4.4).
const CHAT_IDS: [&[u8]; 2] = [b"\"id\":\"chatcmpl-", b"\"id\": \"chatcmpl-"];
const OLD_ID: &[u8] = b"\"id\":\"cmpl-";

impl Shape {
    /// An early stream's one error event for `error` (S-8.2), each piece
    /// with its blank line.
    pub(in crate::chat) fn early_error(self, error: &ApiError) -> Vec<Bytes> {
        let object = error.object();
        match self {
            Self::Chat | Self::Completions { .. } => {
                let event = json!({"error": object});
                vec![
                    Bytes::from(format!("data: {event}\n\n")),
                    Bytes::from_static(b"data: [DONE]\n\n"),
                ]
            }
            Self::Messages => vec![crate::chat::messages::early_event(error)],
            Self::Responses => {
                let code = match object.get("code") {
                    Some(code) if !code.is_null() => code.clone(),
                    _ => object.get("type").cloned().unwrap_or(Value::Null),
                };
                let message = object.get("message").cloned().unwrap_or(Value::Null);
                let event = json!({
                    "type": "response.failed",
                    "response": {"status": "failed", "error": {"code": code, "message": message}},
                });
                vec![Bytes::from(format!(
                    "event: response.failed\ndata: {event}\n\n"
                ))]
            }
        }
    }

    /// Whether `event` ends the stream well, as `data: [DONE]` does.
    pub(in crate::chat) fn ends(self, event: &[u8]) -> bool {
        let endings: &[&str] = match self {
            Self::Responses => &RESPONSES_ENDINGS,
            Self::Messages => &[MESSAGES_ENDING],
            Self::Chat | Self::Completions { .. } => return false,
        };
        let text = String::from_utf8_lossy(event);
        let named = text.lines().find_map(|line| line.strip_prefix("event:"));
        if named.is_some_and(|name| endings.contains(&name.trim())) {
            return true;
        }
        data(event)
            .and_then(|data| serde_json::from_str::<Value>(&data).ok())
            .and_then(|value| value.get("type")?.as_str().map(str::to_owned))
            .is_some_and(|kind| endings.contains(&kind.as_str()))
    }

    /// `event` (its data `data`) as sent on when it is an error event:
    /// in the contract's shape (S-8.8), or on `/v1/messages` Anthropic's
    /// (S-4.8); `None` for any other event.
    pub(in crate::chat) fn error_event(self, event: &[u8], data: &str) -> Option<Vec<u8>> {
        match self {
            Self::Messages => crate::chat::messages::stream_event(event, data),
            _ => self::error_event(event, data),
        }
    }

    /// The Gateway's own error event with `message` and `code` (S-8.7), in
    /// the route's shape, with its blank line.
    pub(in crate::chat) fn own_error(self, message: &str, code: &str) -> String {
        if self == Self::Messages {
            return crate::chat::messages::own_event(message);
        }
        let error = json!({"error": {
            "message": message,
            "type": "server_error",
            "code": code,
        }});
        format!(
            "data: {error}

"
        )
    }

    /// `event` as sent on; `None` drops it (S-4.4).
    pub(in crate::chat) fn event(self, event: Vec<u8>) -> Option<Vec<u8>> {
        let Self::Completions { usage } = self else {
            return Some(event);
        };
        let event = if usage { event } else { without_usage(&event)? };
        Some(old_ids(&event))
    }

    /// The shape for a 2xx reply with `status`: old-style completions are
    /// changed only in a 200 reply (S-4.4); any other passes as it came.
    pub(in crate::chat) fn for_status(self, status: u16) -> Self {
        match self {
            Self::Completions { .. } if status != 200 => Self::Chat,
            other => other,
        }
    }

    /// Whether a plain reply's body is changed (so its length is not kept).
    pub(in crate::chat) fn changes_plain(self) -> bool {
        matches!(self, Self::Completions { .. })
    }
}

/// `event` with `usage` removed from each `data:` line holding a JSON
/// object with a `usage` that is not `null`; `None` when such a line's
/// `choices` is an empty list (S-4.4).
fn without_usage(event: &[u8]) -> Option<Vec<u8>> {
    let text = String::from_utf8_lossy(event);
    let mut changed = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix("\r\n") {
            Some(body) => (body, "\r\n"),
            None => line
                .strip_suffix('\n')
                .map_or((line, ""), |body| (body, "\n")),
        };
        let Some(value) = body.strip_prefix("data:") else {
            out.push_str(line);
            continue;
        };
        let value = value.strip_prefix(' ').unwrap_or(value);
        match serde_json::from_str::<Value>(value) {
            Ok(Value::Object(mut object))
                if object.get("usage").is_some_and(|usage| !usage.is_null()) =>
            {
                if object
                    .get("choices")
                    .and_then(Value::as_array)
                    .is_some_and(Vec::is_empty)
                {
                    return None;
                }
                object.shift_remove("usage");
                out.push_str("data: ");
                out.push_str(&Value::Object(object).to_string());
                out.push_str(end);
                changed = true;
            }
            _ => out.push_str(line),
        }
    }
    Some(if changed {
        out.into_bytes()
    } else {
        event.to_vec()
    })
}

/// `bytes` with every chat id written as an old-style one (S-4.4).
pub(in crate::chat) fn old_ids(bytes: &[u8]) -> Vec<u8> {
    let mut ids = Ids::default();
    let mut out = ids.push(bytes);
    out.extend(ids.end());
    out
}

/// Writes chat ids as old-style ones in a plain body that comes in pieces,
/// holding back the end of a piece that may begin one (S-4.4).
#[derive(Debug, Default)]
pub(in crate::chat) struct Ids {
    held: Vec<u8>,
}

impl Ids {
    /// Takes `bytes`: what can be sent now.
    pub(in crate::chat) fn push(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.held.extend_from_slice(bytes);
        let mut out = Vec::with_capacity(self.held.len());
        let mut at = 0;
        while at < self.held.len() {
            let rest = &self.held[at..];
            if let Some(id) = CHAT_IDS.iter().find(|id| rest.starts_with(id)) {
                out.extend_from_slice(OLD_ID);
                at += id.len();
            } else if CHAT_IDS.iter().any(|id| id.starts_with(rest)) {
                break;
            } else {
                out.push(rest[0]);
                at += 1;
            }
        }
        self.held.drain(..at);
        out
    }

    /// The body ended: what was held back.
    pub(in crate::chat) fn end(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
#[path = "stream-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "stream-limits-tests.rs"]
mod limits_tests;

#[cfg(test)]
#[path = "stream-translate-tests.rs"]
mod translate_tests;

#[cfg(test)]
#[path = "stream-shape-tests.rs"]
mod shape_tests;
