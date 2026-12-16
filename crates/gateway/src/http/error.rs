//! Answers: the error envelope and the bare refusals, each with a
//! `Content-Length` header and never chunked.

use axum::body::Body;
use axum::http::header::{ALLOW, CONTENT_LENGTH, CONTENT_TYPE, RETRY_AFTER, WWW_AUTHENTICATE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::Response;
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Serialize;

/// The error types of the envelope.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) enum ErrorType {
    /// A missing or wrong key.
    #[serde(rename = "authentication_error")]
    Authentication,
    /// A request the Gateway cannot serve as asked.
    #[serde(rename = "invalid_request_error")]
    InvalidRequest,
    /// Too many requests.
    #[serde(rename = "rate_limit_error")]
    RateLimit,
    /// A failure on the Gateway's or the model server's side.
    #[serde(rename = "server_error")]
    Server,
}

/// Typed error code in the Gateway's JSON error envelope (`error.code`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ErrorCode {
    AliasExists,
    AliasNotFound,
    ApiKeyNotFound,
    ApiKeyScopeRefused,
    ApplyCancelled,
    ApplyReloadFailed,
    BlockingTaskFailed,
    ChatTemplateTooLarge,
    CloudModelsBodyTooLarge,
    CloudModelsLoading,
    CloudModelsSchemaVersion,
    CloudModelsUnavailable,
    ConfigFileChanged,
    ConfigLogError,
    ConfigReadError,
    ConfigRevisionRequired,
    ConfigRevisionStale,
    ConfigStagedByOthers,
    ConfigWriteError,
    ConfigWriteRejected,
    DownloadInProgress,
    DownloadNotFound,
    EmbeddingModelUnverified,
    EmptyPrompt,
    EndpointNotFound,
    EnvFileError,
    FirstTokenTimeout,
    FolderNotBrowsable,
    FolderNotFound,
    FolderReadError,
    GatewayStopping,
    HfAddressChanged,
    HfTokenRejected,
    InternalError,
    InvalidChatTemplate,
    InvalidFolder,
    InvalidLoadSettings,
    KindMismatch,
    LlamaAlreadyInstalled,
    LlamaFolderNotEmpty,
    LlamaUpdateRunning,
    LlamaUpdateUnsupported,
    LoadCancelled,
    LocalModelExists,
    LocalModelNotFound,
    LogExportFailed,
    LogExportRunning,
    LogSourceNotFound,
    MalformedRequest,
    MethodNotAllowed,
    ModelAccessDenied,
    ModelBusy,
    ModelEntryExists,
    ModelEntryNotFound,
    ModelFileMissing,
    ModelLoadFailed,
    ModelLoadInProgress,
    ModelLoading,
    ModelLookupFailed,
    ModelNotFound,
    ModelNotLoaded,
    ModelNotLocal,
    ModelProvisioning,
    ModelRemoveError,
    ModelUnreadable,
    NotFound,
    NotGguf,
    NotOnDisk,
    NotRemovable,
    NotRevealable,
    OriginNotAllowed,
    PendingConfigError,
    ProfileExists,
    ProfileNotFound,
    RemoveInProgress,
    RequestNotFound,
    RequestTimeout,
    RequestTooLarge,
    RevealError,
    RevealPathNotFound,
    RouteNotFound,
    RouteUnsupported,
    SecretNotFound,
    SetByEnvironment,
    SettingsSectionNotFound,
    SignInRequired,
    StreamStallTimeout,
    SttModelExists,
    SttModelNotFound,
    SwitchFailed,
    TokenCountFailed,
    TooManyWrongKeys,
    Unauthorized,
    UnsupportedContent,
    UnsupportedMediaType,
    UnsupportedParameter,
    UpstreamClientError,
    UpstreamConnect,
    UpstreamError,
    UpstreamProtocol,
    UpstreamRateLimited,
    UpstreamTransport,
    UpstreamUnavailable,
}

