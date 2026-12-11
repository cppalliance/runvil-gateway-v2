//! The page's types, made from the committed OpenAPI document
//! `docs/openapi.json` (E-2.5; PLAN-38A.md): `web/src/types/api.ts`, one
//! TypeScript type per named shape, `web/src/types/operations.ts`, one
//! per answer and request body (`api.ts` exports them all), and
//! `web/src/types/routes.ts`, the documented paths for each method.
//!
//! It accepts only the parts of JSON Schema that `schemars` writes for the
//! Gateway's types, and stops with a clear problem on anything else, so it
//! never writes a wrong type silently. Its output does not depend on the
//! order of the document's keys.

use std::fmt::Write as _;

use serde_json::{Map, Value};

/// The first line of each generated file.
pub(crate) const HEADER: &str =
    "// Made by `cargo xtask docs` from docs/openapi.json; do not edit by hand.\n";

/// The folder the generated files are in, under the repository root.
pub(crate) const FOLDER: &str = "web/src/types";

/// Where named shapes live in the document.
const DEFINITIONS: &str = "#/components/schemas/";

/// The settings schema's address (E-2.3): a reference to it is read as a
/// loose object, as the settings file was before it (decision 516).
const SETTINGS_SCHEMA: &str = "/admin/schema";

/// The JSON media types an answer may be sent as.
const JSON_MEDIA: [&str; 2] = ["application/json", "application/schema+json"];

/// The methods, in the order the files list them.
const METHODS: [&str; 5] = ["get", "post", "put", "patch", "delete"];

/// The keys a shape may have; anything else stops the generator.
const KNOWN_KEYS: &[&str] = &[
    "$ref",
    "additionalProperties",
    "anyOf",
    "const",
    "default",
    "description",
    "enum",
    "format",
    "items",
    "maxItems",
    "maximum",
    "minItems",
    "minimum",
    "oneOf",
    "properties",
    "required",
    "title",
    "type",
    "writeOnly",
];

