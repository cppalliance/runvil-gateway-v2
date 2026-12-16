//! The Runvil cloud model sheet.
//!
//! Once the Gateway serves ([`Sheets::start`], never delaying start-up),
//! the copy `<home>/.runvil/cloud-provider-models.json` is read; one that
//! parses with `schema_version` 1 is used at once. A download starts in the
//! background when the copy is missing, cannot be read or parsed, has
//! another version, or was generated more than 7 days ago. Only one
//! download runs at a time; a refresh that comes while one runs waits for
//! it ([`Sheets::download`]). A download is an anonymous `GET` of the
//! address in use (`RUNVIL_MODELS_SHEET_URL`, else `[server]
//! cloud_models_url`, else the contract's, E-1.23), with no key and no
//! identifying header, 10 seconds to connect, 30 seconds for each read and
//! 120 in all; its body may be at most 4 MiB (an announced
//! larger length is refused before reading), must parse as the sheet and
//! have `schema_version` 1. Only then is it written over the copy (a
//! temporary file renamed, S-2.33) and used. A failed download keeps the
//! sheet in use, logs a warning and is remembered until one succeeds.

mod routes;

use futures_util::FutureExt as _;
use futures_util::future::BoxFuture;
use futures_util::future::Shared;
use reqwest::header::CONTENT_LENGTH;
use serde_json::Value;
use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
/// The contract's address of the sheet.
pub(crate) const DEFAULT_ADDRESS: &str = "https://github.com/cppalliance/runvil-cloud-providers/releases/download/models/cloud-provider-models.json";

/// The variable that decides the address when set.
pub(crate) const VARIABLE: &str = "RUNVIL_MODELS_SHEET_URL";

/// The copy's name, in `<home>/.runvil`.
pub(crate) const COPY: &str = "cloud-provider-models.json";

/// The largest body read, in bytes.
const BODY_LIMIT: usize = 4 * 1024 * 1024;

/// The most redirects a download follows.
const MAX_REDIRECTS: usize = 10;

/// The age after which the copy is downloaded again.
const MAX_AGE: Duration = Duration::from_hours(7 * 24);

/// The sheet in use: as published, and read.
#[derive(Debug)]
pub(crate) struct InUse {
    /// Its bytes, as published.
    pub(in crate::download) bytes: Vec<u8>,
    /// Its contents.
    pub(crate) sheet: Sheet,
}

/// Why a download failed: its code and message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Failure {
    /// `cloud_models_body_too_large`, `cloud_models_schema_version` or
    /// `cloud_models_unavailable`.
    pub(crate) code: crate::http::error::ErrorCode,
    /// The message.
    pub(crate) message: String,
}

/// A download's outcome, shared by all who wait for it.
type Outcome = Result<Arc<InUse>, Failure>;

/// What the sheet's routes and start-up share.
#[derive(Debug, Default)]
struct State {
    /// Whether start-up has reached the sheet.
    started: bool,
    /// The sheet in use.
    in_use: Option<Arc<InUse>>,
    /// The last download's failure, until one succeeds.
    failed: Option<Failure>,
    /// The `[server] cloud_models_url` in effect.
    file_address: Option<String>,
}

/// The cloud model sheet; one per Gateway.
pub(crate) struct Sheets {
    client: reqwest::Client,
    copy: PathBuf,
    variable: Option<String>,
    state: Mutex<State>,
    running: Mutex<Option<Shared<BoxFuture<'static, Outcome>>>>,
}

impl fmt::Debug for Sheets {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Sheets")
            .field("copy", &self.copy)
            .finish_non_exhaustive()
    }
}

impl Sheets {
    /// The sheet kept in `state_dir`, its address `variable`'s when it
    /// decides ([`decided`]), else `file_address`, else the contract's.
    pub(crate) fn new(
        state_dir: &std::path::Path,
        variable: Option<std::ffi::OsString>,
        file_address: Option<String>,
    ) -> Result<Self, String> {
        let client = gateway_platform::outside_client()
            .no_gzip()
            .no_brotli()
            .no_deflate()
            .no_zstd()
            .connect_timeout(Duration::from_secs(10))
            .read_timeout(Duration::from_secs(30))
            .timeout(Duration::from_secs(120))
            .redirect(redirects())
            .build()
            .map_err(|error| format!("cannot make an HTTP client ({error})"))?;
        Ok(Self {
            client,
            copy: state_dir.join(COPY),
            variable: decided(variable),
            state: Mutex::new(State {
                file_address,
                ..State::default()
            }),
            running: Mutex::new(None),
        })
    }