impl ErrorCode {
    /// Returns the wire snake_case string for this error code.
    #[expect(clippy::too_many_lines, reason = "exhaustive wire error-code mapping")]
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::AliasExists => "alias_exists",
            Self::AliasNotFound => "alias_not_found",
            Self::ApiKeyNotFound => "api_key_not_found",
            Self::ApiKeyScopeRefused => "api_key_scope_refused",
            Self::ApplyCancelled => "apply_cancelled",
            Self::ApplyReloadFailed => "apply_reload_failed",
            Self::BlockingTaskFailed => "blocking_task_failed",
            Self::ChatTemplateTooLarge => "chat_template_too_large",
            Self::CloudModelsBodyTooLarge => "cloud_models_body_too_large",
            Self::CloudModelsLoading => "cloud_models_loading",
            Self::CloudModelsSchemaVersion => "cloud_models_schema_version",
            Self::CloudModelsUnavailable => "cloud_models_unavailable",
            Self::ConfigFileChanged => "config_file_changed",
            Self::ConfigLogError => "config_log_error",
            Self::ConfigReadError => "config_read_error",
            Self::ConfigRevisionRequired => "config_revision_required",
            Self::ConfigRevisionStale => "config_revision_stale",
            Self::ConfigStagedByOthers => "config_staged_by_others",
            Self::ConfigWriteError => "config_write_error",
            Self::ConfigWriteRejected => "config_write_rejected",
            Self::DownloadInProgress => "download_in_progress",
            Self::DownloadNotFound => "download_not_found",
            Self::EmbeddingModelUnverified => "embedding_model_unverified",
            Self::EmptyPrompt => "empty_prompt",
            Self::EndpointNotFound => "endpoint_not_found",
            Self::EnvFileError => "env_file_error",
            Self::FirstTokenTimeout => "first_token_timeout",
            Self::FolderNotBrowsable => "folder_not_browsable",
            Self::FolderNotFound => "folder_not_found",
            Self::FolderReadError => "folder_read_error",
            Self::GatewayStopping => "gateway_stopping",
            Self::HfAddressChanged => "hf_address_changed",
            Self::HfTokenRejected => "hf_token_rejected",
            Self::InternalError => "internal_error",
            Self::InvalidChatTemplate => "invalid_chat_template",
            Self::InvalidFolder => "invalid_folder",
            Self::InvalidLoadSettings => "invalid_load_settings",
            Self::KindMismatch => "kind_mismatch",
            Self::LlamaAlreadyInstalled => "llama_already_installed",
            Self::LlamaFolderNotEmpty => "llama_folder_not_empty",
            Self::LlamaUpdateRunning => "llama_update_running",
            Self::LlamaUpdateUnsupported => "llama_update_unsupported",
            Self::LoadCancelled => "load_cancelled",
            Self::LocalModelExists => "local_model_exists",
            Self::LocalModelNotFound => "local_model_not_found",
            Self::LogExportFailed => "log_export_failed",
            Self::LogExportRunning => "log_export_running",
            Self::LogSourceNotFound => "log_source_not_found",
            Self::MalformedRequest => "malformed_request",
            Self::MethodNotAllowed => "method_not_allowed",
            Self::ModelAccessDenied => "model_access_denied",
            Self::ModelBusy => "model_busy",
            Self::ModelEntryExists => "model_entry_exists",
            Self::ModelEntryNotFound => "model_entry_not_found",
            Self::ModelFileMissing => "model_file_missing",
            Self::ModelLoadFailed => "model_load_failed",
            Self::ModelLoadInProgress => "model_load_in_progress",
            Self::ModelLoading => "model_loading",
            Self::ModelLookupFailed => "model_lookup_failed",
            Self::ModelNotFound => "model_not_found",
            Self::ModelNotLoaded => "model_not_loaded",
            Self::ModelNotLocal => "model_not_local",
            Self::ModelProvisioning => "model_provisioning",
            Self::ModelRemoveError => "model_remove_error",
            Self::ModelUnreadable => "model_unreadable",
            Self::NotFound => "not_found",
            Self::NotGguf => "not_gguf",
            Self::NotOnDisk => "not_on_disk",
            Self::NotRemovable => "not_removable",
            Self::NotRevealable => "not_revealable",
            Self::OriginNotAllowed => "origin_not_allowed",
            Self::PendingConfigError => "pending_config_error",
            Self::ProfileExists => "profile_exists",
            Self::ProfileNotFound => "profile_not_found",
            Self::RemoveInProgress => "remove_in_progress",
            Self::RequestNotFound => "request_not_found",
            Self::RequestTimeout => "request_timeout",
            Self::RequestTooLarge => "request_too_large",
            Self::RevealError => "reveal_error",
            Self::RevealPathNotFound => "reveal_path_not_found",
            Self::RouteNotFound => "route_not_found",
            Self::RouteUnsupported => "route_unsupported",
            Self::SecretNotFound => "secret_not_found",
            Self::SetByEnvironment => "set_by_environment",
            Self::SettingsSectionNotFound => "settings_section_not_found",
            Self::SignInRequired => "sign_in_required",
            Self::StreamStallTimeout => "stream_stall_timeout",
            Self::SttModelExists => "stt_model_exists",
            Self::SttModelNotFound => "stt_model_not_found",
            Self::SwitchFailed => "switch_failed",
            Self::TokenCountFailed => "token_count_failed",
            Self::TooManyWrongKeys => "too_many_wrong_keys",
            Self::Unauthorized => "unauthorized",
            Self::UnsupportedContent => "unsupported_content",
            Self::UnsupportedMediaType => "unsupported_media_type",
            Self::UnsupportedParameter => "unsupported_parameter",
            Self::UpstreamClientError => "upstream_client_error",
            Self::UpstreamConnect => "upstream_connect",
            Self::UpstreamError => "upstream_error",
            Self::UpstreamProtocol => "upstream_protocol",
            Self::UpstreamRateLimited => "upstream_rate_limited",
            Self::UpstreamTransport => "upstream_transport",
            Self::UpstreamUnavailable => "upstream_unavailable",
        }
    }
}

