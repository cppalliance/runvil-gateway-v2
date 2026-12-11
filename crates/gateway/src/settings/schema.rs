//! Every key the settings file may hold, and the check of each value's kind
//! and range (S-2.4, S-2.5, S-2.32): a key or section that neither the spec
//! nor the existing format names is a problem, and so is a value of the
//! wrong kind or out of its range. The keys themselves are listed in
//! [`super::keys`], each with its meaning, which the settings schema
//! (`GET /admin/schema`, E-2.3, [`crate::docs::config_schema`]) shows.
//!
//! A value found wrong, an unknown key and an entry missing a key it must
//! have are removed from the document after their problem is noted, so the
//! rest can still be read and every problem is reported at once. A key that
//! is accepted with no effect gives a note for the log (S-2.5).

use crate::settings::keys;
use crate::settings::problem::Kept;
use crate::settings::problem::Place;
use crate::settings::problem::Problems;
use toml::Table;
use toml::Value;
/// What a key's value must be.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Rule {
    /// Text.
    Text,
    /// `true` or `false`.
    Bool,
    /// A whole number from the first to the second, both included.
    Whole(i64, i64),
    /// A number (whole or not) from the first to the second.
    Number(f64, f64),
    /// One of these texts, exactly.
    OneOf(&'static [&'static str]),
    /// A list of text.
    TextList,
    /// A table whose values are text.
    TextTable,
    /// A table with these keys.
    Table(&'static [Key]),
    /// A load setting's whole number (S-11.2): its own two messages.
    Load(i64, i64),
    /// Checked by its own check.
    Custom(Check),
}

/// A key's own check, beside its value's JSON shape for the settings
/// schema (E-2.3).
#[derive(Debug, Clone, Copy)]
pub(crate) struct Check {
    /// Gives the problem's message (with `{at}` and `{key}` to fill in),
    /// if any.
    pub(crate) check: fn(&Value) -> Option<String>,
    /// The JSON shape of the values it accepts, as JSON Schema text
    /// (decision 515): a check cannot be made without one.
    pub(crate) shape: &'static str,
}

impl Check {
    /// The check `check`, accepting values of the JSON shape `shape`.
    pub(super) const fn new(check: fn(&Value) -> Option<String>, shape: &'static str) -> Self {
        Self { check, shape }
    }
}

/// One key a section or entry may hold.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Key {
    /// Its name.
    pub(crate) name: &'static str,
    /// What its value must be.
    pub(crate) rule: Rule,
    /// What it means, in the spec's words (decision 513), for the settings
    /// schema (E-2.3); every key has its words ([`described`] stops the
    /// build otherwise).
    pub(crate) meaning: Option<&'static str>,
    /// The spec's message for a value that breaks the rule, with `{at}`
    /// (the section or entry) and `{key}` to fill in; `None` gives the
    /// rule's own.
    pub(super) message: Option<&'static str>,
    /// Whether it has an effect; `false` for the keys S-2.32 accepts with
    /// none.
    pub(crate) used: bool,
    /// An entry's key only: the value it takes when left out, as JSON
    /// text, where the spec gives a fixed one (decision 514). A section's
    /// keys have theirs in their entries ([`super::view::entries`]).
    pub(crate) default: Option<&'static str>,
    /// An entry's key only: whether it is a secret (S-2.12).
    pub(crate) secret: bool,
    /// An entry's key only: whether only a hand edit changes it (S-11.24).
    pub(crate) by_hand: bool,
}

impl Key {
    /// The key `name`, whose value must follow `rule`.
    pub(super) const fn new(name: &'static str, rule: Rule) -> Self {
        Self {
            name,
            rule,
            meaning: None,
            message: None,
            used: true,
            default: None,
            secret: false,
            by_hand: false,
        }
    }

    /// The same key, meaning `meaning`.
    pub(super) const fn means(self, meaning: &'static str) -> Self {
        Self {
            meaning: Some(meaning),
            ..self
        }
    }

    /// The same key, with the spec's own message.
    pub(super) const fn said(self, message: &'static str) -> Self {
        Self {
            message: Some(message),
            ..self
        }
    }

    /// The same key, accepted with no effect (S-2.32).
    pub(super) const fn unused(self) -> Self {
        Self {
            used: false,
            ..self
        }
    }

    /// The same entry's key, taking the JSON value `default` when left
    /// out (decision 514).
    pub(super) const fn defaults_to(self, default: &'static str) -> Self {
        Self {
            default: Some(default),
            ..self
        }
    }

