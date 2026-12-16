//! The rules every resource route shares:
//! the routes of E-1.7 to E-1.14 each read and change one part of the
//! settings, and all of them stage the same way.
//!
//! - A write makes its change on the settings as they are now: the staged
//!   edit when there is one, else `gateway.toml`, both as
//!   `GET /admin/config` shows them, keys as `"***"` (which keeps them) and
//!   references as written ([`current`]); the settings only a hand edit
//!   changes are taken from the file on disk, so a write leaving
//!   them out never changes them. The result is staged exactly as
//!   `PUT /admin/config` stages a document
//!   (`crate::settings::stage::routes::write`): the revision, the
//!   dry run, every check of S-2.4 and S-2.5, the hand-edit rule,
//!   keys and references, who staged it
//!   and the change log. A refusal points into the body
//!   the route took.
//! - `PATCH` is JSON Merge Patch (RFC 7396, [`merge_patch`]); its body is
//!   read whatever JSON `Content-Type` it has, or none.
//! - Keys show only as `{status, hint}`, `"***"` or null.
//!
//! The settings sections are `sections`, the local model
//! entries [`local_models`], the online model entries
//! [`online_models`], the aliases [`aliases`] and the
//! profiles [`profiles`], these three through [`named`]; one
//! connection is in [`endpoints`].

pub(in crate::settings) mod aliases;
pub(crate) mod endpoints;
pub(in crate::settings) mod local_models;
pub(crate) mod named;
pub(in crate::settings) mod online_models;
pub(crate) mod profiles;
pub(crate) mod routes;
pub(in crate::settings) mod secrets;
pub(in crate::settings) mod stt_models;

/// Narrow state view for staging and resource handlers, decoupling resource
/// modules from `AppState`.
pub(crate) trait ResourceState: Send + Sync + 'static {
    fn view(&self) -> &std::sync::Arc<crate::settings::view::View>;
    fn profiles(&self) -> &crate::settings::profiles::Selection;
    fn library(&self) -> &std::sync::Arc<crate::library::Library>;
}