    /// For the route tests' Gateway: a folder in the temporary folder that
    /// is never made, and an address on this computer nothing listens on
    /// (the discard port), so no test can reach GitHub or write into the
    /// crate's folder.
    #[cfg(test)]
    pub(crate) fn for_tests() -> Self {
        let folder = std::env::temp_dir().join(format!("rgw-gate-sheet-{}", std::process::id()));
        let address = "http://127.0.0.1:9/cloud-provider-models.json";
        Self::new(&folder, Some(address.into()), None).unwrap_or_else(|why| panic!("{why}"))
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The address a download uses now.
    pub(crate) fn address(&self) -> String {
        self.variable
            .clone()
            .or_else(|| self.state().file_address.clone())
            .unwrap_or_else(|| DEFAULT_ADDRESS.to_owned())
    }

    /// Uses `address` (`[server] cloud_models_url`) from the next download
    /// (an apply, E-1.23).
    pub(crate) fn set_file_address(&self, address: Option<String>) {
        self.state().file_address = address;
    }

    /// Start-up's part: reads the copy, and downloads in the
    /// background when it is missing, unreadable or old.
    pub(crate) fn start(self: &Arc<Self>) {
        let copy = std::fs::read(&self.copy)
            .ok()
            .and_then(|bytes| read(bytes).ok());
        let fresh = copy
            .as_ref()
            .is_some_and(|in_use| !is_old(&in_use.sheet.generated_at.0));
        {
            let mut state = self.state();
            state.started = true;
            state.in_use = copy.map(Arc::new);
        }
        if !fresh {
            let sheets = Arc::clone(self);
            tokio::spawn(async move { sheets.download().await });
        }
    }

    /// The sheet in use; else whether start-up has not reached it, and the
    /// last failure.
    pub(crate) fn in_use(&self) -> Result<Arc<InUse>, Option<Failure>> {
        let state = self.state();
        match &state.in_use {
            Some(in_use) => Ok(Arc::clone(in_use)),
            None => Err(state.failed.clone()),
        }
    }

    /// Whether start-up has reached the sheet (S-16.31's 503).
    pub(crate) fn started(&self) -> bool {
        self.state().started
    }

    /// Downloads the sheet now, or waits for the download already running.
    pub(crate) async fn download(self: &Arc<Self>) -> Outcome {
        let shared = {
            let mut running = self.running.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(shared) = running.as_ref() {
                shared.clone()
            } else {
                let sheets = Arc::clone(self);
                let task = tokio::spawn(async move {
                    let outcome = sheets.fetch().await;
                    sheets.finish(&outcome);
                    outcome
                });
                let shared = async move {
                    task.await.unwrap_or_else(|error| {
                        Err(Failure {
                            code: crate::http::error::ErrorCode::CloudModelsUnavailable,
                            message: format!("the cloud model sheet download stopped: {error}"),
                        })
                    })
                }
                .boxed()
                .shared();
                *running = Some(shared.clone());
                shared
            }
        };
        shared.await
    }

    /// Records `outcome`: the new sheet used, or the failure remembered and
    /// logged; the download is no longer running.
    fn finish(&self, outcome: &Outcome) {
        {
            let mut state = self.state();
            match outcome {
                Ok(in_use) => {
                    state.in_use = Some(Arc::clone(in_use));
                    state.failed = None;
                }
                Err(failure) => {
                    tracing::warn!("{}", failure.message);
                    state.failed = Some(failure.clone());
                }
            }
        }
        *self.running.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// One download, checked and written over the copy.
    async fn fetch(&self) -> Outcome {
        let address = self.address();
        let failed = |detail: String| Failure {
            code: crate::http::error::ErrorCode::CloudModelsUnavailable,
            message: format!("cloud model sheet download from {address} failed: {detail}"),
        };
        let reply = self
            .client
            .get(&address)
            .send()
            .await
            .map_err(|error| failed(gateway_platform::causes(&error)))?;
        if !reply.status().is_success() {
            return Err(failed(format!("HTTP {}", reply.status().as_u16())));
        }
        let announced = reply
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|value| value.to_str().ok()?.parse::<u64>().ok());
        if let Some(length) = announced.filter(|length| *length > BODY_LIMIT as u64) {
            return Err(Failure {
                code: crate::http::error::ErrorCode::CloudModelsBodyTooLarge,
                message: format!(
                    "the cloud model sheet announced {length} bytes, more than the {BODY_LIMIT} allowed"
                ),
            });
        }
        let bytes = bounded(reply).await.map_err(&failed)?;
        let in_use = read(bytes).map_err(|refusal| match refusal {
            Refusal::Version(version) => Failure {
                code: crate::http::error::ErrorCode::CloudModelsSchemaVersion,
                message: format!(
                    "the cloud model sheet has schema version {version}; this Gateway reads version 1"
                ),
            },
            Refusal::Unreadable(detail) => failed(detail),
        })?;
        gateway_platform::atomic_replace(&self.copy, &in_use.bytes)
            .map_err(|error| failed(format!("cannot write {}: {error}", self.copy.display())))?;
        Ok(Arc::new(in_use))
    }
}

/// Why bytes are not a sheet this Gateway reads.
enum Refusal {
    /// Another schema version.
    Version(String),
    /// Not JSON of the sheet's shape, with why.
    Unreadable(String),
}

/// `bytes` as the sheet, when it parses with `schema_version` 1.
fn read(bytes: Vec<u8>) -> Result<InUse, Refusal> {
    let value: Value = serde_json::from_slice(&bytes)
        .map_err(|error| Refusal::Unreadable(format!("not JSON: {error}")))?;
    match value.get("schema_version") {
        Some(version) if version.as_u64() == Some(1) => {}
        Some(version) => return Err(Refusal::Version(version.to_string())),
        None => return Err(Refusal::Unreadable("no schema_version".to_owned())),
    }
    let sheet: Sheet = serde_json::from_value(value)
        .map_err(|error| Refusal::Unreadable(format!("not a cloud model sheet: {error}")))?;
    Ok(InUse { bytes, sheet })
}

/// At most [`BODY_LIMIT`] bytes of `reply`'s body; more is refused.
async fn bounded(mut reply: reqwest::Response) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    while let Some(chunk) = reply
        .chunk()
        .await
        .map_err(|error| gateway_platform::causes(&error))?
    {
        bytes.extend_from_slice(&chunk);
        if bytes.len() > BODY_LIMIT {
            return Err(format!("the body is over {BODY_LIMIT} bytes"));
        }
    }
    Ok(bytes)
}

