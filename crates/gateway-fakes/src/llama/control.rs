//! What a test tells the fake llama-server to do (its control file) and
//! what it records about each start.

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::args::Args;

/// A chat template that can think and use tools, as Qwen3's does: it names
/// `enable_thinking` and `tools`.
pub const THINKING_TEMPLATE: &str = "{%- if enable_thinking is defined and enable_thinking is false %}{{- '<think>\\n\\n</think>\\n\\n' }}{%- endif %}{%- for message in messages %}{{- message.content }}{%- endfor %}{%- for tool in tools or [] %}{{- tool.function.name }}{%- endfor %}";

/// A chat template that cannot think.
pub const PLAIN_TEMPLATE: &str =
    "{%- for message in messages %}{{- message.content }}{%- endfor %}";

/// What `--list-devices` prints unless the control file says otherwise:
/// one Vulkan card, in llama-server's layout.
pub const DEVICES: &str = "\
ggml_vulkan: Found 1 Vulkan devices:
ggml_vulkan: 0 = Fake Vulkan GPU (Fake Corporation) | uma: 0 | fp16: 1
Available devices:
  Vulkan0: Fake Vulkan GPU (8192 MiB, 7168 MiB free)
";

/// The control file (`control.json` in the state folder), read once at each
/// start of the program. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Control {
    /// How each serving start behaves in turn: the first start (counted in
    /// the state folder's `runs.jsonl`) uses the first entry, and so on; the
    /// last entry is used for every later start. Empty: [`Start::default`].
    pub starts: Vec<Start>,
    /// The text `--help` prints, in place of the built-in option list.
    pub help: Option<String>,
    /// The exit code of `--version` (0 when left out).
    pub version_exit_code: u8,
    /// The text `--list-devices` prints, in place of [`DEVICES`].
    pub devices: Option<String>,
    /// The exit code of `--list-devices` (0 when left out).
    pub list_devices_exit_code: u8,
    /// How long `--list-devices` waits before printing, in milliseconds (a
    /// slow or hung graphics driver).
    pub list_devices_delay_ms: u64,
    /// The environment variables each start records in
    /// [`RunRecord::env`]: only these, never the whole environment, which
    /// may hold keys.
    pub record_env: Vec<String>,
}

impl Control {
    /// How the serving start number `index` (from 0) behaves.
    #[must_use]
    pub fn start(&self, index: usize) -> Start {
        self.starts
            .get(index)
            .or(self.starts.last())
            .cloned()
            .unwrap_or_default()
    }

    /// A control file with one behaviour for every start.
    #[must_use]
    pub fn every_start(start: Start) -> Self {
        Self {
            starts: vec![start],
            ..Self::default()
        }
    }
}

/// How one start of the program behaves.
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is an independent switch a test sets on its own"
)]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Start {
    /// Exit with this code at once, before listening (after printing a
    /// line to standard error).
    pub crash_at_start: Option<u8>,
    /// Print this line to standard error and exit with code 1 at once,
    /// before listening: a model server refusing an option, such as
    /// `error: invalid argument: --frobnicate`.
    pub refuse_at_start: Option<String>,
    /// Exit at once with this full 32-bit code, before listening: on
    /// Windows a crash code such as `0xC0000005` (an access violation).
    pub crash_code: Option<u32>,
    /// Exit with `crash_code` (`0xC0000005` when unset) unless started with
    /// `--device none`: a graphics driver that crashes while the processor
    /// works.
    pub crash_unless_device_none: bool,
    /// Answer `/health` (and everything else) with 503 "Loading model" for
    /// this many milliseconds after starting.
    pub load_ms: u64,
    /// Never become ready: `/health` answers 503 for ever (a hang at start).
    pub never_ready: bool,
    /// Print nothing while loading (normally a progress line every 100 ms,
    /// which the Gateway counts as progress, S-1.11).
    pub quiet_load: bool,
    /// Stay loading (as with `load_ms`) until the test creates the file
    /// `release-load` in the state folder, then wait out `load_ms` if longer.
    pub load_until_released: bool,
    /// Once ready, exit with code [`super::CRASH_CODE`] after this many
    /// milliseconds (a model server that dies while ready, S-1.18).
    pub exit_after_ready_ms: Option<u64>,
    /// Answer `/props` with 500 (a model server whose details cannot be
    /// read).
    pub props_error: bool,
    /// The context size reported in `/props` when no `-c` was given; 0
    /// leaves `n_ctx` out of `/props` (a model whose context is unknown).
    pub context: u32,
    /// The chat template reported in `/props`.
    pub chat_template: String,
    /// How chat requests are answered.
    pub reply: Reply,
    /// Answer `POST /apply-template` with this error (a model server that
    /// cannot count a chat's tokens, S-4.5).
    pub count_error: Option<BackendError>,
    /// Answer every request on a path (such as `/tokenize` or
    /// `/v1/messages/count_tokens`) with its error, before anything else
    /// once ready (the model server's own errors on every route, S-4.18).
    pub errors: BTreeMap<String, BackendError>,
}

