//! The route `http` itself signs up: `GET /health`. It
//! never refuses for want of a key; its caller is judged in [`super::health`].
//!
//! The body has `status`, then `models`: the `[[local_model]]` entries in
//! the file's order, then the other local models whose state is not
//! `unloaded`, each by its public name with its state; `hf_relay`; and
//! `version` for a caller let in. Workshop's discovery probe reads at most
//! 64 KiB of it, so entries stop once the next one would take the
//! body past [`BUDGET`]. It reads nothing from
//! disk and asks no other server.

use std::sync::Arc;

use axum::extract::Request;
use axum::http::StatusCode;
use axum::response::Response;
use futures_util::future::BoxFuture;
use linkme::distributed_slice;
use schemars::JsonSchema;
use serde::Serialize;

use super::AppState;
use super::error::json;
use super::health::LetIn;
use super::registry::operation::{Answer, Content, Marks, Operation, Tag, schema};
use super::registry::{Access, ROUTES, Route, now};
use gateway_secrets::Scope;

/// The most bytes `/health`'s body may have: well under the 64 KiB
/// Workshop's discovery probe reads.
pub(super) const BUDGET: usize = 60 * 1024;

#[distributed_slice(ROUTES)]
#[expect(
    unsafe_code,
    reason = "linkme puts the route in the linker section the registry reads"
)]
static HEALTH: Route = Route {
    method: "GET",
    pattern: "/health",
    access: Access::Open,
    scope: Scope::None,
    handler: health,
    lists_problems: false,
    doc: Operation {
        id: "check_health",
        description: "Says the Gateway is running and answering, with no key needed, and names the configured local models and any other local model not unloaded, each with its state. \
            It also gives the Hugging Face relay's path when a mirror is in use, and the Gateway's version to a caller with the key or the sign-in cookie, or a program on this computer. \
            It changes nothing. To learn which models can answer now, use list_models instead.",
        tag: Tag::Running,
        marks: Marks::READ,
        path: &[],
        query: &[],
        headers: &[],
        body: None,
        answers: &[Answer {
            status: 200,
            description: "The Gateway is running.",
            content: Content::Json {
                schema: schema::<Health>,
                example: include_str!("examples/check_health.json"),
            },
        }],
    },
};

/// `GET /health`'s body.
#[derive(Serialize, JsonSchema)]
pub(crate) struct Health {
    /// Always `ok`.
    status: &'static str,
    /// The configured local models in the file's order, then the other
    /// local models not unloaded.
    models: Vec<HealthModel>,
    /// The Hugging Face relay's path while a mirror is in use, else null.
    hf_relay: Option<String>,
    /// The Gateway's version, for a caller let in only.
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<&'static str>,
}

/// One model of `/health`.
#[derive(Serialize, JsonSchema)]
pub(in crate::http) struct HealthModel {
    /// The model's public name.
    id: String,
    /// Its state: `unloaded`, `downloading`, `loading`, `ready` or
    /// `failed`.
    state: &'static str,
}

/// `GET /health`.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the registry's handlers take the request by value"
)]
fn health(gate: Arc<AppState>, request: Request) -> BoxFuture<'static, Response> {
    let let_in = request.extensions().get::<LetIn>() == Some(&LetIn(true));
    let entries: Vec<String> = gate
        .library
        .local_models()
        .iter()
        .map(|entry| entry.name.clone())
        .collect();
    let shown = gate.models.health_models(&entries);
    let mut body = Health {
        status: "ok",
        models: Vec::new(),
        hf_relay: gate.hf.relay_path(),
        version: let_in.then_some(env!("CARGO_PKG_VERSION")),
    };
    let mut used = serde_json::to_vec(&body).map_or(0, |bytes| bytes.len());
    for (id, state) in shown {
        let model = HealthModel { id, state };
        // The entry and the comma before it.
        let size = serde_json::to_vec(&model).map_or(usize::MAX, |bytes| bytes.len() + 1);
        if used.saturating_add(size) > BUDGET {
            break;
        }
        used += size;
        body.models.push(model);
    }
    now(json(
        StatusCode::OK,
        serde_json::to_vec(&body).unwrap_or_default(),
    ))
}
