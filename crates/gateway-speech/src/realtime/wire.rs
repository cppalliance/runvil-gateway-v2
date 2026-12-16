//! The live connection's events, ported from
//! Vinnie's `stt/api/src/realtime/wire*`: reading a client event
//! (`client`), the words both directions share and the `error` event
//! (`vocabulary`), the session's settings and the server events
//! (`server`, `server_events`). A client event is read whole before
//! anything changes, so a refused one changes nothing.
//!
//! Left out from the old code: reading server events back (only its tests
//! did), the `error` server event as a type (errors go out through
//! `ClientError`) and reading an update twice (the session applies the
//! `SessionPatch` it was read into).

use serde_json::Map;
use serde_json::Value;

/// Reads the client event `text`, or the refusal it gets.
pub(crate) fn parse(text: &str) -> Result<ClientEvent, ClientError> {
    let not_json = || {
        ClientError::new(
            "invalid_json",
            "The client event is not valid JSON",
            None,
            Correlation::Omitted,
        )
    };
    let value: Value = serde_json::from_str(text).map_err(|_| not_json())?;
    let object = value.as_object().ok_or_else(not_json)?;
    let correlation = correlation(object)?;
    match required_string(object, "type", "type", &correlation)? {
        "session.update" => parse_update(object, &correlation),
        "input_audio_buffer.append" => parse_append(object, &correlation),
        "input_audio_buffer.commit" => parse_empty(object, &correlation, true),
        "input_audio_buffer.clear" => parse_empty(object, &correlation, false),
        unsupported => Err(ClientError::new(
            "unsupported_event_type",
            format!("Unsupported client event type {unsupported}"),
            Some("type"),
            correlation,
        )),
    }
}

fn correlation(object: &Map<String, Value>) -> Result<Correlation, ClientError> {
    match object.get("event_id") {
        None => Ok(Correlation::Omitted),
        Some(Value::String(id)) if !id.is_empty() => Ok(Correlation::Client(id.clone())),
        Some(_) => Err(ClientError::new(
            "invalid_event_id",
            "event_id must be a string",
            Some("event_id"),
            Correlation::Null,
        )),
    }
}

fn client_id(correlation: &Correlation) -> Option<String> {
    match correlation {
        Correlation::Client(id) => Some(id.clone()),
        Correlation::Omitted | Correlation::Null => None,
    }
}

fn required_string<'a>(
    object: &'a Map<String, Value>,
    field: &str,
    path: &str,
    correlation: &Correlation,
) -> Result<&'a str, ClientError> {
    match object.get(field) {
        Some(Value::String(value)) => Ok(value),
        Some(_) => Err(ClientError::new(
            "invalid_field",
            format!("{path} must be a string"),
            Some(path),
            correlation.clone(),
        )),
        None => Err(ClientError::new(
            "missing_required_field",
            format!("Missing required field {path}"),
            Some(path),
            correlation.clone(),
        )),
    }
}

/// Refuses the first field of `object` not in `allowed`, its path
/// starting with `prefix`.
fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    prefix: &str,
    correlation: &Correlation,
) -> Result<(), ClientError> {
    match object
        .keys()
        .find(|field| !allowed.contains(&field.as_str()))
    {
        Some(field) => {
            let path = format!("{prefix}{field}");
            Err(ClientError::new(
                "unknown_field",
                format!("Unknown field {path}"),
                Some(&path),
                correlation.clone(),
            ))
        }
        None => Ok(()),
    }
}

fn object_at<'a>(
    value: &'a Value,
    path: &str,
    correlation: &Correlation,
) -> Result<&'a Map<String, Value>, ClientError> {
    value.as_object().ok_or_else(|| {
        ClientError::new(
            "invalid_field",
            format!("{path} must be an object"),
            Some(path),
            correlation.clone(),
        )
    })
}

fn parse_append(
    object: &Map<String, Value>,
    correlation: &Correlation,
) -> Result<ClientEvent, ClientError> {
    reject_unknown(object, &["type", "audio", "event_id"], "", correlation)?;
    let audio = required_string(object, "audio", "audio", correlation)?.to_owned();
    Ok(ClientEvent::Append {
        event_id: client_id(correlation),
        audio,
    })
}