/// The generated files: `(file name, text)`.
pub(crate) type Files = Vec<(&'static str, String)>;

/// Makes the files from `document`.
///
/// # Errors
///
/// When the document has a shape the generator does not know.
pub(crate) fn generate(document: &Value) -> Result<Files, String> {
    let (api_text, operations) = api(document)?;
    Ok(vec![
        ("api.ts", api_text),
        ("operations.ts", operations),
        ("routes.ts", routes(document)?),
    ])
}

/// `text` as a one-line doc comment, or nothing.
fn comment(text: Option<&Value>, indent: &str) -> String {
    match text.and_then(Value::as_str) {
        Some(text) if !text.is_empty() => {
            let text = text.replace("*/", "*\\/").replace('\n', " ");
            format!("{indent}/** {text} */\n")
        }
        _ => String::new(),
    }
}

/// `type`, in parentheses when it is a union.
fn wrapped(made: String) -> String {
    if made.contains(" | ") {
        format!("({made})")
    } else {
        made
    }
}

/// The members of a union, each once, joined.
fn union(members: Vec<String>) -> String {
    let mut unique: Vec<String> = Vec::new();
    for member in members {
        if !unique.contains(&member) {
            unique.push(member);
        }
    }
    unique.join(" | ")
}

/// The property names of an object shape: the required ones in their
/// order, then the rest by name.
fn ordered<'a>(properties: &'a Map<String, Value>, required: &[&'a str]) -> Vec<&'a str> {
    let mut names: Vec<&str> = required
        .iter()
        .copied()
        .filter(|name| properties.contains_key(*name))
        .collect();
    let mut rest: Vec<&str> = properties
        .keys()
        .map(String::as_str)
        .filter(|name| !required.contains(name))
        .collect();
    rest.sort_unstable();
    names.extend(rest);
    names
}

/// A property name as TypeScript writes it.
fn key(name: &str) -> String {
    let plain = name
        .chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if plain {
        name.to_owned()
    } else {
        Value::String(name.to_owned()).to_string()
    }
}

/// The fields of an object shape, one per line at `indent`.
fn fields(shape: &Map<String, Value>, at: &str, indent: &str) -> Result<String, String> {
    let empty = Map::new();
    let properties = match shape.get("properties") {
        Some(Value::Object(properties)) => properties,
        None => &empty,
        Some(_) => return Err(format!("{at}: `properties` is not an object")),
    };
    let required: Vec<&str> = match shape.get("required") {
        Some(Value::Array(names)) => names.iter().filter_map(Value::as_str).collect(),
        None => Vec::new(),
        Some(_) => return Err(format!("{at}: `required` is not a list")),
    };
    let mut text = String::new();
    for name in ordered(properties, &required) {
        let field = &properties[name];
        let made = type_of(field, &format!("{at}.{name}"))?;
        let optional = if required.contains(&name) { "" } else { "?" };
        writeln!(text, "{indent}{}{optional}: {made};", key(name))
            .map_err(|error| error.to_string())?;
    }
    Ok(text)
}

/// The TypeScript type of `schema`.
fn type_of(schema: &Value, at: &str) -> Result<String, String> {
    let shape = match schema {
        Value::Bool(true) => return Ok("unknown".to_owned()),
        Value::Object(shape) => shape,
        _ => {
            return Err(format!(
                "{at}: a shape the generator does not know: {schema}"
            ));
        }
    };
    if let Some(unknown) = shape.keys().find(|key| !KNOWN_KEYS.contains(&key.as_str())) {
        return Err(format!("{at}: the shape key `{unknown}` is not supported"));
    }
    if let Some(reference) = shape.get("$ref") {
        if reference.as_str() == Some(SETTINGS_SCHEMA) {
            return Ok("Record<string, unknown>".to_owned());
        }
        return match reference
            .as_str()
            .and_then(|text| text.strip_prefix(DEFINITIONS))
        {
            Some(name) => Ok(name.to_owned()),
            None => Err(format!(
                "{at}: the reference {reference} is not to a named shape"
            )),
        };
    }
    for choice in ["oneOf", "anyOf"] {
        if let Some(members) = shape.get(choice) {
            let Value::Array(members) = members else {
                return Err(format!("{at}: `{choice}` is not a list"));
            };
            let made: Result<Vec<String>, String> =
                members.iter().map(|member| type_of(member, at)).collect();
            return Ok(union(made?));
        }
    }
    if let Some(value) = shape.get("const") {
        return literal(value, at);
    }
    if let Some(values) = shape.get("enum") {
        let Value::Array(values) = values else {
            return Err(format!("{at}: `enum` is not a list"));
        };
        let made: Result<Vec<String>, String> =
            values.iter().map(|value| literal(value, at)).collect();
        return Ok(union(made?));
    }
    let kinds: Vec<&str> = match shape.get("type") {
        Some(Value::String(kind)) => vec![kind.as_str()],
        Some(Value::Array(kinds)) => kinds.iter().filter_map(Value::as_str).collect(),
        _ => return Err(format!("{at}: a shape with no `type`: {schema}")),
    };
    let made: Result<Vec<String>, String> = kinds
        .into_iter()
        .map(|kind| match kind {
            "string" => Ok("string".to_owned()),
            "integer" | "number" => Ok("number".to_owned()),
            "boolean" => Ok("boolean".to_owned()),
            "null" => Ok("null".to_owned()),
            "array" => match shape.get("items") {
                Some(items) => Ok(format!("{}[]", wrapped(type_of(items, at)?))),
                None => Ok("unknown[]".to_owned()),
            },
            "object" => object(shape, at),
            other => Err(format!("{at}: the type `{other}` is not supported")),
        })
        .collect();
    Ok(union(made?))
}

/// An object shape as an inline type.
fn object(shape: &Map<String, Value>, at: &str) -> Result<String, String> {
    if shape.contains_key("properties") {
        let inner = fields(shape, at, "")?;
        let inner: Vec<&str> = inner.lines().collect();
        return Ok(format!("{{ {} }}", inner.join(" ")));
    }
    match shape.get("additionalProperties") {
        None | Some(Value::Bool(true)) => Ok("Record<string, unknown>".to_owned()),
        Some(Value::Bool(false)) => Ok("Record<string, never>".to_owned()),
        Some(values) => Ok(format!("Record<string, {}>", type_of(values, at)?)),
    }
}

/// A fixed value as a TypeScript literal type.
fn literal(value: &Value, at: &str) -> Result<String, String> {
    match value {
        Value::String(_) | Value::Number(_) | Value::Bool(_) | Value::Null => Ok(value.to_string()),
        _ => Err(format!("{at}: the fixed value {value} is not supported")),
    }
}

/// `snake_case` as `PascalCase`.
fn pascal(name: &str) -> String {
    name.split('_')
        .map(|part| {
            let mut chars = part.chars();
            chars.next().map_or_else(String::new, |first| {
                first.to_ascii_uppercase().to_string() + chars.as_str()
            })
        })
        .collect()
}

/// The document's operations: `(method, path, operation)`, in path then
/// method order.
fn operations(document: &Value) -> Result<Vec<(&'static str, &str, &Value)>, String> {
    let Some(paths) = document.get("paths").and_then(Value::as_object) else {
        return Err("the document has no `paths`".to_owned());
    };
    let mut sorted: Vec<(&String, &Value)> = paths.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(b.0));
    let mut found = Vec::new();
    for (path, item) in sorted {
        for method in METHODS {
            if let Some(operation) = item.get(method) {
                found.push((method, path.as_str(), operation));
            }
        }
    }
    Ok(found)
}

/// The JSON shape of `holder`'s `content`, if it has one.
fn json_schema(holder: &Value) -> Option<&Value> {
    let content = holder.get("content")?;
    JSON_MEDIA
        .iter()
        .find_map(|media| content.get(*media))?
        .get("schema")
}

/// One named shape rendered as a TypeScript `interface` or `type`.
fn render_shape(name: &str, shape: &Value) -> Result<String, String> {
    let mut text = String::from("\n");
    text.push_str(&comment(shape.get("description"), ""));
    let is_record = shape.get("type") == Some(&Value::String("object".to_owned()))
        && shape.get("properties").is_some();
    if is_record {
        let Some(shape) = shape.as_object() else {
            return Err(format!("{name} is not an object"));
        };
        if let Some(unknown) = shape.keys().find(|key| !KNOWN_KEYS.contains(&key.as_str())) {
            return Err(format!(
                "{name}: the shape key `{unknown}` is not supported"
            ));
        }
        write!(
            text,
            "export interface {name} {{\n{}}}\n",
            fields(shape, name, "  ")?
        )
        .map_err(|error| error.to_string())?;
    } else {
        writeln!(text, "export type {name} = {};", type_of(shape, name)?)
            .map_err(|error| error.to_string())?;
    }
    Ok(text)
}

/// `api.ts`, each named shape, and `operations.ts`, each operation's
/// answer and body, exported from `api.ts` so the page imports from
/// `api.ts` alone.
fn api(document: &Value) -> Result<(String, String), String> {
    let Some(schemas) = document
        .pointer("/components/schemas")
        .and_then(Value::as_object)
    else {
        return Err("the document has no `components.schemas`".to_owned());
    };
    let mut names: Vec<&String> = schemas.keys().collect();
    names.sort();
    let mut api_text = String::from(HEADER);
    api_text.push_str(
        "// The Gateway's answers and request bodies (E-2.1), as TypeScript types;\n\
         // each operation's answer and body are in operations.ts, exported from here too.\n",
    );
    for name in &names {
        api_text.push_str(&render_shape(name, &schemas[name.as_str()])?);
    }
    let mut aliases = String::new();
    for (_, path, operation) in operations(document)? {
        let Some(id) = operation.get("operationId").and_then(Value::as_str) else {
            return Err(format!("{path}: an operation has no `operationId`"));
        };
        let answer = operation
            .get("responses")
            .and_then(Value::as_object)
            .and_then(|responses| {
                let mut statuses: Vec<&String> = responses
                    .keys()
                    .filter(|status| status.starts_with('2'))
                    .collect();
                statuses.sort();
                statuses
                    .into_iter()
                    .find_map(|status| json_schema(&responses[status.as_str()]))
            });
        if let Some(schema) = answer {
            writeln!(
                aliases,
                "export type {}Answer = {};",
                pascal(id),
                type_of(schema, id)?
            )
            .map_err(|error| error.to_string())?;
        }
        if let Some(schema) = operation.get("requestBody").and_then(json_schema) {
            writeln!(
                aliases,
                "export type {}Body = {};",
                pascal(id),
                type_of(schema, id)?
            )
            .map_err(|error| error.to_string())?;
        }
    }
    let used: Vec<&str> = names
        .into_iter()
        .map(String::as_str)
        .filter(|name| names_word(&aliases, name))
        .collect();
    let mut operations_text = String::from(HEADER);
    operations_text
        .push_str("// Each operation's answer when it works, and its request body (E-2.1).\n\n");
    if !used.is_empty() {
        writeln!(
            operations_text,
            "import type {{ {} }} from \"./api.ts\";\n",
            used.join(", ")
        )
        .map_err(|error| error.to_string())?;
    }
    operations_text.push_str(&aliases);
    api_text.push_str("\nexport * from \"./operations.ts\";\n");
    Ok((api_text, operations_text))
}

/// Whether `text` holds `name` as a whole word (not inside a longer name).
fn names_word(text: &str, name: &str) -> bool {
    let is_part = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '$';
    text.match_indices(name).any(|(at, _)| {
        let before = text.get(..at).and_then(|head| head.chars().next_back());
        let after = text
            .get(at + name.len()..)
            .and_then(|tail| tail.chars().next());
        !before.is_some_and(is_part) && !after.is_some_and(is_part)
    })
}

/// A documented path as a TypeScript type: each `{name}` any text.
fn path_type(path: &str) -> String {
    if !path.contains('{') {
        return Value::String(path.to_owned()).to_string();
    }
    let parts: Vec<String> = path
        .split('/')
        .map(|part| {
            if part.starts_with('{') && part.ends_with('}') {
                "${string}".to_owned()
            } else {
                part.to_owned()
            }
        })
        .collect();
    format!("`{}`", parts.join("/"))
}

/// `routes.ts`: the documented paths for each method.
fn routes(document: &Value) -> Result<String, String> {
    let mut by_method: Vec<(&str, Vec<String>)> = Vec::new();
    for (method, path, _) in operations(document)? {
        let upper = match method {
            "get" => "GET",
            "post" => "POST",
            "put" => "PUT",
            "patch" => "PATCH",
            _ => "DELETE",
        };
        match by_method.iter_mut().find(|(known, _)| *known == upper) {
            Some((_, paths)) => paths.push(path_type(path)),
            None => by_method.push((upper, vec![path_type(path)])),
        }
    }
    by_method.sort_by_key(|(method, _)| {
        METHODS
            .iter()
            .position(|known| known.eq_ignore_ascii_case(method))
    });
    let mut text = String::from(HEADER);
    text.push_str("\n/** The paths the Gateway documents for each method (E-2.5); the page calls only these. */\n");
    text.push_str("export interface Routes {\n");
    for (method, paths) in by_method {
        writeln!(text, "  {method}:").map_err(|error| error.to_string())?;
        let last = paths.len().saturating_sub(1);
        for (at, path) in paths.iter().enumerate() {
            let end = if at == last { ";" } else { "" };
            writeln!(text, "    | {path}{end}").map_err(|error| error.to_string())?;
        }
    }
    text.push_str(
        "}\n\n/** A method the Gateway documents. */\nexport type Method = keyof Routes;\n",
    );
    Ok(text)
}

#[cfg(test)]
#[path = "ts_gen-tests.rs"]
mod tests;
