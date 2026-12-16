//! Profiles: `POST /admin/profiles`,
//! and `GET`, `PUT`, `PATCH` and `DELETE /admin/profiles/{name}`, the
//! `[[profile]]` entries read and changed one at a time as
//! [`super::named`] says. `GET /admin/profiles` stays the contract's list
//! and `POST /admin/switch-profile` the way to choose the profile
//! the next start uses, both in [`crate::settings::routes`];
//! removing the saved profile leaves `gateway.state.toml` alone, so the
//! next start boots with no profile. This computer only, with the
//! key or the sign-in cookie (S-3.4; `POST` too, though any admitted peer
//! may read the list); the cross-site check covers the writes and
//! a body is read as every route reads one (415, 413, 408). The routes are
//! signed up in `routes`; this module gives their answers.

use crate::http::error::json;
use crate::settings::resources::ResourceState;
use crate::settings::resources::named::How;
use crate::settings::resources::named::Item;
use crate::settings::resources::named::PROFILE;
use crate::settings::resources::named::Wrote;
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
    /// A profile, or a merge patch of one, sent to a write, for the OpenAPI
    /// document only: the routes read the body themselves.
    values pub(in crate::settings) ProfileValues(
        "ProfileValues",
        "A [[profile]] entry's keys: name and models, the [[local_model]] and [[stt_model]] entries it loads at start-up, in order."
    );
    /// One profile.
    one pub(in crate::settings) OneAnswer("Profile") {
        /// The profile as it will be once applied.
        profile: Item,
        /// The profile as in effect now; null when it does not run.
        running: Option<Map<String, Value>>,
    }
    /// A write's answer.
    staged pub(in crate::settings) StagedAnswer("ProfileStaged") {
        /// The profile as staged.
        profile: Item,
    }
    /// What a removal removed.
    removed_one pub(in crate::settings) Removed("ProfileRemoved") {
        /// The profile's name, as it was written.
        profile: String,
    }
    /// A removal's answer.
    staged pub(in crate::settings) RemovedAnswer("ProfileRemovedStaged") {
        /// The profile removed.
        removed: Removed,
    }
    /// A write's answers, for the OpenAPI document only.
    result pub(in crate::settings) WriteResult("ProfileWriteResult", /// The profile is staged.
        Staged(StagedAnswer));
    /// A removal's answers, for the OpenAPI document only.
    result pub(in crate::settings) RemoveResult("ProfileRemoveResult", /// The removal is staged.
        Removed(RemovedAnswer));
}

/// `GET /admin/profiles/{name}`.
pub(in crate::settings) fn get<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(async move {
        match read_one(&gate, &PROFILE, request).await {
            Ok((revision, profile, running)) => {
                let answer = ok(&OneAnswer {
                    revision: revision.clone(),
                    profile,
                    running,
                });
                revision::with_etag(answer, &revision)
            }
            Err(response) => *response,
        }
    })
}

/// `POST /admin/profiles`.
pub(in crate::settings) fn post<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_profile(gate, request, How::Add))
}

/// `PUT /admin/profiles/{name}`.
pub(in crate::settings) fn put<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_profile(gate, request, How::Replace))
}

/// `PATCH /admin/profiles/{name}`.
pub(in crate::settings) fn patch<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_profile(gate, request, How::Patch))
}

/// `DELETE /admin/profiles/{name}`.
pub(in crate::settings) fn delete<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
) -> BoxFuture<'static, Response> {
    Box::pin(write_profile(gate, request, How::Remove))
}

/// A profile write, answered 201 for a profile added, 200 otherwise.
pub(in crate::settings) async fn write_profile<S: ResourceState>(
    gate: Arc<S>,
    request: Request,
    how: How,
) -> Response {
    match write(&gate, request, &PROFILE, how).await {
        Ok(Wrote::Staged {
            staged,
            revision,
            item,
        }) => {
            let answer = StagedAnswer {
                staged,
                revision,
                profile: item,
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
            removed: Removed { profile: name },
        }),
        Ok(Wrote::DryRun(run)) => ok(&run),
        Err(response) => *response,
    }
}