    /// The same entry's key, a secret (S-2.12).
    pub(super) const fn secret(self) -> Self {
        Self {
            secret: true,
            ..self
        }
    }

    /// The same entry's key, changed only by a hand edit (S-11.24).
    pub(super) const fn by_hand(self) -> Self {
        Self {
            by_hand: true,
            ..self
        }
    }
}

/// Whether every key of `keys`, and of the tables among them, has its
/// words (decision 513); checked when the program is built.
pub(super) const fn described(keys: &[Key]) -> bool {
    let mut at = 0;
    while at < keys.len() {
        let key = &keys[at];
        if key.meaning.is_none() {
            return false;
        }
        if let Rule::Table(inner) = key.rule
            && !described(inner)
        {
            return false;
        }
        at += 1;
    }
    true
}

/// How a top-level name is written.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Shape {
    /// A section, `[name]`.
    Section(&'static [Key]),
    /// A list of entries, `[[name]]`, each named by its key `label` and
    /// needing the keys `required`.
    Entries {
        /// The keys of each entry.
        keys: &'static [Key],
        /// The key that names an entry in messages.
        label: &'static str,
        /// The keys each entry must have.
        required: &'static [&'static str],
    },
}

/// The top-level key that must be 0 (S-2.5).
pub(crate) const VERSION: &str = "config-version";

/// Checks `document`, removing what is wrong, adding a problem for each
/// and a note for each key accepted with no effect; also where each entry
/// kept was in its list as sent.
pub(super) fn check(
    document: &mut Table,
    problems: &mut Problems,
    notes: &mut Vec<String>,
) -> Kept {
    let mut kept = Kept::default();
    let version = Place::key(&[VERSION]);
    match document.get(VERSION) {
        None => problems.at(version, format!("{VERSION} is missing (it must be 0)")),
        Some(Value::Integer(0)) => {}
        Some(_) => problems.at(version, format!("{VERSION} must be 0")),
    }
    let names: Vec<String> = document.keys().cloned().collect();
    for name in names.into_iter().filter(|name| name != VERSION) {
        let shape = keys::shape(&name);
        let at = Place::key(&[&name]);
        let fits = match (shape, document.get_mut(&name)) {
            (Some(Shape::Section(keys)), Some(Value::Table(table))) => {
                walk(table, keys, (&name, &at), "", (problems, notes));
                true
            }
            (Some(Shape::Section(_)), _) => {
                problems.at(at, format!("{name}: a table, written [{name}]"));
                false
            }
            (Some(Shape::Entries { .. }), Some(Value::Array(entries))) => {
                if let Some(shape) = shape {
                    walk_entries((&name, shape), entries, &mut kept, (problems, notes));
                }
                true
            }
            (Some(Shape::Entries { .. }), _) => {
                problems.at(
                    at,
                    format!("{name}: a list of entries, each written [[{name}]]"),
                );
                false
            }
            (None, _) => {
                problems.at(at, format!("unknown section [{name}]"));
                false
            }
        };
        if !fits {
            document.remove(&name);
        }
    }
    kept
}

/// Checks each entry of the list `name`, keeping only the entries that
/// are tables holding every key they must have, noting in `places` where
/// each kept one was.
fn walk_entries(
    (name, shape): (&str, Shape),
    entries: &mut Vec<Value>,
    places: &mut Kept,
    (problems, notes): (&mut Problems, &mut Vec<String>),
) {
    let Shape::Entries {
        keys,
        label,
        required,
    } = shape
    else {
        return;
    };
    let mut kept = Vec::new();
    for (index, entry) in std::mem::take(entries).into_iter().enumerate() {
        let place = Place::item(name, index);
        let Value::Table(mut table) = entry else {
            problems.at(place, format!("{name} #{}: a table", index + 1));
            continue;
        };
        let at = match table.get(label) {
            Some(Value::String(text)) => format!("{name} \"{text}\""),
            _ => format!("{name} #{}", index + 1),
        };
        walk(&mut table, keys, (&at, &place), "", (problems, notes));
        let missing: Vec<&str> = required
            .iter()
            .copied()
            .filter(|key| !table.contains_key(*key))
            .collect();
        for key in &missing {
            problems.at(place.clone().then(key), format!("{at}: {key} is missing"));
        }
        if missing.is_empty() {
            places.keep(name, index);
            kept.push(Value::Table(table));
        }
    }
    *entries = kept;
}