impl PartialEq<&str> for ErrorCode {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<ErrorCode> for &str {
    fn eq(&self, other: &ErrorCode) -> bool {
        *self == other.as_str()
    }
}

/// E-3.5's refusal of new key text from a key that may not send keys.
pub(crate) const KEYS_NOT_ALLOWED: &str =
    "Keys can't be sent with this API key: the owner enters keys on the Settings page.";

/// A failure answered with the error envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ApiError {
    status: StatusCode,
    kind: ErrorType,
    code: ErrorCode,
    message: String,
    /// The answer's `Retry-After`: `5` for a model not ready, or
    /// a provider's own.
    retry_after: Option<Box<HeaderValue>>,
    /// Whether a 401 carries `WWW-Authenticate: Bearer`: the Gateway's own
    /// refusals do, an upstream's passed on does not.
    challenge: bool,
    /// The field the refusal is about, where the spec names one.
    param: Option<&'static str>,
    /// The configuration's current revision, on a refusal for a stale one.
    revision: Option<Box<str>>,
    /// Every problem found, on an admin route's refusal.
    errors: Option<Box<[ErrorItem]>>,
    /// A provider's own error body, kept so the Anthropic routes can pass
    /// it on as it came.
    passed: Option<Box<[u8]>>,
}

/// One problem of an admin route's refusal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ErrorProblem")]
pub(crate) struct ErrorItem {
    /// Where the problem is: a JSON Pointer (RFC 6901) into the request
    /// body as sent, or empty when it is about the request as a whole.
    pub(crate) pointer: String,
    /// The problem's own message.
    pub(crate) message: String,
    /// One sentence on how to fix it, or null.
    pub(crate) hint: Option<String>,
}

