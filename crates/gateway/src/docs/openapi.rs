//! Builds the OpenAPI 3.1 document (E-2.1) from the routes' descriptions
//! (E-2.2). The document names no address or port, so it is the same on
//! every computer; its keys come in a fixed order and it is written with
//! two-space indents, so the committed copy can be compared byte for byte.

use crate::auth::COOKIE_NAME;
use crate::http::error::envelope_schema;
use crate::http::registry::Access;
use crate::http::registry::Route;
use crate::http::registry::operation::Content;
use crate::http::registry::operation::Operation;
use crate::http::registry::operation::Parameter;
use schemars::SchemaGenerator;
use schemars::generate::SchemaSettings;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The document's own shape, for its description: any JSON object.
pub(crate) type Document = Map<String, Value>;

/// Where named shapes live in the document.
const DEFINITIONS: &str = "/components/schemas";

/// The methods in the order a path lists them.
const METHOD_ORDER: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/// The generators for answers (as sent) and request bodies (as read).
struct Generators {
    sent: SchemaGenerator,
    read: SchemaGenerator,
    /// The error envelope's shape (C-11.1).
    error: Value,
}

impl Generators {
    fn new() -> Self {
        let settings = SchemaSettings::draft2020_12().with(|settings| {
            settings.definitions_path = DEFINITIONS.into();
            settings.meta_schema = None;
        });
        let mut sent = settings.clone().for_serialize().into_generator();
        let error = envelope_schema(&mut sent).to_value();
        Self {
            sent,
            read: settings.for_deserialize().into_generator(),
            error,
        }
    }

    /// Every named shape, in name order; a name both generators gave
    /// different shapes is a problem.
    fn definitions(mut self) -> Result<Map<String, Value>, String> {
        let mut all: Vec<(String, Value)> = self.sent.take_definitions(true).into_iter().collect();
        for (name, shape) in self.read.take_definitions(true) {
            match all.iter().find(|(known, _)| *known == name) {
                Some((_, known)) if *known != shape => {
                    return Err(format!(
                        "the shape {name} differs between answers and request bodies"
                    ));
                }
                Some(_) => {}
                None => all.push((name, shape)),
            }
        }
        all.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(all.into_iter().collect())
    }
}

/// The document for `routes`, as text.
///
/// # Errors
///
/// When an example is not JSON, or two shapes share a name.
pub(crate) fn document(routes: &[Route]) -> Result<String, String> {
    let mut sorted: Vec<&Route> = routes.iter().collect();
    sorted.sort_by_key(|route| (route.pattern, method_rank(route.method)));
    let mut generators = Generators::new();
    let mut paths = Map::new();
    let mut tags = Vec::new();
    for route in sorted {
        let operation = operation(route, &mut generators)?;
        tags.push(route.doc.tag);
        let item = paths
            .entry(openapi_path(route.pattern))
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(item) = item {
            item.insert(route.method.to_ascii_lowercase(), operation);
        }
    }
    tags.sort_unstable();
    tags.dedup();
    let schemas = generators.definitions()?;
    let made = json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Runvil Gateway",
            "version": env!("CARGO_PKG_VERSION"),
            "description": "The Runvil Gateway's routes on this computer. Refusals and failures are the error envelope (ErrorEnvelope).",
        },
        "tags": tags.iter().map(|tag| json!({"name": tag.name()})).collect::<Vec<_>>(),
        "paths": paths,
        "components": {
            "schemas": schemas,
            "securitySchemes": {
                "bearer": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "The Gateway's key as `Authorization: Bearer <key>`.",
                },
                "api_key": {
                    "type": "apiKey",
                    "in": "header",
                    "name": "x-api-key",
                    "description": "The Gateway's key as `x-api-key: <key>`.",
                },
                "cookie": {
                    "type": "apiKey",
                    "in": "cookie",
                    "name": COOKIE_NAME,
                    "description": "The sign-in cookie `GET /auth` sets, on requests whose `Sec-Fetch-Site` is `same-origin` or `none`.",
                },
            },
        },
    });
    serde_json::to_string_pretty(&made).map_err(|problem| problem.to_string())
}

/// Where `method` comes in a path's list.
fn method_rank(method: &str) -> usize {
    METHOD_ORDER
        .iter()
        .position(|known| *known == method)
        .unwrap_or(METHOD_ORDER.len())
}

/// `pattern` as OpenAPI writes it: `{*rest}` becomes `{rest}`.
fn openapi_path(pattern: &str) -> String {
    pattern.replace("{*", "{")
}

/// `pattern`'s named pieces, with whether each is the rest of the path.
fn path_pieces(pattern: &str) -> Vec<(&str, bool)> {
    pattern
        .split('/')
        .filter_map(|part| part.strip_prefix('{')?.strip_suffix('}'))
        .map(|name| match name.strip_prefix('*') {
            Some(rest) => (rest, true),
            None => (name, false),
        })
        .collect()
}