impl Default for Start {
    fn default() -> Self {
        Self {
            crash_at_start: None,
            refuse_at_start: None,
            crash_code: None,
            crash_unless_device_none: false,
            load_ms: 0,
            never_ready: false,
            quiet_load: false,
            load_until_released: false,
            exit_after_ready_ms: None,
            props_error: false,
            context: 4096,
            chat_template: THINKING_TEMPLATE.to_owned(),
            reply: Reply::default(),
            count_error: None,
            errors: BTreeMap::new(),
        }
    }
}

/// How `POST /v1/chat/completions` is answered.
///
/// A streamed reply is a list of events: a first chunk with the role, one
/// chunk per word of `reasoning` (as `reasoning_content`, only when the
/// request does not set `chat_template_kwargs.enable_thinking` to `false`),
/// one chunk per word of `content`, a last chunk with `finish_reason`, a
/// usage chunk when `stream_options.include_usage` is true, then
/// `data: [DONE]`. "After n chunks" counts these events.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Reply {
    /// The reply's text.
    pub content: String,
    /// The reply's reasoning, sent as `reasoning_content` before the text.
    pub reasoning: Option<String>,
    /// Tool calls sent after the text, each streamed as a first piece with
    /// its `id`, `type` and `function.name`, then its arguments in two
    /// pieces; the reply then finishes with `tool_calls`.
    pub tool_calls: Vec<ToolCallReply>,
    /// A pause, in milliseconds, before each streamed event after the first
    /// (with `lead_in`, the first chunk waits `lead_in_delay_ms` instead).
    pub chunk_delay_ms: u64,
    /// Hold the reply until the test creates the file `release` in the state
    /// folder. A plain (not streamed) reply is held before it is sent,
    /// whichever point is chosen, unless it is sent in pieces
    /// (`plain_piece_bytes`).
    pub hold: Option<Hold>,
    /// Crash (exit with code 3, breaking the connection) after sending this
    /// many events; a plain reply crashes before it is sent.
    pub crash_after_chunks: Option<usize>,
    /// Answer with this error instead of a reply, before anything is sent.
    pub error: Option<BackendError>,
    /// For a streamed reply: send this error event after this many events,
    /// then end the stream without `data: [DONE]`. Plain replies ignore it.
    pub stream_error: Option<StreamError>,
    /// For a plain reply: send its body in pieces of this many bytes, each
    /// after the first following `chunk_delay_ms`, with its whole length in
    /// `Content-Length`; `hold` `after_chunks` then holds it after that many
    /// pieces (0: after the headers) instead of before it is sent.
    pub plain_piece_bytes: Option<usize>,
    /// For a streamed reply: end the stream cleanly after the last chunk,
    /// with no `data: [DONE]` and no error event. Plain replies ignore it.
    pub end_without_done: bool,
    /// For a streamed reply: events sent before the first chunk, each as
    /// written (its lines without the blank line that ends it, such as
    /// `: processing` or `data: {"prompt_progress":...}`), each after a
    /// pause of `lead_in_delay_ms`, as is the first chunk after them. They
    /// count as events for "after n chunks". Plain replies ignore them.
    pub lead_in: Vec<String>,
    /// The pause, in milliseconds, before each `lead_in` event and the
    /// first chunk after them.
    pub lead_in_delay_ms: u64,
}

