//! Builds the settings schema (E-2.3): `gateway.toml` described in JSON
//! Schema 2020-12, in the JSON shape `GET /admin/config` shows as `config`
//! and `PUT /admin/config` takes, made from the same key lists the
//! Gateway checks the settings with ([`crate::settings::keys`]) and from
//! each setting's entry ([`crate::settings::view::entries`]).
//!
//! Each key has its type, its range or choices and its words; a key with
//! an entry has its fixed default (a default the Gateway works out, or
//! none, is said only in words: decision 514), `x-applies` (S-2.6's
//! values), `x-changeable: false` when only a hand edit changes it
//! (S-2.11) and `writeOnly: true` when it is a secret (S-2.12); a key kept
//! with no effect has `x-no-effect: true` (S-2.5, S-2.32). Keys come in
//! the spec's order and the schema names nothing of this computer, so it
//! is the same everywhere and the committed copy `docs/config.schema.json`
//! can be compared byte for byte (E-2.5).
//!
//! The entry lists (`[[local_model]]` and the rest) are arrays of objects
//! with their keys and the keys each entry must have. An entry's key has
//! its marks in the key list itself (its fixed default, secret, hand-edit
//! only), and its `x-applies` from the rule the review's rows use
//! (decision 517); a key of a table inside an entry takes its table's.

use crate::settings::keys::NAMES;
use crate::settings::keys::meaning;
use crate::settings::keys::shape;
use crate::settings::schema::Key;
use crate::settings::schema::Rule;
use crate::settings::schema::Shape;
use crate::settings::schema::VERSION;
use crate::settings::stage::review::entry_key_applies;
use crate::settings::view::entries::Builtin;
use crate::settings::view::entries::SETTINGS;
use crate::settings::view::entries::Setting;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
/// The media type the schema is sent with.
pub(crate) const MEDIA: &str = "application/schema+json";

/// JSON Schema 2020-12.
const DIALECT: &str = "https://json-schema.org/draft/2020-12/schema";

/// The schema, as JSON.
///
/// # Errors
///
/// When a key has no words, a key's own check has a shape that is not
/// JSON (decision 515), a default is not JSON, or a section's key carries
/// a mark its entry should give.
pub(crate) fn value() -> Result<Value, String> {
    let mut properties = Map::new();
    properties.insert(
        VERSION.to_owned(),
        json!({"type": "integer", "const": 0, "description": words(VERSION)?}),
    );
    for name in NAMES {
        let made = match shape(name) {
            Some(Shape::Section(keys)) => table(name, keys, words(name)?, Within::Section)?,
            Some(Shape::Entries { keys, required, .. }) => {
                let within = Within::Entry {
                    list: name,
                    table: None,
                };
                let mut items = table(name, keys, "", within)?;
                if let Value::Object(items) = &mut items {
                    items.remove("description");
                    items.insert("required".to_owned(), json!(required));
                }
                json!({"type": "array", "description": words(name)?, "items": items})
            }
            None => return Err(format!("[{name}] has no shape")),
        };
        properties.insert((*name).to_owned(), made);
    }
    Ok(json!({
        "$schema": DIALECT,
        "title": "gateway.toml",
        "description": "The Runvil Gateway's settings file, gateway.toml, as JSON in TOML's shape: sections as objects, lists of entries as arrays. get_config shows it as `config` and stage_config takes it; a secret shows as \"***\". x-applies says when a change takes effect, x-changeable false marks a setting changed only by editing the file, writeOnly a secret, and x-no-effect a key accepted and kept with no effect.",
        "type": "object",
        "properties": properties,
        "required": [VERSION],
        "additionalProperties": false,
    }))
}

/// The schema, as text with two-space indents.
///
/// # Errors
///
/// As [`value`].
pub(crate) fn schema() -> Result<String, String> {
    serde_json::to_string_pretty(&value()?).map_err(|problem| problem.to_string())
}

/// The words of the top-level name `name`.
fn words(name: &str) -> Result<&'static str, String> {
    meaning(name).ok_or_else(|| format!("[{name}] has no words"))
}

/// Where a key is: in a section, or in an entry of the list `list`
/// (inside its `table` when it is a table's key).
#[derive(Debug, Clone, Copy)]
enum Within<'a> {
    /// A section or a section's table.
    Section,
    /// An entry.
    Entry {
        /// The entry list's name.
        list: &'a str,
        /// The entry's key holding the table, for a table's key.
        table: Option<&'a str>,
    },
}

/// A section, entry or table named `name` (`<section>`, `<list>`, or
/// `<name>.<table>`) with `keys`, found `within`.
fn table(name: &str, keys: &[Key], words: &str, within: Within<'_>) -> Result<Value, String> {
    let mut properties = Map::new();
    for key in keys {
        let named = format!("{name}.{}", key.name);
        properties.insert(key.name.to_owned(), one(&named, key, within)?);
    }
    Ok(json!({
        "type": "object",
        "description": words,
        "properties": properties,
        "additionalProperties": false,
    }))
}