fn parse_empty(
    object: &Map<String, Value>,
    correlation: &Correlation,
    commit: bool,
) -> Result<ClientEvent, ClientError> {
    reject_unknown(object, &["type", "event_id"], "", correlation)?;
    let event_id = client_id(correlation);
    Ok(if commit {
        ClientEvent::Commit { event_id }
    } else {
        ClientEvent::Clear { event_id }
    })
}

fn parse_update(
    object: &Map<String, Value>,
    correlation: &Correlation,
) -> Result<ClientEvent, ClientError> {
    reject_unknown(object, &["type", "session", "event_id"], "", correlation)?;
    let session = object.get("session").ok_or_else(|| {
        ClientError::new(
            "missing_required_field",
            "Missing required field session",
            Some("session"),
            correlation.clone(),
        )
    })?;
    let session = object_at(session, "session", correlation)?;
    reject_unknown(
        session,
        &["type", "audio", "include"],
        "session.",
        correlation,
    )?;
    if required_string(session, "type", "session.type", correlation)? != SESSION_TYPE {
        return Err(ClientError::new(
            "unsupported_session_type",
            "Only transcription sessions are supported",
            Some("session.type"),
            correlation.clone(),
        ));
    }
    let prompt = match session.get("audio") {
        Some(audio) => parse_audio(audio, correlation)?,
        None => None,
    };
    let hypothesis = session
        .get("include")
        .map(|include| parse_include(include, correlation))
        .transpose()?;
    Ok(ClientEvent::SessionUpdate {
        event_id: client_id(correlation),
        patch: SessionPatch { prompt, hypothesis },
    })
}

/// `session.audio`: only `null` noise reduction and turn detection, 24 kHz
/// PCM; gives the prompt when one is set.
fn parse_audio(value: &Value, correlation: &Correlation) -> Result<Option<String>, ClientError> {
    let audio = object_at(value, "session.audio", correlation)?;
    reject_unknown(audio, &["input"], "session.audio.", correlation)?;
    let Some(input) = audio.get("input") else {
        return Ok(None);
    };
    let input = object_at(input, "session.audio.input", correlation)?;
    reject_unknown(
        input,
        &[
            "format",
            "noise_reduction",
            "transcription",
            "turn_detection",
        ],
        "session.audio.input.",
        correlation,
    )?;
    for (field, code, message) in [
        (
            "noise_reduction",
            "unsupported_noise_reduction",
            "Only null noise reduction is supported",
        ),
        (
            "turn_detection",
            "unsupported_turn_detection",
            "Only null turn detection is supported",
        ),
    ] {
        if input.get(field).is_some_and(|value| !value.is_null()) {
            let path = format!("session.audio.input.{field}");
            return Err(ClientError::new(
                code,
                message,
                Some(&path),
                correlation.clone(),
            ));
        }
    }
    if let Some(format) = input.get("format") {
        parse_format(format, correlation)?;
    }
    input
        .get("transcription")
        .map(|transcription| parse_transcription(transcription, correlation))
        .transpose()
        .map(Option::flatten)
}

fn parse_format(value: &Value, correlation: &Correlation) -> Result<(), ClientError> {
    let format = object_at(value, "session.audio.input.format", correlation)?;
    reject_unknown(
        format,
        &["type", "rate"],
        "session.audio.input.format.",
        correlation,
    )?;
    let refused = |message: &str, field: &str| {
        Err(ClientError::new(
            "unsupported_audio_format",
            message,
            Some(&format!("session.audio.input.format.{field}")),
            correlation.clone(),
        ))
    };
    if format
        .get("type")
        .is_some_and(|kind| kind.as_str() != Some(AUDIO_TYPE))
    {
        return refused("Only audio/pcm is supported", "type");
    }
    if format
        .get("rate")
        .is_some_and(|rate| rate.as_u64() != Some(u64::from(AUDIO_RATE)))
    {
        return refused("Only 24 kHz PCM audio is supported", "rate");
    }
    Ok(())
}