impl ErrorItem {
    /// A problem at `pointer` with `message` and `hint`.
    pub(crate) fn new(pointer: String, message: String, hint: Option<&str>) -> Self {
        Self {
            pointer,
            message,
            hint: hint.map(str::to_owned),
        }
    }
}

/// The envelope's inner object, in the contract's order.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ErrorDetail")]
struct Inner<'a> {
    /// What went wrong, in a sentence.
    message: &'a str,
    /// The kind of failure.
    #[serde(rename = "type")]
    kind: ErrorType,
    /// A short code for the failure, such as `model_not_found`.
    code: ErrorCode,
    /// The request field the refusal is about, where there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    param: Option<&'a str>,
    /// The configuration's current revision, when a write named another.
    #[serde(skip_serializing_if = "Option::is_none")]
    revision: Option<&'a str>,
    /// On the admin routes' refusals: every problem found, each with where
    /// it is in the request body as sent. `message` joins theirs.
    #[serde(skip_serializing_if = "Option::is_none")]
    errors: Option<&'a [ErrorItem]>,
}

/// The error envelope every refusal and failure is answered with.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "ErrorEnvelope")]
struct Envelope<'a> {
    /// The failure.
    error: Inner<'a>,
}

/// The error envelope's shape, for the OpenAPI document.
pub(crate) fn envelope_schema(generator: &mut SchemaGenerator) -> Schema {
    generator.subschema_for::<Envelope<'static>>()
}

impl ApiError {
    /// A failure with `status`, `kind`, `code` and `message`.
    pub(crate) fn new(
        status: StatusCode,
        kind: ErrorType,
        code: ErrorCode,
        message: impl Into<String>,
    ) -> Self {
        Self {
            status,
            kind,
            code,
            message: message.into(),
            retry_after: None,
            challenge: true,
            param: None,
            revision: None,
            errors: None,
            passed: None,
        }
    }