/// The key `key`, named `name` (`<section>.<key>`), found `within`.
fn one(name: &str, key: &Key, within: Within<'_>) -> Result<Value, String> {
    let words = key
        .meaning
        .ok_or_else(|| format!("{name} has no words (decision 513)"))?;
    if let Rule::Table(inner) = key.rule {
        let within = match within {
            Within::Entry { list, table: None } => Within::Entry {
                list,
                table: Some(key.name),
            },
            other => other,
        };
        return table(name, inner, words, within);
    }
    let mut made = kind(name, key.rule)?;
    made.insert("description".to_owned(), json!(words));
    if !key.used {
        made.insert("x-no-effect".to_owned(), json!(true));
        return Ok(Value::Object(made));
    }
    match within {
        Within::Section if key.default.is_some() || key.secret || key.by_hand => {
            return Err(format!(
                "{name}: a section's key takes its marks from its entry"
            ));
        }
        // The agent tools' switch (E-3.1) has no entry yet: its default and
        // when it takes effect are in its words.
        Within::Section => {
            if let Some(setting) = SETTINGS.iter().find(|setting| setting.name == name) {
                marks(&mut made, setting)?;
            }
        }
        Within::Entry { list, table } => {
            entry_marks(&mut made, name, key, (list, table.unwrap_or(key.name)))?;
        }
    }
    Ok(Value::Object(made))
}

/// Adds the default, `x-applies`, and the hand-edit and secret marks of
/// `key` (named `name`), the key `top` of an entry of `list` or inside
/// it, to `made`.
fn entry_marks(
    made: &mut Map<String, Value>,
    name: &str,
    key: &Key,
    (list, top): (&str, &str),
) -> Result<(), String> {
    if let Some(text) = key.default {
        let default: Value = serde_json::from_str(text)
            .map_err(|problem| format!("{name}'s default is not JSON: {problem}"))?;
        made.insert("default".to_owned(), default);
    }
    let applies = serde_json::to_value(entry_key_applies(list, Some(top)))
        .map_err(|problem| problem.to_string())?;
    made.insert("x-applies".to_owned(), applies);
    if key.by_hand {
        made.insert("x-changeable".to_owned(), json!(false));
    }
    if key.secret {
        made.insert("writeOnly".to_owned(), json!(true));
    }
    Ok(())
}

/// Adds `setting`'s default, `x-applies`, and its hand-edit and secret
/// marks to `made`.
fn marks(made: &mut Map<String, Value>, setting: &Setting) -> Result<(), String> {
    if let Builtin::Json(text) = setting.default {
        let default: Value = serde_json::from_str(text)
            .map_err(|problem| format!("{}'s default is not JSON: {problem}", setting.name))?;
        if !default.is_null() {
            made.insert("default".to_owned(), default);
        }
    }
    let applies = serde_json::to_value(setting.applies()).map_err(|problem| problem.to_string())?;
    made.insert("x-applies".to_owned(), applies);
    if setting.hand_edit {
        made.insert("x-changeable".to_owned(), json!(false));
    }
    if setting.secret {
        made.insert("writeOnly".to_owned(), json!(true));
    }
    Ok(())
}

/// The JSON shape of a value following `rule`, for the key `name`.
fn kind(name: &str, rule: Rule) -> Result<Map<String, Value>, String> {
    let made = match rule {
        Rule::Text => json!({"type": "string"}),
        Rule::Bool => json!({"type": "boolean"}),
        Rule::Whole(low, high) | Rule::Load(low, high) => {
            let mut made = json!({"type": "integer"});
            if low > i64::MIN {
                made["minimum"] = json!(low);
            }
            if high < i64::MAX {
                made["maximum"] = json!(high);
            }
            made
        }
        Rule::Number(low, high) => {
            let mut made = json!({"type": "number"});
            if low > f64::MIN {
                made["minimum"] = json!(low);
            }
            if high < f64::MAX {
                made["maximum"] = json!(high);
            }
            made
        }
        Rule::OneOf(allowed) => json!({"type": "string", "enum": allowed}),
        Rule::TextList => json!({"type": "array", "items": {"type": "string"}}),
        Rule::TextTable => json!({"type": "object", "additionalProperties": {"type": "string"}}),
        Rule::Custom(check) => serde_json::from_str(check.shape)
            .map_err(|problem| format!("{name}: its check's shape is not JSON: {problem}"))?,
        Rule::Table(_) => return Err(format!("{name}: a table has no single kind")),
    };
    match made {
        Value::Object(made) => Ok(made),
        _ => Err(format!("{name}: its shape is not an object")),
    }
}

#[cfg(test)]
#[path = "config_schema-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "config_schema-spec-tests.rs"]
mod spec_tests;
