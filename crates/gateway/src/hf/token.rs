//! Saving the Hugging Face token (S-17.8): `GET`, `PUT` and `DELETE
//! /admin/hf/token`, signed up in `routes`.
//!
//! - `GET` says whether a token is in use and where it comes from (S-2.2),
//!   never the token: its `status` and `hint` (S-2.12), its `source`
//!   (`file`, `environment`, `stored`, or null when there is none) and the
//!   saved key's own status (`stored`, S-2.14), with the revision (E-1.1).
//! - `PUT` and `DELETE` stage the change like any setting, through the one
//!   staging write (`crate::settings::stage::routes::write`): on top of
//!   the staged edit when there is one, with the revision (E-1.2), the dry
//!   run (E-1.4), every check of `PUT /admin/config`, who staged it
//!   (E-1.15) and the change log (E-1.19). `PUT` stages `[hf] token` as a
//!   new key, held encrypted (S-2.13); text that is one `${NAME}` reference
//!   is refused there, so a reference is written only by hand (S-2.7).
//!   `DELETE` stages the removal of the file's value and the saved key.
//!   While `HF_TOKEN` decides, `PUT` is 422 `set_by_environment` and
//!   stages nothing; `HF_TOKEN` itself is never changed. Nothing takes
//!   effect until the apply, then from the next request to Hugging Face
//!   (S-2.25).

use crate::http::error::ApiError;
use crate::settings::stage::DryRunAnswer;
use crate::settings::store;
use crate::settings::store::HF_TOKEN;
use crate::settings::view::Staging;
use crate::settings::view::Status;
use crate::settings::view::View;
use crate::settings::view::entries::Source;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
/// The longest token, in characters, once trimmed (S-17.8).
const MAX_CHARS: usize = 512;

/// `PUT /admin/hf/token`'s body (S-17.8), for the OpenAPI document only:
/// the route reads the body itself.
#[derive(Deserialize, JsonSchema)]
#[schemars(rename = "HfTokenRequest")]
#[expect(
    dead_code,
    reason = "only described in the OpenAPI document; the route reads the body itself"
)]
pub(crate) struct TokenRequest {
    /// The new token: 1 to 512 characters once surrounding spaces and
    /// quotes are removed. Write-only: never sent back (E-2.1).
    #[schemars(schema_with = "crate::http::registry::operation::secret")]
    token: String,
}

/// `GET /admin/hf/token`'s answer (S-17.8).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "HfToken")]
pub(crate) struct TokenAnswer {
    /// The settings' revision (E-1.1), also in `ETag`.
    pub(in crate::hf) revision: String,
    /// The token in use: set, missing, or reenter (S-2.12).
    status: Status,
    /// The token in use's hint, never the token (S-2.12); null when there
    /// is none.
    hint: Option<String>,
    /// Where the token in use comes from (S-2.2), or null when there is
    /// none.
    source: Option<Source>,
    /// The token saved from the Settings page: set, missing, or reenter
    /// (S-2.14).
    stored: Status,
}

/// A write's answer (S-2.7): the staged files and the revision after it.
#[derive(Serialize, JsonSchema)]
#[schemars(rename = "HfTokenStaged")]
pub(crate) struct TokenStaged {
    /// Each staged file written.
    pub(in crate::hf) staged: Vec<String>,
    /// The settings' revision after this write (E-1.1).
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
pub(crate) enum TokenResult {
    /// The change is staged.
    Staged(TokenStaged),
    /// A dry run: nothing is staged.
    DryRun(DryRunAnswer),
}

/// The token a `PUT` body sends (S-17.8): surrounding spaces, then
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

/// The token's state as it reads now (S-17.8): the revision first, then
/// the `hf.token` entry and the saved key's own status. Why, when the
/// settings have no entry for it.
pub(in crate::hf) fn answer(view: &View, staging: &Staging) -> Result<TokenAnswer, String> {
    let revision = view.revision();
    let settings = view.report().settings(&|name| std::env::var_os(name));
    let entry = settings
        .get(HF_TOKEN)
        .ok_or_else(|| "the settings have no entry for hf.token".to_owned())?;
    let stored = match staging.store.read().status(HF_TOKEN) {
        Some(store::Status::Set(_)) => Status::Set,
        Some(store::Status::Reenter(_)) => Status::Reenter,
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
