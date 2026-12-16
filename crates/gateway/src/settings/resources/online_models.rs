//! Online model entries: the `[[model]]`
//! entries read and changed one at a time through the shared
//! engine ([`super::named`]), each named by `?name=` (a name holds `/`).
//! They follow the local model entries' rules:
//!
//! - Names are matched exactly; a name any model entry already has
//!   (`[[local_model]]`, `[[model]]` or `[[stt_model]]`) is 409
//!   `model_entry_exists`; no such entry is 404 `model_entry_not_found`.
//! - A `name` in the body other than `?name=`'s is 400: no renaming.
//! - `DELETE` also removes every alias pointing at the entry, as
//!   disconnecting does; it never touches the connection.
//!
//! Connecting a provider and adding its models from the cloud model sheet
//! stays `POST /admin/endpoints/{id}`.
//!
//! The routes: `GET` and `POST /admin/models`, and `GET`, `PUT`, `PATCH`
//! and `DELETE /admin/models?name=`. This computer only, with the key or
//! the sign-in cookie; the cross-site check covers them
//! and a body is read as every route reads one (415, 413, 408). They are
//! signed up in `routes`; this module gives their answers.

use crate::http::error::json;
use crate::settings::resources::ResourceState;
use crate::settings::resources::named::How;
use crate::settings::resources::named::Item;
use crate::settings::resources::named::Kind;
use crate::settings::resources::named::Wrote;
use crate::settings::resources::named::read_all;
use crate::settings::resources::named::read_named;
use crate::settings::resources::named::write;
use crate::settings::resources::resource_dtos;
use crate::settings::resources::routes::name_in_query;
use crate::settings::revision;
use crate::settings::stage::routes::ok;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
/// Online model entries.
pub(in crate::settings) const MODEL: Kind = Kind {
    section: "model",
    what: "online model",
    one: "a model entry",
    not_found: crate::http::error::ErrorCode::ModelEntryNotFound,
    exists: crate::http::error::ErrorCode::ModelEntryExists,
    loose: false,
    taken: &["local_model", "model", "stt_model"],
    by_query: true,
    also_removes: Some(drop_aliases),
};

/// Removes from `doc` every alias whose `model`, spaces trimmed, is
/// exactly `name`; a list left empty goes. Their names.
pub(in crate::settings) fn drop_aliases(doc: &mut Map<String, Value>, name: &str) -> Vec<String> {
    let mut gone = Vec::new();
    if let Some(Value::Array(items)) = doc.get_mut("alias") {
        items.retain(|alias| {
            let points = alias.get("model").and_then(Value::as_str).map(str::trim) == Some(name);
            if points {
                let named = alias.get("name").and_then(Value::as_str);
                gone.push(named.unwrap_or_default().trim().to_owned());
            }
            !points
        });
        if items.is_empty() {
            doc.remove("alias");
        }
    }
    gone
}

/// What a removal removed.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "OnlineModelRemoved")]
pub(in crate::settings) struct Removed {
    /// The entry's name, as it was written.
    model: String,
    /// The aliases that pointed at it, removed.
    aliases: Vec<String>,
}

resource_dtos! {
    /// An entry, or a merge patch of one, sent to a write, for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(in crate::settings) ModelValues(
        "OnlineModelValues",
        "A [[model]] entry's keys, as get_config's config has them: name, kind, description, context, thinking, upstream, endpoints and the capability fields."
    );
    /// The list.
    list pub(in crate::settings) ListAnswer("OnlineModels") {
        /// The entries in file order, then those the staged edit removes.
        models: Vec<Item>,
    }
    /// One entry.
    one pub(in crate::settings) OneAnswer("OnlineModel") {
        /// The entry as it will be once applied.
        model: Item,
        /// The entry as in effect now; null when it does not run.
        running: Option<Map<String, Value>>,
    }
    /// A read's answers.
    read pub(in crate::settings) ReadAnswer("OnlineModelsRead", ListAnswer, /// The one `?name=` names.
        OneAnswer);
    /// A write's answer.
    staged pub(in crate::settings) StagedAnswer("OnlineModelStaged") {
        /// The entry as staged.
        model: Item,
    }
    /// A removal's answer.
    staged pub(in crate::settings) RemovedAnswer("OnlineModelRemovedStaged") {
        /// The entry and the aliases removed.
        removed: Removed,
    }
    /// A write's answers, for the OpenAPI document only.
    result pub(in crate::settings) WriteResult("OnlineModelWriteResult", /// The entry is staged.
        Staged(StagedAnswer));
    /// A removal's answers, for the OpenAPI document only.
    result pub(in crate::settings) RemoveResult("OnlineModelRemoveResult", /// The removal is staged.
        Removed(RemovedAnswer));
}

/// `GET /admin/models`, with or without `?name=`.
pub(in crate::settings) fn get<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let asked = name_in_query(request.uri().query().unwrap_or_default());
        drop(request);
        let read = match asked {
            Err(error) => return error.into_response(),
            Ok(None) => read_all(&gate, &MODEL).await.map(|(revision, models)| {
                let answer = ReadAnswer::List(ListAnswer {
                    revision: revision.clone(),
                    models,
                });
                (revision, answer)
            }),
            Ok(Some(name)) => {
                read_named(&gate, &MODEL, name)
                    .await
                    .map(|(revision, model, running)| {
                        let answer = ReadAnswer::One(OneAnswer {
                            revision: revision.clone(),
                            model,
                            running,
                        });
                        (revision, answer)
                    })
            }
        };
        match read {
            Ok((revision, answer)) => revision::with_etag(ok(&answer), &revision),
            Err(response) => *response,
        }
    })
}

/// `POST /admin/models`.
pub(in crate::settings) fn post<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Add))
}

/// `PUT /admin/models?name=`.
pub(in crate::settings) fn put<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Replace))
}

/// `PATCH /admin/models?name=`.
pub(in crate::settings) fn patch<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Patch))
}

/// `DELETE /admin/models?name=`.
pub(in crate::settings) fn delete<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_model(gate, request, How::Remove))
}

/// An online model write, answered 201 for an entry added, 200 otherwise.
pub(in crate::settings) async fn write_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
    how: How,
) -> Response {
    match write(&gate, request, &MODEL, how).await {
        Ok(Wrote::Staged {
            staged,
            revision,
            item,
        }) => {
            let answer = StagedAnswer {
                staged,
                revision,
                model: item,
            };
            if how == How::Add {
                json(
                    StatusCode::CREATED,
                    serde_json::to_vec(&answer).unwrap_or_default(),
                )
            } else {
                ok(&answer)
            }
        }
        Ok(Wrote::Removed {
            staged,
            revision,
            name,
            also,
        }) => ok(&RemovedAnswer {
            staged,
            revision,
            removed: Removed {
                model: name,
                aliases: also,
            },
        }),
        Ok(Wrote::DryRun(run)) => ok(&run),
        Err(response) => *response,
    }
}

#[cfg(test)]
#[path = "online_models-tests.rs"]
mod tests;