    /// 500 `blocking_task_failed` when `work` failed for `reason`,
    /// logged as an error.
    pub(crate) fn task_failed(work: &str, reason: &str) -> Self {
        let message = format!("{work} failed: {reason}");
        tracing::error!("{message}");
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            ErrorType::Server,
            ErrorCode::BlockingTaskFailed,
            message,
        )
    }

    /// The same failure, about the request field `param`.
    pub(crate) fn with_param(mut self, param: &'static str) -> Self {
        self.param = Some(param);
        self
    }

    /// The same failure, naming the configuration's current `revision`.
    pub(crate) fn with_revision(mut self, revision: String) -> Self {
        self.revision = Some(revision.into_boxed_str());
        self
    }

    /// The same failure, listing `errors`.
    pub(crate) fn with_errors(mut self, errors: Vec<ErrorItem>) -> Self {
        self.errors = Some(errors.into_boxed_slice());
        self
    }

    /// The same failure with its list of problems: when it has
    /// none, one about the request as a whole (pointer `""`) with its own
    /// message.
    pub(crate) fn structured(mut self) -> Self {
        if self.errors.is_none() {
            self.errors = Some(Box::new([ErrorItem::new(
                String::new(),
                self.message.clone(),
                None,
            )]));
        }
        self
    }

    /// The same failure with its message rewritten by `rewrite`.
    pub(crate) fn map_message(mut self, rewrite: impl FnOnce(&str) -> String) -> Self {
        self.message = rewrite(&self.message);
        self
    }

    /// The same failure, answered with `Retry-After: 5`.
    pub(crate) fn retry_after(mut self) -> Self {
        self.retry_after = Some(Box::new(HeaderValue::from_static("5")));
        self
    }

    /// The same failure without the Gateway's `WWW-Authenticate` challenge:
    /// an upstream's own refusal passed on.
    pub(crate) fn without_challenge(mut self) -> Self {
        self.challenge = false;
        self
    }

    /// The same failure, answered with `Retry-After: <value>` (a
    /// provider's own, S-8.31).
    pub(crate) fn with_retry_after(mut self, value: HeaderValue) -> Self {
        self.retry_after = Some(Box::new(value));
        self
    }

    /// Its status.
    pub(crate) fn status(&self) -> StatusCode {
        self.status
    }

    /// Its message.
    pub(crate) fn message(&self) -> &str {
        &self.message
    }

    /// The same failure, keeping `body`, the provider's own error body.
    pub(crate) fn with_passed_body(mut self, body: Vec<u8>) -> Self {
        self.passed = Some(body.into_boxed_slice());
        self
    }

    /// The provider's own error body, when kept.
    pub(crate) fn passed_body(&self) -> Option<&[u8]> {
        self.passed.as_deref()
    }

    /// Its code as a wire string.
    pub(crate) const fn code(&self) -> &'static str {
        self.code.as_str()
    }

    /// Its envelope's `error` object as JSON.
    pub(crate) fn object(&self) -> serde_json::Value {
        let mut object = serde_json::json!({
            "message": self.message,
            "type": self.kind,
            "code": self.code.as_str(),
        });
        if let Some(fields) = object.as_object_mut() {
            if let Some(param) = self.param {
                fields.insert("param".to_owned(), param.into());
            }
            if let Some(revision) = &self.revision {
                fields.insert("revision".to_owned(), (**revision).into());
            }
            if let Some(errors) = &self.errors {
                fields.insert(
                    "errors".to_owned(),
                    serde_json::to_value(errors).unwrap_or_default(),
                );
            }
        }
        object
    }

    /// 401 for a request with no key.
    pub(crate) fn missing_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            ErrorCode::Unauthorized,
            "Missing API key: send Authorization: Bearer <key>.",
        )
    }

    /// 401 for a request with a key that is not the Gateway's.
    pub(crate) fn wrong_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            ErrorCode::Unauthorized,
            "Incorrect API key provided.",
        )
    }

    /// 401 for a request with a named key past its expiry.
    pub(crate) fn expired_key() -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            ErrorCode::Unauthorized,
            "This API key has expired.",
        )
    }

    /// 401 for a request from this computer with no key that fails a
    /// condition of loopback trust, with S-3.2's `message`.
    pub(crate) fn keyless_refused(message: &'static str) -> Self {
        Self::new(
            StatusCode::UNAUTHORIZED,
            ErrorType::Authentication,
            ErrorCode::Unauthorized,
            message,
        )
    }

    /// 403 for a request with the key but without the Settings page's
    /// sign-in cookie on a route for the page only.
    pub(crate) fn sign_in_required() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            ErrorCode::SignInRequired,
            "Only the Settings page can read this: open it in a browser from the tray.",
        )
    }

    /// 403 for staging or applying an edit that turns the public address
    /// on without the sign-in cookie.
    pub(crate) fn tunnel_owner_only() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            ErrorCode::SignInRequired,
            "Only the owner can turn on the public address: open the Settings page from the tray, or edit gateway.toml.",
        )
    }

    /// 403 for a key whose scope does not allow what was asked, `asked`,
    /// before the route runs.
    pub(crate) fn scope_refused(scope: &str, asked: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            ErrorCode::ApiKeyScopeRefused,
            format!("This API key's scope ({scope}) does not allow this: {asked}."),
        )
    }

    /// 403 for new key text sent with a key that may not send keys.
    pub(crate) fn keys_not_allowed() -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            ErrorCode::ApiKeyScopeRefused,
            KEYS_NOT_ALLOWED,
        )
    }

    /// 403 for a request from a website that is neither the Gateway's own
    /// nor on the allow-list, naming the setting that would let it
    /// in.
    pub(crate) fn origin_not_allowed(origin: &str) -> Self {
        Self::new(
            StatusCode::FORBIDDEN,
            ErrorType::Authentication,
            ErrorCode::OriginNotAllowed,
            format!(
                "Requests from {origin} are not allowed: add it to server.cors_origins to let that website call the Gateway."
            ),
        )
    }

    /// 429 for a caller locked for too many wrong keys through the public
    /// address, for `left` more: the seconds
    /// left, rounded up and at least 1, in the message and `Retry-After`.
    pub(crate) fn too_many_wrong_keys(left: std::time::Duration) -> Self {
        let seconds = (left.as_secs() + u64::from(left.subsec_nanos() > 0)).max(1);
        Self::new(
            StatusCode::TOO_MANY_REQUESTS,
            ErrorType::RateLimit,
            ErrorCode::TooManyWrongKeys,
            format!("Too many wrong API keys from your address: try again in {seconds} seconds."),
        )
        .with_retry_after(HeaderValue::from(seconds))
    }

    /// 404 for a path no route serves.
    pub(crate) fn route_not_found() -> Self {
        Self::new(
            StatusCode::NOT_FOUND,
            ErrorType::InvalidRequest,
            ErrorCode::RouteNotFound,
            "API endpoint not found",
        )
    }

    /// 405 for a path served with other methods.
    pub(crate) fn method_not_allowed(method: &str, path: &str) -> Self {
        Self::new(
            StatusCode::METHOD_NOT_ALLOWED,
            ErrorType::InvalidRequest,
            ErrorCode::MethodNotAllowed,
            format!("Method {method} is not allowed on {path}"),
        )
    }

    /// 400 `malformed_request` with `message`.
    pub(crate) fn malformed(message: impl Into<String>) -> Self {
        Self::new(
            StatusCode::BAD_REQUEST,
            ErrorType::InvalidRequest,
            ErrorCode::MalformedRequest,
            message,
        )
    }

    /// The answer: the envelope, with `WWW-Authenticate: Bearer` on a 401
    /// and `Retry-After: 5` when asked for.
    pub(crate) fn into_response(self) -> Response {
        let envelope = Envelope {
            error: Inner {
                message: &self.message,
                kind: self.kind,
                code: self.code,
                param: self.param,
                revision: self.revision.as_deref(),
                errors: self.errors.as_deref(),
            },
        };
        let body = serde_json::to_vec(&envelope).unwrap_or_default();
        self.into_response_with(body)
    }

    /// The answer with `body` (JSON) in place of the envelope, with the
    /// same status and headers (an Anthropic route's shape, S-4.8).
    pub(crate) fn into_response_with(self, body: Vec<u8>) -> Response {
        let mut response = json(self.status, body);
        if self.status == StatusCode::UNAUTHORIZED && self.challenge {
            response
                .headers_mut()
                .insert(WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        if let Some(value) = self.retry_after {
            response.headers_mut().insert(RETRY_AFTER, *value);
        }
        response
    }
}

/// A 405 answer naming the methods the path takes in `Allow`.
pub(crate) fn method_not_allowed(method: &str, path: &str, allowed: &[&str]) -> Response {
    let mut response = ApiError::method_not_allowed(method, path).into_response();
    if let Ok(value) = HeaderValue::from_str(&allowed.join(", ")) {
        response.headers_mut().insert(ALLOW, value);
    }
    response
}

#[cfg(test)]
#[path = "error-tests.rs"]
mod tests;

/// A JSON answer with `status` and `body`.
pub(crate) fn json(status: StatusCode, body: Vec<u8>) -> Response {
    let length = body.len();
    let mut response = Response::new(Body::from(body));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    headers.insert(CONTENT_LENGTH, HeaderValue::from(length));
    response
}

/// An answer with `status` and an empty body, such as the `Host` check's
/// bare 403.
pub(crate) fn bare(status: StatusCode) -> Response {
    let mut response = Response::new(Body::empty());
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_LENGTH, HeaderValue::from(0usize));
    response
}