impl Default for Reply {
    fn default() -> Self {
        Self {
            content: "Hello from the fake llama-server.".to_owned(),
            reasoning: None,
            tool_calls: Vec::new(),
            chunk_delay_ms: 0,
            hold: None,
            end_without_done: false,
            crash_after_chunks: None,
            error: None,
            stream_error: None,
            plain_piece_bytes: None,
            lead_in: Vec::new(),
            lead_in_delay_ms: 0,
        }
    }
}

/// One tool call of a reply.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolCallReply {
    /// Its id, such as `call_1`.
    pub id: String,
    /// The function's name.
    pub name: String,
    /// The arguments, as JSON text.
    pub arguments: String,
}

/// Where a reply is held.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Hold {
    /// Before the answer's status and headers are sent.
    BeforeHeaders,
    /// After the headers and this many events.
    AfterChunks(usize),
}

/// An error answer in llama-server's shape: status `status` and body
/// `{"error": <error>}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackendError {
    /// The HTTP status.
    pub status: u16,
    /// The error object, such as
    /// `{"code": 400, "message": "...", "type": "invalid_request_error"}`.
    pub error: Value,
}

impl BackendError {
    /// An error with llama-server's usual fields.
    #[must_use]
    pub fn new(status: u16, kind: &str, message: &str) -> Self {
        Self {
            status,
            error: json!({"code": status, "message": message, "type": kind}),
        }
    }
}

/// An error event in the middle of a stream: `data: {"error": <error>}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StreamError {
    /// Sent after this many events.
    pub after_chunks: usize,
    /// The error object.
    pub error: Value,
}

/// One line of `runs.jsonl`: one start of the program, written before it
/// does anything else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunRecord {
    /// The process id.
    pub pid: u32,
    /// The program's own path.
    pub program: PathBuf,
    /// For a serving start, its number (from 0); absent for `--help`,
    /// `--version` and `--list-devices`.
    pub start: Option<usize>,
    /// The `LLAMA_API_KEY` it was given, if any.
    pub api_key: Option<String>,
    /// Its command line, as read.
    pub args: Args,
    /// The `CUDA_VISIBLE_DEVICES` it was given; absent when not set.
    #[serde(default)]
    pub cuda_visible_devices: Option<String>,
    /// Of the variables [`Control::record_env`] names, those it was given,
    /// with their values; no other variable is ever recorded.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}

#[cfg(test)]
mod tests {
    use super::{Control, Hold, Start};

    #[test]
    fn starts_are_used_in_turn_and_the_last_repeats() {
        let control = Control {
            starts: vec![
                Start {
                    crash_at_start: Some(4),
                    ..Start::default()
                },
                Start::default(),
            ],
            ..Control::default()
        };
        assert_eq!(control.start(0).crash_at_start, Some(4));
        assert_eq!(control.start(1).crash_at_start, None);
        assert_eq!(control.start(7).crash_at_start, None);
        assert_eq!(Control::default().start(3), Start::default());
    }

    #[test]
    fn control_files_read_with_defaults() {
        let control: Control = serde_json::from_str(
            r#"{"starts": [{"load_ms": 5, "reply": {"hold": {"after_chunks": 2}}}]}"#,
        )
        .unwrap();
        let start = control.start(0);
        assert_eq!(start.load_ms, 5);
        assert_eq!(start.context, 4096);
        assert_eq!(start.reply.hold, Some(Hold::AfterChunks(2)));
        let hold: Hold = serde_json::from_str(r#""before_headers""#).unwrap();
        assert_eq!(hold, Hold::BeforeHeaders);
        assert!(serde_json::from_str::<Control>(r#"{"stars": []}"#).is_err());
    }
}