/// The address `RUNVIL_MODELS_SHEET_URL`'s value `value` decides, the one
/// rule for when it counts as set: text that is not all
/// spaces, trimmed.
pub(crate) fn decided(value: Option<std::ffi::OsString>) -> Option<String> {
    let text = value?.into_string().ok()?;
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

/// Whether a redirect from the address `start` may go on to `next`:
/// an `https://` address that passes S-16.24's
/// checks as a provider's redirect does; on the start
/// address's own server (scheme, host and port), its scheme may stay.
fn hop_allowed(start: &reqwest::Url, next: &reqwest::Url) -> bool {
    let same_server = start.scheme() == next.scheme()
        && start.host_str() == next.host_str()
        && start.port_or_known_default() == next.port_or_known_default();
    (next.scheme() == "https" || same_server) && crate::chat::online::allowed(Some(start), next)
}

/// The redirect rule of a download: at most [`MAX_REDIRECTS`] hops, each
/// one [`hop_allowed`].
fn redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        let Some(start) = attempt.previous().first().cloned() else {
            return attempt.stop();
        };
        if attempt.previous().len() > MAX_REDIRECTS {
            let error = format!("more than {MAX_REDIRECTS} redirects");
            attempt.error(error)
        } else if hop_allowed(&start, attempt.url()) {
            attempt.follow()
        } else {
            let error = format!(
                "a redirect to {} is not allowed (only https:// addresses off this computer and the home network)",
                attempt.url()
            );
            attempt.error(error)
        }
    })
}

/// Whether `generated_at` is more than 7 days ago; a time that cannot be
/// read counts as old.
fn is_old(generated_at: &str) -> bool {
    let Ok(at) =
        time::OffsetDateTime::parse(generated_at, &time::format_description::well_known::Rfc3339)
    else {
        return true;
    };
    let age = time::OffsetDateTime::now_utc() - at;
    age > time::Duration::try_from(MAX_AGE).unwrap_or(time::Duration::MAX)
}

use schemars::JsonSchema;
use schemars::Schema;
use schemars::SchemaGenerator;
use schemars::json_schema;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;
/// The schema of the sheet's types, as committed in
/// `docs/sheet.schema.json` (checked by its tests).
#[cfg(test)]
pub(crate) fn schema() -> serde_json::Value {
    let generator = schemars::generate::SchemaSettings::draft2020_12().into_generator();
    generator.into_root_schema_for::<Sheet>().to_value()
}