fn parse_transcription(
    value: &Value,
    correlation: &Correlation,
) -> Result<Option<String>, ClientError> {
    let transcription = object_at(value, "session.audio.input.transcription", correlation)?;
    let refused = |code: &'static str, message: &str, field: &str| {
        ClientError::new(
            code,
            message,
            Some(&format!("session.audio.input.transcription.{field}")),
            correlation.clone(),
        )
    };
    for (field, code, message) in [
        (
            "language",
            "unsupported_language",
            "A transcription language is not supported",
        ),
        (
            "logprobs",
            "unsupported_logprobs",
            "Transcription logprobs are not supported",
        ),
        (
            "keywords",
            "unsupported_keywords",
            "Transcription keywords are not supported",
        ),
        (
            "delay_ms",
            "unsupported_delay",
            "Transcription delay is not supported",
        ),
    ] {
        if transcription.contains_key(field) {
            return Err(refused(code, message, field));
        }
    }
    reject_unknown(
        transcription,
        &["model", "prompt"],
        "session.audio.input.transcription.",
        correlation,
    )?;
    if transcription
        .get("model")
        .is_some_and(|model| model.as_str() != Some(MODEL))
    {
        return Err(refused(
            "unsupported_model",
            "Only realtime-transcribe is supported",
            "model",
        ));
    }
    match transcription.get("prompt") {
        None => Ok(None),
        Some(Value::String(prompt)) => Ok(Some(prompt.clone())),
        Some(_) => Err(refused(
            "invalid_prompt",
            "Transcription prompt must be a string",
            "prompt",
        )),
    }
}

/// `session.include`: `[]` turns the hypothesis event off, the hypothesis
/// value alone turns it on.
fn parse_include(value: &Value, correlation: &Correlation) -> Result<bool, ClientError> {
    let refused = |code: &'static str, message: String| {
        ClientError::new(code, message, Some("session.include"), correlation.clone())
    };
    let values = value.as_array().ok_or_else(|| {
        refused(
            "invalid_include",
            "session.include must be an array".to_owned(),
        )
    })?;
    let tokens = values.iter().map(Value::as_str).collect::<Vec<_>>();
    let message = match tokens.as_slice() {
        [] => return Ok(false),
        [Some(HYPOTHESIS_INCLUDE)] => return Ok(true),
        _ => match tokens
            .iter()
            .find(|token| **token != Some(HYPOTHESIS_INCLUDE))
        {
            Some(token) => format!(
                "Unsupported include value {}",
                token.unwrap_or("<non-string>")
            ),
            None => "session.include repeats an include value".to_owned(),
        },
    };
    Err(refused("unsupported_include", message))
}

use serde::Serialize;

/// A session's settings in effect, as `session.created` and
/// `session.updated` carry them.
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
pub(crate) struct EffectiveSession {
    id: String,
    object: &'static str,
    r#type: &'static str,
    audio: EffectiveAudio,
    include: Vec<&'static str>,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
struct EffectiveAudio {
    input: EffectiveInput,
}

/// `noise_reduction` and `turn_detection` are always `null` (`()`).
#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
struct EffectiveInput {
    format: AudioFormat,
    noise_reduction: (),
    transcription: EffectiveTranscription,
    turn_detection: (),
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
struct AudioFormat {
    r#type: &'static str,
    rate: u32,
}

#[derive(Debug, Clone, Eq, PartialEq, Serialize)]
struct EffectiveTranscription {
    model: &'static str,
    prompt: String,
}

impl EffectiveSession {
    /// A new session `id`: no prompt, no hypothesis event.
    pub(crate) fn new(id: String) -> Self {
        Self {
            id,
            object: SESSION_OBJECT,
            r#type: SESSION_TYPE,
            audio: EffectiveAudio {
                input: EffectiveInput {
                    format: AudioFormat {
                        r#type: AUDIO_TYPE,
                        rate: AUDIO_RATE,
                    },
                    noise_reduction: (),
                    transcription: EffectiveTranscription {
                        model: MODEL,
                        prompt: String::new(),
                    },
                    turn_detection: (),
                },
            },
            include: Vec::new(),
        }
    }

    /// Applies a `session.update` that was read whole.
    pub(crate) fn apply(&mut self, patch: SessionPatch) {
        if let Some(prompt) = patch.prompt {
            self.audio.input.transcription.prompt = prompt;
        }
        if let Some(hypothesis) = patch.hypothesis {
            self.include = if hypothesis {
                vec![HYPOTHESIS_INCLUDE]
            } else {
                Vec::new()
            };
        }
    }