/// Checks the keys of `table` (in the section or entry `at`, found at
/// `place`, under the key path `prefix`) against `keys`.
fn walk(
    table: &mut Table,
    keys: &[Key],
    (at, place): (&str, &Place),
    prefix: &str,
    (problems, notes): (&mut Problems, &mut Vec<String>),
) {
    let names: Vec<String> = table.keys().cloned().collect();
    for name in names {
        let shown = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        let fill = |message: &str| message.replace("{at}", at).replace("{key}", &shown);
        let here = place.clone().then(&name);
        let Some(key) = keys.iter().find(|key| key.name == name) else {
            problems.at(here, format!("unknown setting {at}.{shown}"));
            table.remove(&name);
            continue;
        };
        let Some(value) = table.get_mut(&name) else {
            continue;
        };
        let fault = match (key.rule, value) {
            (Rule::Table(inner), Value::Table(inner_table)) => {
                walk(inner_table, inner, (at, &here), &shown, (problems, notes));
                None
            }
            (rule, value) => fault(rule, value),
        };
        match fault {
            Some(Fault::Kind(message)) => {
                problems.at(here, fill(key.message.unwrap_or(&message)));
                table.remove(&name);
            }
            Some(Fault::Own(message)) => {
                problems.at(here, fill(&message));
                table.remove(&name);
            }
            None if !key.used => {
                notes.push(fill(
                    "{at}.{key} is accepted but has no effect in this Gateway",
                ));
            }
            None => {}
        }
    }
}

/// What is wrong with a value.
enum Fault {
    /// It breaks its rule: the rule's message, unless the key has its own.
    Kind(String),
    /// A message of its own, used as it is.
    Own(String),
}

/// What is wrong with `value` by `rule`, if anything.
fn fault(rule: Rule, value: &Value) -> Option<Fault> {
    let wrong = |expected: String| Some(Fault::Kind(format!("{{at}}.{{key}}: {expected}")));
    match (rule, value) {
        (Rule::Text, Value::String(_))
        | (Rule::Bool, Value::Boolean(_))
        | (Rule::Table(_), Value::Table(_)) => None,
        (Rule::Text, _) => wrong("text".to_owned()),
        (Rule::Bool, _) => wrong("true or false".to_owned()),
        (Rule::Table(_), _) => wrong("a table".to_owned()),
        (Rule::Whole(low, high), value) => match value {
            Value::Integer(number) if (low..=high).contains(number) => None,
            _ => wrong(whole_range(low, high)),
        },
        (Rule::Number(low, high), value) => match number(value) {
            Some(number) if number >= low && number <= high => None,
            _ => wrong(format!("a number from {low} to {high}")),
        },
        (Rule::OneOf(allowed), value) => match value {
            Value::String(text) if allowed.contains(&text.as_str()) => None,
            _ => wrong(format!("one of {}", allowed.join(", "))),
        },
        (Rule::TextList, Value::Array(items)) if items.iter().all(Value::is_str) => None,
        (Rule::TextList, _) => wrong("a list of text".to_owned()),
        (Rule::TextTable, Value::Table(table)) if table.values().all(Value::is_str) => None,
        (Rule::TextTable, _) => wrong("a table of text values".to_owned()),
        (Rule::Load(low, high), value) => match value {
            Value::Integer(number) if (low..=high).contains(number) => None,
            Value::Boolean(_) => Some(Fault::Own(
                "{at}: `{key}`: Expected a number, got a boolean.".to_owned(),
            )),
            _ => Some(Fault::Own(format!(
                "{{at}}: `{{key}}` must be a whole number from {low} to {high}"
            ))),
        },
        (Rule::Custom(check), value) => (check.check)(value).map(Fault::Own),
    }
}

/// `value` as a number, whole or not; `None` when it is not one or not
/// finite.
pub(super) fn number(value: &Value) -> Option<f64> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a whole number is compared as a number only against small ranges"
    )]
    let number = match value {
        Value::Integer(whole) => *whole as f64,
        Value::Float(number) => *number,
        _ => return None,
    };
    number.is_finite().then_some(number)
}

/// How a whole-number range is said.
fn whole_range(low: i64, high: i64) -> String {
    match (low, high) {
        (i64::MIN, i64::MAX) => "a whole number".to_owned(),
        (low, i64::MAX) => format!("a whole number, {low} or more"),
        (low, high) => format!("a whole number from {low} to {high}"),
    }
}
