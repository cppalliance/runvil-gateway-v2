//! Live transcription model entries: the
//! `[[stt_model]]` entries read and changed one at a time through
//! the shared engine ([`super::named`]), each named by `?name=`, as the
//! online model entries are ([`super::online_models`]):
//!
//! - Names are matched exactly; a name any model entry already has
//!   (`[[local_model]]`, `[[model]]` or `[[stt_model]]`) is 409
//!   `stt_model_exists`; no such entry is 404 `stt_model_not_found`.
//! - A `name` in the body other than `?name=`'s is 400: no renaming.
//! - `DELETE` also removes the entry from every profile's `models`; a
//!   profile left with a final speech model and no interim one is refused
//!   by S-23.3's check, in its words.
//! - No field is a secret. Changes take effect at the next start.
//!
//! The `[stt]` section itself is `/admin/settings/stt`.
//!
//! The routes: `GET` and `POST /admin/stt-models`, and `GET`, `PUT`,
//! `PATCH` and `DELETE /admin/stt-models?name=`. This computer only, with
//! the key or the sign-in cookie; the cross-site check covers them.
//! They are signed up in `routes`; this module gives their
//! answers.

use crate::http::error::json;
use crate::settings::resources::ResourceState;
use crate::settings::resources::local_models::drop_from_profiles;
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
/// Live transcription model entries.
pub(in crate::settings) const STT_MODEL: Kind = Kind {
    section: "stt_model",
    what: "speech model",
    one: "a model entry",
    not_found: crate::http::error::ErrorCode::SttModelNotFound,
    exists: crate::http::error::ErrorCode::SttModelExists,
    loose: false,
    taken: &["local_model", "model", "stt_model"],
    by_query: true,
    also_removes: Some(drop_from_profiles),
};

/// What a removal removed.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "SttModelRemoved")]
pub(in crate::settings) struct Removed {
    /// The entry's name, as it was written.
    stt_model: String,
    /// The profiles whose `models` named it.
    profiles: Vec<String>,
}

resource_dtos! {
    /// An entry, or a merge patch of one, sent to a write, for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(in crate::settings) SttModelValues(
        "SttModelValues",
        "A [[stt_model]] entry's keys, as get_config's config has them: name, role (interim or final), source, sha256, and the accepted vram_gb and dominion."
    );
    /// The list.
    list pub(in crate::settings) ListAnswer("SttModels") {
        /// The entries in file order, then those the staged edit removes.
        stt_models: Vec<Item>,
    }
    /// One entry.
    one pub(in crate::settings) OneAnswer("SttModel") {
        /// The entry as it will be once applied.
        stt_model: Item,
        /// The entry as in effect now; null when it does not run.
        running: Option<Map<String, Value>>,
    }
    /// A read's answers.
    read pub(in crate::settings) ReadAnswer("SttModelsRead", ListAnswer, /// The one `?name=` names.
        OneAnswer);
    /// A write's answer.
    staged pub(in crate::settings) StagedAnswer("SttModelStaged") {
        /// The entry as staged.
        stt_model: Item,
    }
    /// A removal's answer.
    staged pub(in crate::settings) RemovedAnswer("SttModelRemovedStaged") {
        /// The entry and the profiles changed.
        removed: Removed,
    }
    /// A write's answers, for the OpenAPI document only.
    result pub(in crate::settings) WriteResult("SttModelWriteResult", /// The entry is staged.
        Staged(StagedAnswer));
    /// A removal's answers, for the OpenAPI document only.
    result pub(in crate::settings) RemoveResult("SttModelRemoveResult", /// The removal is staged.
        Removed(RemovedAnswer));
}

/// `GET /admin/stt-models`, with or without `?name=`.
pub(in crate::settings) fn get<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        let asked = name_in_query(request.uri().query().unwrap_or_default());
        drop(request);
        let read =
            match asked {
                Err(error) => return error.into_response(),
                Ok(None) => read_all(&gate, &STT_MODEL)
                    .await
                    .map(|(revision, stt_models)| {
                        let answer = ReadAnswer::List(ListAnswer {
                            revision: revision.clone(),
                            stt_models,
                        });
                        (revision, answer)
                    }),
                Ok(Some(name)) => read_named(&gate, &STT_MODEL, name).await.map(
                    |(revision, stt_model, running)| {
                        let answer = ReadAnswer::One(OneAnswer {
                            revision: revision.clone(),
                            stt_model,
                            running,
                        });
                        (revision, answer)
                    },
                ),
            };
        match read {
            Ok((revision, answer)) => revision::with_etag(ok(&answer), &revision),
            Err(response) => *response,
        }
    })
}

/// `POST /admin/stt-models`.
pub(in crate::settings) fn post<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_stt_model(gate, request, How::Add))
}

/// `PUT /admin/stt-models?name=`.
pub(in crate::settings) fn put<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_stt_model(gate, request, How::Replace))
}

/// `PATCH /admin/stt-models?name=`.
pub(in crate::settings) fn patch<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_stt_model(gate, request, How::Patch))
}

/// `DELETE /admin/stt-models?name=`.
pub(in crate::settings) fn delete<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_stt_model(gate, request, How::Remove))
}

/// A live transcription model write, answered 201 for an entry added, 200
/// otherwise.
pub(in crate::settings) async fn write_stt_model<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
    how: How,
) -> Response {
    match write(&gate, request, &STT_MODEL, how).await {
        Ok(Wrote::Staged {
            staged,
            revision,
            item,
        }) => {
            let answer = StagedAnswer {
                staged,
                revision,
                stt_model: item,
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
                stt_model: name,
                profiles: also,
            },
        }),
        Ok(Wrote::DryRun(run)) => ok(&run),
        Err(response) => *response,
    }
}

#[cfg(test)]
#[path = "stt_models-tests.rs"]
mod tests;
