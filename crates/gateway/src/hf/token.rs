//! Saving the Hugging Face token: `GET`, `PUT` and `DELETE
//! /admin/hf/token`, signed up in `routes`.
//!
//! - `GET` says whether a token is in use and where it comes from,
//!   never the token: its `status` and `hint`, its `source`
//!   (`file`, `environment`, `stored`, or null when there is none) and the
//!   saved key's own status (`stored`, S-2.14), with the revision.
//! - `PUT` and `DELETE` stage the change like any setting, through the one
//!   staging write (`crate::settings::stage::routes::write`): on top of
//!   the staged edit when there is one, with the revision, the dry
//!   run, every check of `PUT /admin/config`, who staged it
//!   and the change log. `PUT` stages `[hf] token` as a
//!   new key, held encrypted; text that is one `${NAME}` reference
//!   is refused there, so a reference is written only by hand.
//!   `DELETE` stages the removal of the file's value and the saved key.
//!   While `HF_TOKEN` decides, `PUT` is 422 `set_by_environment` and
//!   stages nothing; `HF_TOKEN` itself is never changed. Nothing takes
//!   effect until the apply, then from the next request to Hugging Face.

use crate::http::error::ApiError;
use crate::settings::stage::DryRunAnswer;
use crate::settings::view::Staging;
use crate::settings::view::Status;
use crate::settings::view::View;
use crate::settings::view::entries::Source;
use gateway_secrets::HF_TOKEN;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
/// The longest token, in characters, once trimmed.
const MAX_CHARS: usize = 512;

/// `PUT /admin/hf/token`'s body, for the OpenAPI document only:
/// the route reads the body itself.
#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "HfTokenRequest")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route reads the body itself"
)]
pub(in crate::hf) struct TokenRequest {
    /// The new token: 1 to 512 characters once surrounding spaces and
    /// quotes are removed. Write-only: never sent back.
    #[schemars(schema_with = "crate::http::registry::operation::secret")]
    token: String,
}

/// `GET /admin/hf/token`'s answer.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "HfToken")]
pub(in crate::hf) struct TokenAnswer {
    /// The settings' revision, also in `ETag`.
    pub(in crate::hf) revision: String,
    /// The token in use: set, missing, or reenter.
    status: Status,
    /// The token in use's hint, never the token; null when there
    /// is none.
    hint: Option<String>,
    /// Where the token in use comes from, or null when there is
    /// none.
    source: Option<Source>,
    /// The token saved from the Settings page: set, missing, or reenter.
    stored: Status,
}

/// A write's answer: the staged files and the revision after it.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "HfTokenStaged")]
pub(in crate::hf) struct TokenStaged {
    /// Each staged file written.
    pub(in crate::hf) staged: Vec<String>,
    /// The settings' revision after this write.
    pub(in crate::hf) revision: String,
}

/// A write's answers, for the OpenAPI document only.
#[derive(Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(rename = "HfTokenResult")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the routes answer each kind themselves"
)]
pub(in crate::hf) enum TokenResult {
    /// The change is staged.
    Staged(TokenStaged),
    /// A dry run: nothing is staged.
    DryRun(DryRunAnswer),
}

/// The token a `PUT` body sends: surrounding spaces, then
/// surrounding `"` and `'`, then surrounding spaces again removed.
///
/// # Errors
///
/// 400 `malformed_request` when the body is not a JSON object with a text
/// `token`, or what is left is empty or longer than 512 characters. The
/// text sent is never part of the message.
pub(in crate::hf) fn sent_token(bytes: &[u8]) -> Result<String, ApiError> {
    let object: Map<String, Value> = match serde_json::from_slice(bytes) {
        Ok(Value::Object(object)) => object,
        _ => {
            return Err(ApiError::malformed(
                "the body must be a JSON object with a text token",
            ));
        }
    };
    let Some(Value::String(text)) = object.get("token") else {
        return Err(ApiError::malformed("token must be text"));
    };
    let token = text.trim().trim_matches(['"', '\'']).trim();
    let count = token.chars().count();
    if count == 0 || count > MAX_CHARS {
        return Err(ApiError::malformed(
            "token must be 1 to 512 characters once surrounding spaces and quotes are removed",
        ));
    }
    Ok(token.to_owned())
}

/// The token's state as it reads now: the revision first, then
/// the `hf.token` entry and the saved key's own status. Why, when the
/// settings have no entry for it.
pub(in crate::hf) fn answer(view: &View, staging: &Staging) -> Result<TokenAnswer, String> {
    let revision = view.revision();
    let settings = view.report().settings(&|name| std::env::var_os(name));
    let entry = settings
        .get(HF_TOKEN)
        .ok_or_else(|| "the settings have no entry for hf.token".to_owned())?;
    let stored = match staging.store.read().status(HF_TOKEN) {
        Some(gateway_secrets::Status::Set(_)) => Status::Set,
        Some(gateway_secrets::Status::Reenter(_)) => Status::Reenter,
        None => Status::Missing,
    };
    Ok(TokenAnswer {
        revision,
        status: entry.status.unwrap_or(Status::Missing),
        hint: entry.hint.clone().flatten(),
        source: (entry.source != Source::Default).then_some(entry.source),
        stored,
    })
}

#[cfg(test)]
#[path = "token-tests.rs"]
mod tests;