use crate::http::error::ApiError;
use crate::settings::stage as dry_run;
use crate::settings::stage::Asked;
use crate::settings::stage::review;
use crate::settings::view as config;
use crate::settings::view::entries::SETTINGS;
use axum::http::request::Parts;
use gateway_secrets::SecretStore as Store;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::path::Path;
/// Declares the repetitive OpenAPI/JSON envelope DTOs shared across the
/// resource routes (`ListAnswer`, `OneAnswer`, `ReadAnswer`, `StagedAnswer`,
/// `Removed`, `RemovedAnswer`, `WriteResult`, `RemoveResult`, and `Values`).
macro_rules! resource_dtos {
    (
        $(#[$meta:meta])*
        values $vis:vis $name:ident ($schema:tt, $desc:tt);
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(serde::Deserialize, schemars::JsonSchema)]
        #[serde(transparent)]
        #[schemars(rename = $schema, description = $desc)]
        #[expect(
            dead_code,
            reason = "only described in the OpenAPI document; the routes read the body themselves"
        )]
        $vis struct $name(serde_json::Map<String, serde_json::Value>);
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        list $vis:vis $name:ident ($schema:tt) {
            $(#[$fmeta:meta])*
            $fvis:vis $field:ident : Vec<$item:ty> $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, serde::Serialize, schemars::JsonSchema)]
        #[schemars(rename = $schema)]
        $vis struct $name {
            /// The settings' revision, also in `ETag`.
            $fvis revision: String,
            $(#[$fmeta])*
            $fvis $field: Vec<$item>,
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        one $vis:vis $name:ident ($schema:tt) {
            $(#[$imeta:meta])*
            $fvis:vis $field:ident : $item:ty,
            $(#[$rmeta:meta])*
            running : Option<$running:ty> $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, serde::Serialize, schemars::JsonSchema)]
        #[schemars(rename = $schema)]
        $vis struct $name {
            /// The settings' revision, also in `ETag`.
            $fvis revision: String,
            $(#[$imeta])*
            $fvis $field: $item,
            $(#[$rmeta])*
            $fvis running: Option<$running>,
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        read $vis:vis $name:ident ($schema:tt, $list:ty, $(#[$ometa:meta])* $one:ty);
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, serde::Serialize, schemars::JsonSchema)]
        #[serde(untagged)]
        #[schemars(rename = $schema)]
        $vis enum $name {
            /// Every entry.
            List($list),
            $(#[$ometa])*
            One($one),
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        staged $vis:vis $name:ident ($schema:tt) {
            $(#[$imeta:meta])*
            $fvis:vis $field:ident : $item:ty $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, serde::Serialize, schemars::JsonSchema)]
        #[schemars(rename = $schema)]
        $vis struct $name {
            /// Each staged file written.
            $fvis staged: Vec<String>,
            /// The settings' revision after the write.
            $fvis revision: String,
            $(#[$imeta])*
            $fvis $field: $item,
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        removed_one $vis:vis $name:ident ($schema:tt) {
            $(#[$fmeta:meta])*
            $fvis:vis $field:ident : String $(,)?
        }
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(Debug, serde::Serialize, schemars::JsonSchema)]
        #[schemars(rename = $schema)]
        $vis struct $name {
            $(#[$fmeta])*
            $fvis $field: String,
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    (
        $(#[$meta:meta])*
        result $vis:vis $name:ident ($schema:tt, $(#[$vmeta:meta])* $variant:ident ($staged:ty));
        $($rest:tt)*
    ) => {
        $(#[$meta])*
        #[derive(serde::Serialize, schemars::JsonSchema)]
        #[serde(untagged)]
        #[schemars(rename = $schema)]
        #[expect(
            dead_code,
            reason = "only described in the OpenAPI document; the routes answer each kind themselves"
        )]
        $vis enum $name {
            $(#[$vmeta])*
            $variant($staged),
            /// A dry run: nothing is staged.
            DryRun($crate::settings::stage::DryRunAnswer),
        }
        $crate::settings::resources::resource_dtos! { $($rest)* }
    };
    () => {};
}
pub(crate) use resource_dtos;
/// `patch` merged into `target` as RFC 7396 says: a member set to null is
/// removed, an object merges into an object, anything else replaces.
pub(crate) fn merge_patch(target: &mut Value, patch: &Value) {
    let Value::Object(patch) = patch else {
        *target = patch.clone();
        return;
    };
    if !target.is_object() {
        *target = Value::Object(Map::new());
    }
    if let Value::Object(target) = target {
        for (name, value) in patch {
            if value.is_null() {
                target.remove(name);
            } else {
                merge_patch(target.entry(name.clone()).or_insert(Value::Null), value);
            }
        }
    }
}

/// The settings a resource route changes: the staged edit when
/// there is one, else `settings_file` with the keys saved in `store`, as
/// `GET /admin/config` shows them; the settings only a hand edit changes
/// as the file on disk has them. Why, when a file cannot be read
/// (for the log; never a value).
pub(crate) fn current(settings_file: &Path, store: &Store) -> Result<Map<String, Value>, String> {
    let saved: Vec<String> = store
        .raw()
        .unwrap_or_default()
        .iter()
        .map(|raw| raw.setting().to_owned())
        .collect();
    let disk = config::read(settings_file, &saved)?;
    let Some(mut staged) = review::staged_config(settings_file, store)? else {
        return Ok(disk);
    };
    for setting in SETTINGS.iter().filter(|setting| setting.hand_edit) {
        let path: Vec<&str> = setting.name.split('.').collect();
        set_at(&mut staged, &path, at(&disk, &path).cloned());
    }
    Ok(staged)
}

/// The value at `path` in `object`.
pub(crate) fn at<'a>(object: &'a Map<String, Value>, path: &[&str]) -> Option<&'a Value> {
    let (last, parents) = path.split_last()?;
    let mut table = object;
    for part in parents {
        table = table.get(*part)?.as_object()?;
    }
    table.get(*last)
}

/// Puts `value` at `path` in `object` (making the tables on the way), or
/// removes what is there when `value` is `None`.
pub(crate) fn set_at(object: &mut Map<String, Value>, path: &[&str], value: Option<Value>) {
    let Some((last, parents)) = path.split_last() else {
        return;
    };
    let mut table = object;
    for part in parents {
        if value.is_none() && !table.contains_key(*part) {
            return;
        }
        let entry = table
            .entry((*part).to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !entry.is_object() {
            *entry = Value::Object(Map::new());
        }
        let Value::Object(inner) = entry else {
            return;
        };
        table = inner;
    }
    match value {
        Some(value) => {
            table.insert((*last).to_owned(), value);
        }
        None => {
            table.remove(*last);
        }
    }
}

/// The body `PUT /admin/config` would take for `config`.
pub(crate) fn body_of(config: &Map<String, Value>) -> Vec<u8> {
    serde_json::to_vec(&json!({ "config": config })).unwrap_or_default()
}

/// What a resource write asks for: as `PUT /admin/config`,
/// but an import is only that route's.
///
/// # Errors
///
/// 400 `malformed_request` for any `?import=`, or a flag that is not
/// `true` or `false`; the revision's refusals.
pub(crate) fn asked(parts: &Parts) -> Result<Asked, ApiError> {
    let query = parts.uri.query().unwrap_or_default();
    if gateway_secrets::query_value(query, "import").is_some() {
        return Err(ApiError::malformed(
            "import is taken only by PUT /admin/config",
        ));
    }
    dry_run::asked(parts)
}

/// The body `bytes` as a JSON object.
///
/// # Errors
///
/// 400 `malformed_request` when it is not JSON or not an object.
pub(crate) fn object_body(bytes: &[u8], what: &str) -> Result<Map<String, Value>, ApiError> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(object)) => Ok(object),
        Ok(_) => Err(ApiError::malformed(format!(
            "the body must be a JSON object of {what}"
        ))),
        Err(error) => Err(ApiError::malformed(format!(
            "the body is not JSON: {error}"
        ))),
    }
}

use crate::http::error::ErrorType;
use crate::settings::stage::review::Change;
use crate::settings::view::entries::Entry;
use crate::settings::view::entries::any_json;
use axum::http::StatusCode;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::BTreeMap;
/// The sections, in S-2.21 to S-2.31's order.
pub(crate) const SECTIONS: &[&str] = &[
    "server",
    "timeouts",
    "local",
    "downloads",
    "hf",
    "ui",
    "stt",
    "tools.web_search",
];

/// The section named `name`.
///
/// # Errors
///
/// 404 `settings_section_not_found`, listing the sections.
pub(crate) fn known(name: &str) -> Result<&'static str, ApiError> {
    SECTIONS
        .iter()
        .find(|section| **section == name)
        .copied()
        .ok_or_else(|| {
            ApiError::new(
                StatusCode::NOT_FOUND,
                ErrorType::InvalidRequest,
                crate::http::error::ErrorCode::SettingsSectionNotFound,
                format!(
                    "there is no settings section {name:?}: the sections are {}",
                    SECTIONS.join(", ")
                ),
            )
            .structured()
        })
}

/// Where `section` is in a document `PUT /admin/config` takes: the
/// pointer its problems have there.
pub(crate) fn pointer(section: &str) -> String {
    format!("/config/{}", section.replace('.', "/"))
}

/// `section` as a path into the settings.
fn path(section: &str) -> Vec<&str> {
    section.split('.').collect()
}

/// Puts `object` as `section` in `doc`; a section the settings lack is
/// not added empty.
fn put(doc: &mut Map<String, Value>, section: &str, object: Map<String, Value>, had: bool) {
    if object.is_empty() && !had {
        return;
    }
    set_at(doc, &path(section), Some(Value::Object(object)));
}

/// `doc` with `section` replaced by `sent` (`PUT`, E-1.7): a setting left
/// out is removed, except those only a hand edit changes, which
/// keep the value `doc` has.
pub(crate) fn replace(doc: &mut Map<String, Value>, section: &str, mut sent: Map<String, Value>) {
    let before = at(doc, &path(section)).and_then(Value::as_object).cloned();
    let prefix = format!("{section}.");
    if let Some(before) = &before {
        let kept = SETTINGS
            .iter()
            .filter(|setting| setting.hand_edit)
            .filter_map(|setting| setting.name.strip_prefix(&prefix));
        for key in kept {
            if let (false, Some(value)) = (sent.contains_key(key), before.get(key)) {
                sent.insert(key.to_owned(), value.clone());
            }
        }
    }
    put(doc, section, sent, before.is_some());
}

/// `doc` with the merge patch `patch` applied to `section` (`PATCH`,
/// E-1.6).
pub(crate) fn patch(doc: &mut Map<String, Value>, section: &str, patch: &Value) {
    let before = at(doc, &path(section)).cloned();
    let mut value = before.clone().unwrap_or_else(|| Value::Object(Map::new()));
    merge_patch(&mut value, patch);
    match value {
        Value::Object(object) => put(doc, section, object, before.is_some()),
        other => set_at(doc, &path(section), Some(other)),
    }
}

/// One setting of a section: its entry as `GET /admin/config`
/// gives it, and its staged value when a staged edit changes it.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "SectionSetting")]
pub(crate) struct SectionEntry {
    /// The entry.
    #[serde(flatten)]
    entry: Entry,
    /// The staged value, present only when a staged edit changes it: null
    /// when the edit leaves it out (back to its default); a key only as
    /// "***" or null.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "any_json")]
    staged: Option<Value>,
}

/// The settings of `section` among `settings` (every entry by
/// `<section>.<key>`), each by its key, with its staged value from the
/// review's `rows`.
pub(in crate::settings) fn entries(
    section: &str,
    settings: &BTreeMap<String, Entry>,
    rows: &[Change],
) -> BTreeMap<String, SectionEntry> {
    let prefix = format!("{section}.");
    settings
        .iter()
        .filter_map(|(name, entry)| {
            let key = name.strip_prefix(&prefix)?;
            let staged = rows
                .iter()
                .find(|row| row.path == *name)
                .map(|row| row.pending.clone());
            Some((
                key.to_owned(),
                SectionEntry {
                    entry: entry.clone(),
                    staged,
                },
            ))
        })
        .collect()
}

#[cfg(test)]
#[path = "resources-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "resources-sections-tests.rs"]
mod sections_tests;