    /// The transcription prompt.
    pub(crate) fn prompt(&self) -> &str {
        &self.audio.input.transcription.prompt
    }

    /// Whether the session asked for the hypothesis event.
    pub(crate) fn hypothesis(&self) -> bool {
        !self.include.is_empty()
    }
}

/// A server event; `content_index` is always 0.
#[derive(Debug, Serialize)]
#[serde(tag = "type")]
pub(crate) enum ServerEvent {
    #[serde(rename = "session.created")]
    SessionCreated {
        event_id: String,
        session: EffectiveSession,
    },
    #[serde(rename = "session.updated")]
    SessionUpdated {
        event_id: String,
        session: EffectiveSession,
    },
    #[serde(rename = "input_audio_buffer.committed")]
    InputCommitted {
        event_id: String,
        item_id: String,
        previous_item_id: Option<String>,
    },
    #[serde(rename = "input_audio_buffer.cleared")]
    InputCleared { event_id: String },
    #[serde(rename = "conversation.item.created")]
    ItemCreated {
        event_id: String,
        previous_item_id: Option<String>,
        item: ConversationItem,
    },
    #[serde(rename = "conversation.item.input_audio_transcription.delta")]
    TranscriptionDelta {
        event_id: String,
        item_id: String,
        content_index: u8,
        delta: String,
    },
    #[serde(rename = "conversation.item.input_audio_transcription.completed")]
    TranscriptionCompleted {
        event_id: String,
        item_id: String,
        content_index: u8,
        transcript: String,
        usage: DurationUsage,
    },
    #[serde(rename = "conversation.item.input_audio_transcription.failed")]
    TranscriptionFailed {
        event_id: String,
        item_id: String,
        content_index: u8,
        error: ItemError,
    },
    #[serde(rename = "conversation.item.input_audio_transcription.hypothesis")]
    TranscriptionHypothesis {
        event_id: String,
        item_id: String,
        content_index: u8,
        revision: u64,
        transcript: String,
        finalized: String,
        agreed: String,
        tentative: String,
        audio_start_ms: u64,
        audio_end_ms: u64,
    },
}

/// The item a commit creates: a user message of one audio part whose
/// transcript is `null`.
#[derive(Debug, Serialize)]
pub(crate) struct ConversationItem {
    pub(crate) id: String,
    pub(crate) r#type: &'static str,
    pub(crate) status: &'static str,
    pub(crate) role: &'static str,
    pub(crate) content: [InputAudioContent; 1],
}

#[derive(Debug, Serialize)]
pub(crate) struct InputAudioContent {
    pub(crate) r#type: &'static str,
    pub(crate) transcript: (),
}

#[derive(Debug, Serialize)]
pub(crate) struct DurationUsage {
    pub(crate) r#type: &'static str,
    pub(crate) seconds: f64,
}

/// The `error` of a `failed` event: never an `event_id`; `param` may be
/// `null`.
#[derive(Debug, Serialize)]
pub(crate) struct ItemError {
    pub(crate) r#type: &'static str,
    pub(crate) code: &'static str,
    pub(crate) message: &'static str,
    pub(crate) param: Option<&'static str>,
}

use crate::take::InterimSnapshot;
impl ServerEvent {
    pub(crate) fn session_created(event_id: String, session: EffectiveSession) -> Self {
        Self::SessionCreated { event_id, session }
    }

    pub(crate) fn session_updated(event_id: String, session: EffectiveSession) -> Self {
        Self::SessionUpdated { event_id, session }
    }

    pub(crate) fn input_cleared(event_id: String) -> Self {
        Self::InputCleared { event_id }
    }

    /// `input_audio_buffer.committed` and `conversation.item.created` for
    /// the new item `item_id`.
    pub(crate) fn committed(
        committed_event_id: String,
        created_event_id: String,
        item_id: String,
        previous_item_id: Option<String>,
    ) -> [Self; 2] {
        [
            Self::InputCommitted {
                event_id: committed_event_id,
                item_id: item_id.clone(),
                previous_item_id: previous_item_id.clone(),
            },
            Self::ItemCreated {
                event_id: created_event_id,
                previous_item_id,
                item: ConversationItem {
                    id: item_id,
                    r#type: "message",
                    status: "completed",
                    role: "user",
                    content: [InputAudioContent {
                        r#type: "input_audio",
                        transcript: (),
                    }],
                },
            },
        ]
    }