/// A date written `YYYY-MM-DD`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct Date(String);

impl JsonSchema for Date {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Date".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": "date"})
    }
}

/// A time written in RFC 3339.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub(crate) struct DateTime(pub(crate) String);

impl JsonSchema for DateTime {
    fn inline_schema() -> bool {
        true
    }

    fn schema_name() -> std::borrow::Cow<'static, str> {
        "DateTime".into()
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({"type": "string", "format": "date-time"})
    }
}

/// A date or nothing, written as the publisher's schema writes it.
fn nullable_date(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"anyOf": [{"type": "string", "format": "date"}, {"type": "null"}]})
}

/// A time or nothing, written as the publisher's schema writes it.
fn nullable_date_time(_: &mut SchemaGenerator) -> Schema {
    json_schema!({"anyOf": [{"type": "string", "format": "date-time"}, {"type": "null"}]})
}

/// The sheet envelope: one atomic snapshot of every provider's models.
/// Future additive fields are marked `#[serde(default)]` so a lagging
/// reader survives them; `schema_version` bumps only on removals and
/// renames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Sheet {
    /// Bumped on breaking change. Stays 1: additive fields are marked
    /// `#[serde(default)]`; the bump is reserved for removals and renames.
    #[schemars(extend("const" = 1))]
    pub(crate) schema_version: u32,
    /// RFC 3339; always this run's time.
    pub(in crate::download) generated_at: DateTime,
    /// Keyed by provider name, e.g. "anthropic".
    pub(crate) providers: BTreeMap<String, ProviderSlice>,
}

/// One provider's slice of the sheet. Self-describing: the descriptor's
/// public fields are copied in at build time so consumers can render a
/// provider dropdown from the sheet alone. Future additive fields are
/// marked `#[serde(default)]`; the schema version bump is reserved for
/// removals and renames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct ProviderSlice {
    /// UI-facing name, e.g. "Anthropic".
    pub(in crate::download) display_name: String,
    /// The provider's tier, a curated product opinion.
    pub(in crate::download) tier: Tier,
    /// Freshness of this slice.
    pub(in crate::download) status: SliceStatus,
    /// Last fresh fetch; absent for `static` slices.
    #[schemars(required, schema_with = "nullable_date_time")]
    pub(in crate::download) fetched_at: Option<DateTime>,
    /// The base URL of the provider's OpenAI-compatible chat API - the
    /// value an `[[endpoint]]` needs - or `None` when the provider has
    /// no such API.
    pub(in crate::download) openai_base_url: Option<String>,
    /// The provider's environment variables, copied from the descriptor
    /// at build time so a consumer can render from the sheet alone.
    pub(in crate::download) env_vars: Vec<EnvVar>,
    /// The provider's normalized model entries.
    pub(crate) models: Vec<ModelEntry>,
}

/// Curated product opinion, not a vendor fact.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(in crate::download) enum Tier {
    /// The frontier providers.
    Prime,
    /// Credible challengers.
    Subprime,
    /// Specialized or regional providers.
    Niche,
    /// Resellers of other providers' models.
    Aggregator,
}

/// Freshness of one provider's slice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(in crate::download) enum SliceStatus {
    /// Fetched fresh this run.
    Ok,
    /// Copied verbatim from the previous sheet after a failed fetch.
    Stale,
    /// No previous slice and the fetch failed; `models` is empty.
    Unavailable,
    /// Curated by hand; never fetched.
    Static,
}

/// One environment variable a provider reads.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(in crate::download) struct EnvVar {
    /// The variable name, e.g. "ANTHROPIC_API_KEY".
    pub(in crate::download) name: String,
    /// How the variable is used.
    pub(in crate::download) role: EnvRole,
    /// The value the provider assumes when the variable is unset.
    pub(in crate::download) default: Option<String>,
}

/// How a provider uses an environment variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(in crate::download) enum EnvRole {
    /// A credential: the variable holds API key material.
    Key,
    /// Configuration: the variable selects a region, endpoint, or similar.
    Config,
}

