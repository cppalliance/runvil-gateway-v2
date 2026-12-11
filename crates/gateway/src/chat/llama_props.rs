//! `GET /props` and `GET /props/` (S-4.11): the model server's `/props`
//! for one local model, chosen by S-4.1 from the `model` query parameter
//! (exact or public name, S-9.11). The model server is asked without the
//! query string; a model that is not loaded answers as chat does today
//! (the conductor's ruling 4 of feature 14). A 200 answer that is a JSON
//! object is changed ([`rewrite`]); any other answer passes on as S-4.2
//! and S-4.18 say. It takes no request slot.

use crate::chat::Ask;
use crate::chat::held;
use crate::chat::llama_routes::local_model;
use crate::chat::llama_routes::model_asked;
use crate::chat::relayed;
use crate::chat::upstream::transport;
use crate::http::Gate;
use crate::http::error::ApiError;
use crate::http::registry::Credential;
use crate::library::hide::public_name;
use crate::library::names::Forms;
use axum::body::Body;
use axum::extract::Request;
use axum::http::HeaderValue;
use axum::http::StatusCode;
use axum::http::header::CONTENT_LENGTH;
use axum::http::header::CONTENT_TYPE;
use axum::response::Response;
use serde_json::Map;
use serde_json::Value;
/// The most of a `/props` answer that is read to be changed, in bytes.
const PROPS_LIMIT: usize = 16 * 1024 * 1024;

/// Answers `GET /props`.
pub(in crate::chat) async fn props(gate: &Gate, request: Request) -> Response {
    let credential = request.extensions().get::<Credential>().copied();
    let query = request.uri().query().unwrap_or_default().to_owned();
    answer(gate, credential, &query)
        .await
        .unwrap_or_else(ApiError::into_response)
}

/// The answer for the query `query`, let in by `credential`.
async fn answer(
    gate: &Gate,
    credential: Option<Credential>,
    query: &str,
) -> Result<Response, ApiError> {
    let mut asked = Map::new();
    if let Some(model) = model_asked(query) {
        asked.insert("model".to_owned(), Value::String(model));
    }
    let name = local_model(gate, credential, &asked, (Forms::Plain, false))?;
    // In progress while it runs (S-4.2, S-10.10).
    let in_progress = gate.models.request(&name);
    let response = relayed(gate, &name, Ask::Get("/props")).await?;
    let response = changed(gate, &name, response).await?;
    Ok(held(response, in_progress))
}

/// `response` from `name`'s model server, its body changed when it is a
/// 200 JSON object.
async fn changed(gate: &Gate, name: &str, response: Response) -> Result<Response, ApiError> {
    if response.status() != StatusCode::OK {
        return Ok(response);
    }
    let shown = public_name(name);
    let (mut parts, body) = response.into_parts();
    let bytes = axum::body::to_bytes(body, PROPS_LIMIT)
        .await
        .map_err(|error| {
            transport(
                &format!("llama-server for model {shown}"),
                &error.to_string(),
            )
        })?;
    let Ok(Value::Object(mut props)) = serde_json::from_slice::<Value>(&bytes) else {
        return Ok(Response::from_parts(parts, Body::from(bytes)));
    };
    let (context, slots) = gate
        .models
        .serving()
        .into_iter()
        .find(|(serving, ..)| serving == name)
        .map_or((None, 1), |(_, context, slots)| (context, slots));
    rewrite(&mut props, &shown, context, slots);
    let body = serde_json::to_vec(&props).unwrap_or_default();
    parts
        .headers
        .insert(CONTENT_LENGTH, HeaderValue::from(body.len()));
    parts
        .headers
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    Ok(Response::from_parts(parts, Body::from(body)))
}

/// Changes `props` for the model `name` (its public name), whose model
/// server runs with `context` and `slots` request slots (S-4.11): never a
/// file path, nothing of the model server's own page, its routes as the
/// Gateway serves them, the context and slots when missing, and the
/// Gateway's version. Every other field is kept where it was.
pub(in crate::chat) fn rewrite(
    props: &mut Map<String, Value>,
    name: &str,
    context: Option<u32>,
    slots: u32,
) {
    props.insert("model_path".to_owned(), Value::String(name.to_owned()));
    for field in ["ui", "ui_settings", "cors_proxy_enabled"] {
        props.shift_remove(field);
    }
    props.insert("endpoint_props".to_owned(), Value::Bool(false));
    for field in ["endpoint_slots", "endpoint_metrics"] {
        let on = props.get(field) == Some(&Value::Bool(true));
        props.insert(field.to_owned(), Value::Bool(on));
    }
    let settings = props
        .entry("default_generation_settings")
        .or_insert_with(|| Value::Object(Map::new()));
    if let (Value::Object(settings), Some(context)) = (settings, context) {
        settings
            .entry("n_ctx")
            .or_insert_with(|| Value::from(context));
    }
    props
        .entry("total_slots")
        .or_insert_with(|| Value::from(slots));
    props
        .entry("chat_template")
        .or_insert_with(|| Value::String(String::new()));
    props.insert(
        "build_info".to_owned(),
        Value::String(format!("runvil-gateway/{}", env!("CARGO_PKG_VERSION"))),
    );
}