    pub(crate) fn transcription_delta(event_id: String, item_id: String, delta: String) -> Self {
        Self::TranscriptionDelta {
            event_id,
            item_id,
            content_index: 0,
            delta,
        }
    }

    /// The hypothesis event (sent only when the session asked for it,
    /// S-23.1); its audio span is `[audio_start_ms, audio_end_ms)`.
    pub(crate) fn hypothesis(
        event_id: String,
        item_id: String,
        revision: u64,
        snapshot: InterimSnapshot,
        audio_start_ms: u64,
        audio_end_ms: u64,
    ) -> Self {
        let (transcript, finalized, agreed, tentative) = snapshot.into_parts();
        Self::TranscriptionHypothesis {
            event_id,
            item_id,
            content_index: 0,
            revision,
            transcript,
            finalized,
            agreed,
            tentative,
            audio_start_ms,
            audio_end_ms,
        }
    }

    /// An item's finished text, for `seconds` of its audio.
    pub(crate) fn transcription_completed(
        event_id: String,
        item_id: String,
        transcript: String,
        seconds: f64,
    ) -> Self {
        Self::TranscriptionCompleted {
            event_id,
            item_id,
            content_index: 0,
            transcript,
            usage: DurationUsage {
                r#type: "duration",
                seconds,
            },
        }
    }

    /// An item whose transcription failed.
    pub(crate) fn transcription_failed(event_id: String, item_id: String) -> Self {
        Self::failed(
            event_id,
            item_id,
            "transcription_failed",
            "Authoritative transcription failed",
            Some("audio"),
        )
    }

    /// An item whose accurate pass over a finished stretch failed before
    /// the commit.
    pub(crate) fn precommit_failed(event_id: String, item_id: String) -> Self {
        Self::failed(
            event_id,
            item_id,
            "precommit_transcription_failed",
            "Accurate precommit transcription failed",
            None,
        )
    }

    fn failed(
        event_id: String,
        item_id: String,
        code: &'static str,
        message: &'static str,
        param: Option<&'static str>,
    ) -> Self {
        Self::TranscriptionFailed {
            event_id,
            item_id,
            content_index: 0,
            error: ItemError {
                r#type: "server_error",
                code,
                message,
                param,
            },
        }
    }
}

use serde_json::json;
pub(crate) const SESSION_OBJECT: &str = "realtime.transcription_session";
pub(crate) const SESSION_TYPE: &str = "transcription";
pub(crate) const AUDIO_TYPE: &str = "audio/pcm";
pub(crate) const AUDIO_RATE: u32 = 24_000;
pub(crate) const MODEL: &str = "realtime-transcribe";
/// The Runvil extension a session asks for to get the hypothesis event.
pub(crate) const HYPOTHESIS_INCLUDE: &str = "item.input_audio_transcription.hypothesis";

/// A client event as read, with its `event_id` when it gave one.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum ClientEvent {
    /// `session.update`.
    SessionUpdate {
        /// Optional caller correlation ID.
        event_id: Option<String>,
        /// Session configuration patch.
        patch: SessionConfig,
    },
    /// `input_audio_buffer.append`.
    Append {
        /// Optional caller correlation ID.
        event_id: Option<String>,
        /// Base64-encoded 24 kHz PCM16 audio payload.
        audio: String,
    },
    /// `input_audio_buffer.commit`.
    Commit {
        /// Optional caller correlation ID.
        event_id: Option<String>,
    },
    /// `input_audio_buffer.clear`.
    Clear {
        /// Optional caller correlation ID.
        event_id: Option<String>,
    },
}

/// What a `session.update` changes; `None` leaves that setting as it is.
#[derive(Debug, Clone, Default, Eq, PartialEq)]
pub(crate) struct SessionConfig {
    /// The transcription prompt.
    pub(crate) prompt: Option<String>,
    /// Whether the session asks for the hypothesis event.
    pub(crate) hypothesis: Option<bool>,
}

pub(crate) type SessionPatch = SessionConfig;

/// Serialized OpenAI Realtime server event (including `error` events) ready to
/// send over a WebSocket text frame; internal representation is sealed.
#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct OutgoingEvent(OutgoingInner);

#[derive(Debug, Serialize)]
#[serde(untagged)]
enum OutgoingInner {
    Typed(Box<ServerEvent>),
    Error(Value),
}

impl OutgoingEvent {
    pub(crate) fn from_typed(event: ServerEvent) -> Self {
        Self(OutgoingInner::Typed(Box::new(event)))
    }