/// Who may call a route, as OpenAPI's `security`.
fn security(access: Access) -> Value {
    let signed_in = [
        json!({"bearer": []}),
        json!({"api_key": []}),
        json!({"cookie": []}),
    ];
    match access {
        Access::Open | Access::ThisComputerRouteChecks => json!([]),
        Access::KeyOrCookie | Access::ThisComputerKeyOrCookie => json!(signed_in),
        Access::ThisComputerCookieOnly => json!([{"cookie": []}]),
        Access::ThisComputerNoKey | Access::KeyOrLoopbackTrust | Access::ThisComputerKeyless => {
            let mut all = vec![json!({})];
            all.extend(signed_in);
            Value::Array(all)
        }
    }
}

/// `text` as JSON, or a problem naming `what`.
fn example(text: &str, what: &str) -> Result<Value, String> {
    serde_json::from_str(text).map_err(|problem| format!("{what}'s example is not JSON: {problem}"))
}

/// One query parameter or request header, `place` being `query` or
/// `header`.
fn parameter(parameter: &Parameter, place: &str, generators: &mut Generators) -> Value {
    json!({
        "name": parameter.name,
        "in": place,
        "description": parameter.description,
        "required": parameter.required,
        "schema": (parameter.schema)(&mut generators.read),
        "example": parameter.example,
    })
}

/// A route's parameters: its path pieces, query fields and headers.
fn parameters(route: &Route, generators: &mut Generators) -> Vec<Value> {
    let doc = &route.doc;
    let mut parameters: Vec<Value> = path_pieces(route.pattern)
        .into_iter()
        .map(|(name, rest)| {
            let mut parameter = json!({
                "name": name,
                "in": "path",
                "required": true,
                "schema": {"type": "string"},
            });
            if rest {
                parameter["description"] = json!("The rest of the path; it may hold `/`.");
            }
            // The route's own words for it (E-2.2).
            if let Some(words) = doc.path.iter().find(|words| words.name == name) {
                parameter["description"] = json!(words.description);
                parameter["example"] = json!(words.example);
            }
            parameter
        })
        .collect();
    parameters.extend(
        doc.query
            .iter()
            .map(|one| parameter(one, "query", generators)),
    );
    parameters.extend(
        doc.headers
            .iter()
            .map(|one| parameter(one, "header", generators)),
    );
    parameters
}

/// One route's operation.
fn operation(route: &Route, generators: &mut Generators) -> Result<Value, String> {
    let doc: &Operation = &route.doc;
    let parameters = parameters(route, generators);
    let mut made = json!({
        "operationId": doc.id,
        "description": doc.description,
        "tags": [doc.tag.name()],
        "x-applies": doc.marks.applies.name(),
        "x-scope": route.scope.name(),
        "x-restart": doc.marks.restart,
        "x-destructive": doc.marks.destructive,
        "x-this-computer-only": !matches!(
            route.access,
            Access::Open | Access::KeyOrCookie | Access::KeyOrLoopbackTrust
        ),
        "security": security(route.access),
    });
    if !parameters.is_empty() {
        made["parameters"] = Value::Array(parameters);
    }
    if let Some(body) = &doc.body {
        made["requestBody"] = json!({
            "required": true,
            "content": {"application/json": {
                "schema": (body.schema)(&mut generators.read),
                "example": example(body.example, doc.id)?,
            }},
        });
    }
    let mut responses = Map::new();
    for answer in doc.answers {
        let mut made = json!({"description": answer.description});
        match answer.content {
            Content::Json {
                schema,
                example: text,
            } => {
                made["content"] = json!({"application/json": {
                    "schema": schema(&mut generators.sent),
                    "example": example(text, doc.id)?,
                }});
            }
            Content::JsonAs {
                media,
                schema,
                example: text,
            } => {
                let mut content = Map::new();
                content.insert(
                    media.to_owned(),
                    json!({"schema": schema(&mut generators.sent), "example": example(text, doc.id)?}),
                );
                made["content"] = Value::Object(content);
            }
            Content::Text { media, example } => {
                let mut content = Map::new();
                content.insert(
                    media.to_owned(),
                    json!({"schema": {"type": "string"}, "example": example}),
                );
                made["content"] = Value::Object(content);
            }
            Content::Empty => {}
        }
        // A second answer with the same status adds its body's media type.
        let status = answer.status.to_string();
        match (responses.get_mut(&status), made.get("content")) {
            (Some(Value::Object(known)), Some(Value::Object(more))) => {
                let mut content = match known.remove("content") {
                    Some(Value::Object(content)) => content,
                    _ => Map::new(),
                };
                content.extend(more.clone());
                known.insert("content".to_owned(), Value::Object(content));
                if let (Some(Value::String(said)), Some(Value::String(also))) =
                    (known.get_mut("description"), made.get("description"))
                {
                    said.push(' ');
                    said.push_str(also);
                }
            }
            _ => {
                responses.insert(status, made);
            }
        }
    }
    responses.insert(
        "default".to_owned(),
        json!({
            "description": "A refusal or failure: the error envelope (C-11.1).",
            "content": {"application/json": {"schema": generators.error}},
        }),
    );
    made["responses"] = Value::Object(responses);
    Ok(made)
}
