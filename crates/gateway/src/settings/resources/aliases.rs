//! Aliases: `GET` and `POST
//! /admin/aliases`, and `GET`, `PUT`, `PATCH` and `DELETE
//! /admin/aliases/{name}`, the `[[alias]]` entries read and
//! changed one at a time as [`super::named`] says. This computer only,
//! with the key or the sign-in cookie; the cross-site check covers
//! the writes and a body is read as every route reads one (415,
//! 413, 408). The routes are signed up in `routes`; this module gives
//! their answers.

use crate::http::error::json;
use crate::settings::resources::ResourceState;
use crate::settings::resources::named::ALIAS;
use crate::settings::resources::named::How;
use crate::settings::resources::named::Item;
use crate::settings::resources::named::Wrote;
use crate::settings::resources::named::read_all;
use crate::settings::resources::named::read_one;
use crate::settings::resources::named::write;
use crate::settings::resources::resource_dtos;
use crate::settings::revision;
use crate::settings::stage::routes::ok;
use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use serde_json::Map;
use serde_json::Value;
use std::sync::Arc;
resource_dtos! {
    /// An alias, or a merge patch of one, sent to a write, for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(in crate::settings) AliasValues(
        "AliasValues",
        "An [[alias]] entry's keys: name (1 to 64 letters, digits, '.', '_' or '-') and model, the model it stands for."
    );
    /// The list.
    list pub(in crate::settings) ListAnswer("Aliases") {
        /// The aliases in file order, then those the staged edit removes.
        aliases: Vec<Item>,
    }
    /// One alias.
    one pub(in crate::settings) OneAnswer("Alias") {
        /// The alias as it will be once applied.
        alias: Item,
        /// The alias as in effect now; null when it does not run.
        running: Option<Map<String, Value>>,
    }
    /// A write's answer.
    staged pub(in crate::settings) StagedAnswer("AliasStaged") {
        /// The alias as staged.
        alias: Item,
    }
    /// What a removal removed.
    removed_one pub(in crate::settings) Removed("AliasRemoved") {
        /// The alias's name, as it was written.
        alias: String,
    }
    /// A removal's answer.
    staged pub(in crate::settings) RemovedAnswer("AliasRemovedStaged") {
        /// The alias removed.
        removed: Removed,
    }
    /// A write's answers, for the OpenAPI document only.
    result pub(in crate::settings) WriteResult("AliasWriteResult", /// The alias is staged.
        Staged(StagedAnswer));
    /// A removal's answers, for the OpenAPI document only.
    result pub(in crate::settings) RemoveResult("AliasRemoveResult", /// The removal is staged.
        Removed(RemovedAnswer));
}

/// `GET /admin/aliases`.
pub(in crate::settings) fn list<S: ResourceState>(
    gate: Arc<S>,
    _: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match read_all(&gate, &ALIAS).await {
            Ok((revision, aliases)) => {
                let answer = ok(&ListAnswer {
                    revision: revision.clone(),
                    aliases,
                });
                revision::with_etag(answer, &revision)
            }
            Err(response) => *response,
        }
    })
}

/// `GET /admin/aliases/{name}`.
pub(in crate::settings) fn get<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match read_one(&gate, &ALIAS, request).await {
            Ok((revision, alias, running)) => {
                let answer = ok(&OneAnswer {
                    revision: revision.clone(),
                    alias,
                    running,
                });
                revision::with_etag(answer, &revision)
            }
            Err(response) => *response,
        }
    })
}

/// `POST /admin/aliases`.
pub(in crate::settings) fn post<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_alias(gate, request, How::Add))
}

/// `PUT /admin/aliases/{name}`.
pub(in crate::settings) fn put<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_alias(gate, request, How::Replace))
}

/// `PATCH /admin/aliases/{name}`.
pub(in crate::settings) fn patch<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_alias(gate, request, How::Patch))
}

/// `DELETE /admin/aliases/{name}`.
pub(in crate::settings) fn delete<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_alias(gate, request, How::Remove))
}

/// An alias write, answered 201 for an alias added, 200 otherwise.
pub(in crate::settings) async fn write_alias<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
    how: How,
) -> Response {
    match write(&gate, request, &ALIAS, how).await {
        Ok(Wrote::Staged {
            staged,
            revision,
            item,
        }) => {
            let answer = StagedAnswer {
                staged,
                revision,
                alias: item,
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
            ..
        }) => ok(&RemovedAnswer {
            staged,
            revision,
            removed: Removed { alias: name },
        }),
        Ok(Wrote::DryRun(run)) => ok(&run),
        Err(response) => *response,
    }
}