    pub(crate) fn from_error(error: ClientError, event_id: &str) -> Self {
        Self(OutgoingInner::Error(error.into_server_event(event_id)))
    }
}

/// What a refusal says of the refused event's `event_id`.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) enum Correlation {
    /// The event gave none: the error has no `event_id`.
    Omitted,
    /// The event's `event_id` was not a (non-empty) string: `null`.
    Null,
    /// The event's own `event_id`.
    Client(String),
}

/// A refused client event, or a failure of the Gateway's own, as the
/// `error` event's `error` object.
#[derive(Debug, Clone, Eq, PartialEq)]
pub(crate) struct ClientError {
    kind: &'static str,
    code: &'static str,
    message: String,
    param: Option<String>,
    correlation: Correlation,
}

impl ClientError {
    pub(crate) fn new(
        code: &'static str,
        message: impl Into<String>,
        param: Option<&str>,
        correlation: Correlation,
    ) -> Self {
        Self {
            kind: "invalid_request_error",
            code,
            message: message.into(),
            param: param.map(str::to_owned),
            correlation,
        }
    }

    /// An `invalid_request_error` for the client event `client_event_id`.
    pub(crate) fn request(
        code: &'static str,
        message: impl Into<String>,
        param: Option<&str>,
        client_event_id: Option<String>,
    ) -> Self {
        Self::new(
            code,
            message,
            param,
            client_event_id.map_or(Correlation::Omitted, Correlation::Client),
        )
    }

    /// An `overload_error`.
    pub(crate) fn overload(
        code: &'static str,
        message: impl Into<String>,
        param: Option<&str>,
        client_event_id: Option<String>,
    ) -> Self {
        Self {
            kind: "overload_error",
            ..Self::request(code, message, param, client_event_id)
        }
    }

    /// S-23.10's failure of the Gateway's own not tied to one item, also
    /// sent when the Gateway ends a session: always the fixed text.
    pub(crate) fn internal(client_event_id: Option<String>) -> Self {
        Self {
            kind: "server_error",
            ..Self::request(
                "internal_error",
                "Transcription failed",
                None,
                client_event_id,
            )
        }
    }

    /// The `error` event, under the server event id `event_id`.
    pub(crate) fn into_server_event(self, event_id: &str) -> Value {
        let mut error = Map::new();
        error.insert("type".to_owned(), Value::from(self.kind));
        error.insert("code".to_owned(), Value::from(self.code));
        error.insert("message".to_owned(), Value::from(self.message));
        if let Some(param) = self.param {
            error.insert("param".to_owned(), Value::from(param));
        }
        match self.correlation {
            Correlation::Omitted => {}
            Correlation::Null => {
                error.insert("event_id".to_owned(), Value::Null);
            }
            Correlation::Client(id) => {
                error.insert("event_id".to_owned(), Value::from(id));
            }
        }
        json!({"event_id": event_id, "type": "error", "error": error})
    }
}

/// A session's ids for server events, the session and items, each kind
/// counted on its own from 1, so no two share one.
#[derive(Debug, Default)]
pub(crate) struct IdGenerator {
    events: u64,
    sessions: u64,
    items: u64,
}

impl IdGenerator {
    /// A new server event id.
    pub(crate) fn event(&mut self) -> String {
        next("evt", &mut self.events)
    }

    /// A new session id.
    pub(crate) fn session(&mut self) -> String {
        next("sess", &mut self.sessions)
    }

    /// A new item id.
    pub(crate) fn item(&mut self) -> String {
        next("item", &mut self.items)
    }
}

fn next(kind: &str, counter: &mut u64) -> String {
    *counter += 1;
    format!("{kind}_{counter}")
}

#[cfg(test)]
#[path = "wire/fixture-tests.rs"]
mod fixture;

#[cfg(test)]
#[path = "wire-client-tests.rs"]
mod client_tests;

#[cfg(test)]
#[path = "wire-server-tests.rs"]
mod server_tests;