/// One normalized model entry. Future additive fields are marked
/// `#[serde(default)]`; the schema version bump is reserved for removals
/// and renames.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the publisher's shape, matched field for field (C-14.2)"
)]
pub(crate) struct ModelEntry {
    /// The upstream slug.
    pub(crate) id: String,
    /// UI-facing name.
    pub(crate) display_name: String,
    /// The UI's first grouping level, e.g. "claude-opus", "gpt-5.4".
    pub(crate) family: String,
    /// The canonical alias this entry is a dated snapshot or SKU variant
    /// of; set only when that alias exists in the same provider's list.
    pub(crate) variant_of: Option<String>,
    /// The stripped suffix, e.g. `2026-03-05`, `free`, `batch`, for the
    /// UI's expander label.
    pub(crate) variant: Option<String>,
    /// The workload: chat, embedding, classifier, speech (TTS),
    /// transcription (STT), image, video.
    #[serde(default)]
    pub(crate) kind: ModelKind,
    /// Optional: the IDs-only providers omit it.
    pub(crate) context_window: Option<u32>,
    /// Optional maximum completion tokens.
    pub(crate) max_output: Option<u32>,
    /// The provider's own language codes, passed through as reported;
    /// empty when unknown or not applicable.
    pub(crate) languages: Vec<String>,
    /// Accepts image input.
    pub(crate) images: bool,
    /// Accepts PDF input.
    pub(crate) pdf_input: bool,
    /// Accepts video input.
    pub(crate) video_input: bool,
    /// Accepts audio input.
    pub(crate) audio_input: bool,
    /// Supports batch submission.
    pub(crate) batch: bool,
    /// Returns grounded citations.
    pub(crate) citations: bool,
    /// Can execute code server-side.
    pub(crate) code_execution: bool,
    /// Honors response schemas.
    pub(crate) structured_outputs: bool,
    /// Emits tool calls.
    pub(crate) tool_calling: bool,
    /// Reasoning capability.
    pub(crate) thinking: Thinking,
    /// The provider's own level names, e.g. `["low", "high", "max"]`;
    /// never mapped to a cross-provider scale.
    pub(crate) effort_levels: Vec<String>,
    /// The provider's own default level name.
    pub(crate) default_effort: Option<String>,
    /// Normalized to per-million-token units.
    pub(in crate::download) pricing: Option<Pricing>,
    /// Sunset information, when the provider reports it.
    pub(in crate::download) deprecation: Option<Deprecation>,
    /// Optional: not every provider reports it. Absent reads as `None`, so
    /// the field is not required; the writer still emits the key.
    #[serde(default)]
    #[schemars(schema_with = "nullable_date")]
    pub(crate) released_at: Option<Date>,
}

/// The workload a model serves: chat completions, embeddings,
/// classification, speech synthesis, transcription, or image or video
/// generation.
///
/// The kind scopes which configuration fields are meaningful: chat-only
/// fields (for example `thinking`, `default_max_tokens`,
/// `chat_template_file`) are rejected for non-chat kinds at validation,
/// while `context` applies to every kind. The catalog includes the kind so
/// clients can filter before building a request.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ModelKind {
    /// Chat completions (`POST /v1/chat/completions`). The default.
    #[default]
    Chat,
    /// Text embeddings.
    Embedding,
    /// Classification / reranking.
    Classifier,
    /// Speech synthesis (`POST /v1/audio/speech`).
    Speech,
    /// Speech-to-text transcription.
    Transcription,
    /// Image generation.
    Image,
    /// Video generation.
    Video,
}

/// Reasoning capability.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Thinking {
    /// Any reasoning capability at all.
    pub(crate) supported: bool,
    /// Manual budget mode (Anthropic "enabled").
    pub(crate) enabled: bool,
    /// Model-chosen thinking depth.
    pub(crate) adaptive: bool,
}

/// Token pricing, normalized to per-million-token units.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Pricing {
    /// ISO 4217, e.g. "USD", "CNY".
    pub(crate) currency: String,
    /// Prompt price per million tokens.
    pub(crate) prompt_per_mtok: f64,
    /// Completion price per million tokens.
    pub(crate) completion_per_mtok: f64,
}

/// Sunset information, when the provider reports it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Deprecation {
    /// Provider's own lifecycle label, e.g. "LEGACY".
    pub(crate) status: String,
    /// The sunset date, when known. Absent reads as `None`, so the field is
    /// not required; the writer still emits the key.
    #[serde(default)]
    #[schemars(schema_with = "nullable_date")]
    pub(crate) date: Option<Date>,
    /// The successor model id, when named.
    pub(crate) replacement: Option<String>,
}

#[cfg(test)]
#[path = "sheet-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sheet-types-schema-tests.rs"]
mod types_tests;
