//! The keys in a staged edit: the Hugging Face token
//! (`hf.token`), the web search's key (`tools.web_search.api_key`) and each
//! connection's key (`endpoint.<id>.api_key`), as `GET /admin/config` shows
//! them and a program sends them back.
//!
//! - `"***"` keeps the current key. "Current" is the staged edit when one
//!   is staged (`gateway.toml.next` with the keys staged with it), else the
//!   file on disk with the saved keys: the file's value there (kept as
//!   written), else the saved key, kept as it is, even one that must be
//!   entered again. With none, or when
//!   the connection or web search section is not in the current settings
//!   at all (a saved key left behind by a hand edit is never handed on),
//!   it is a problem: `<setting>: there is no saved key to keep`.
//! - Text holding a `${NAME}` reference (a lone one, or inside other text:
//!   `sk-${X}`) is written to the file as written (only text the current
//!   settings already hold there: `super::references` refuses any other,
//!   and it is left out of the document too; D-147).
//! - Other text is a new key: saved encrypted in the staged store, and the
//!   file gets no value for it. Blank text is written as it is, and counts
//!   as no key.
//! - Left out or `null`: removed, from the file and the store.
//! - A connection, or the web search, whose
//!   `base_url` differs from the current one loses its key unless new text
//!   comes with it: `"***"` and a reference keep nothing across the change.
//! - A section the file on disk does not have that would be staged empty
//!   (it only held a saved key, as `GET /admin/config` shows one) is left
//!   out, so a read sent back unchanged stages nothing.
//!
//! The staged store is the whole store as it will be after the apply:
//! saved keys of settings the edit no longer has (a connection removed)
//! are dropped; the Gateway's own key and entries for settings this
//! Gateway does not know are kept as they are.

use crate::settings::problem::Place;
use crate::settings::problem::Problem;
use crate::settings::problem::Problems;
use crate::settings::stage::document::names_a_variable;
use crate::settings::view::STARS;
use crate::settings::view::json;
use crate::settings::view::label;
use gateway_secrets::HF_TOKEN;
use gateway_secrets::OWN_KEY;
use gateway_secrets::RawSecret as Raw;
use serde_json::Map;
use serde_json::Value;
use std::fmt;
use std::sync::OnceLock;
use toml::Table;
use toml::Value as Toml;
/// The setting of the web search's key.
const SEARCH_KEY: &str = "tools.web_search.api_key";

/// How to fix `"***"` with no key to keep.
const NO_KEY_HINT: &str = "Send the key itself, or leave the setting out to have none.";

/// A key of the staged store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::settings) enum Key {
    /// An entry kept as it is written.
    Kept(Raw),
    /// A new key for a setting, to be encrypted when staged. The text is
    /// never shown by `Debug`.
    New(String, Typed),
}

/// A key's text typed in a staged edit. Never shown by `Debug`.
#[derive(Clone, PartialEq, Eq)]
pub(in crate::settings) struct Typed(pub(in crate::settings) String);

impl fmt::Debug for Typed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Typed(<redacted>)")
    }
}

/// What the keys are now.
pub(in crate::settings) struct Current<'a> {
    /// `gateway.toml` as it is on disk now, as written.
    pub(in crate::settings) disk: &'a Table,
    /// The saved keys as applied.
    pub(in crate::settings) applied: &'a [Raw],
    /// The staged store, when keys are staged with the staged file.
    pub(in crate::settings) staged: Option<&'a [Raw]>,
    /// The staged `gateway.toml.next`, when an edit is staged.
    pub(in crate::settings) staged_file: Option<&'a Table>,
}

/// The staged edit's keys.
#[derive(Debug, Default, PartialEq, Eq)]
pub(in crate::settings) struct Plan {
    /// The staged store, in order.
    pub(in crate::settings) keys: Vec<Key>,
    /// The problems found (`"***"` with no key to keep).
    pub(in crate::settings) problems: Problems,
    /// Whether new text was given for the Hugging Face token.
    pub(in crate::settings) new_hf_token: bool,
    /// For an import, the settings whose `"***"` had no key to keep,
    /// staged without one.
    pub(in crate::settings) missing: Vec<String>,
}

/// One place a key may be in the document.
struct Slot<'a> {
    /// Its setting.
    setting: String,
    /// Where it is in the document sent.
    place: Place,
    /// The object holding it, sent.
    parent: &'a mut Map<String, Value>,
    /// The key's name there.
    key: &'static str,
    /// The current settings' value at the same place.
    current: Option<&'a Toml>,
    /// Whether the connection or section is in the current settings (always
    /// for the Hugging Face token).
    placed: bool,
    /// Whether its address differs from the current one.
    moved: bool,
    /// Whether the file on disk has it at the address sent (always for the
    /// Hugging Face token): an applied saved key is for that address.
    applied_here: bool,
}

/// The address (`base_url`) of `entry` as JSON, as [`address_sent`] makes
/// it comparable.
pub(super) fn address(entry: &Table) -> Option<Value> {
    let value = entry
        .get("base_url")
        .map(|value| json(value, &|t| t.to_owned()));
    address_sent(value.as_ref())
}

/// The address `value` sent as compared with the current one: text with
/// spaces around it and a trailing `/` removed (S-16.1, as the connect
/// route compares them, S-16.27), so only that is no change of address;
/// anything else as it is.
pub(super) fn address_sent(value: Option<&Value>) -> Option<Value> {
    value.map(|value| match value {
        Value::String(text) => Value::String(text.trim().trim_end_matches('/').to_owned()),
        other => other.clone(),
    })
}

/// The entries of the array of tables `name` in `table`, each with its
/// label (as `GET /admin/config` names them).
pub(super) fn labelled<'a>(table: &'a Table, name: &str) -> Vec<(String, &'a Table)> {
    table
        .get(name)
        .and_then(Toml::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, item)| {
            let entry = item.as_table()?;
            let named = label(
                entry.get("id").and_then(Toml::as_str),
                entry.get("name").and_then(Toml::as_str),
                index,
            );
            Some((named, entry))
        })
        .collect()
}

/// The table at `path` in `table`.
fn table_at<'a>(table: &'a Table, path: &[&str]) -> Option<&'a Table> {
    path.iter()
        .try_fold(table, |table, part| table.get(*part)?.as_table())
}

/// The slot for `key` in `parent`, whose current entry is `entry` and
/// entry on disk `on_disk` (with an address to compare when `addressed`).
fn slot<'a>(
    (setting, place): (String, Place),
    parent: &'a mut Map<String, Value>,
    key: &'static str,
    (entry, on_disk): (Option<&'a Table>, Option<&Table>),
    addressed: bool,
) -> Slot<'a> {
    let sent = address_sent(parent.get("base_url"));
    Slot {
        setting,
        place,
        current: entry.and_then(|entry| entry.get(key)),
        placed: entry.is_some(),
        moved: addressed && entry.is_some_and(|entry| address(entry) != sent),
        applied_here: !addressed || on_disk.is_some_and(|entry| address(entry) == sent),
        parent,
        key,
    }
}

/// An empty table, for the Hugging Face token's place when the current
/// settings have no `[hf]`.
fn no_table() -> &'static Table {
    static EMPTY: OnceLock<Table> = OnceLock::new();
    EMPTY.get_or_init(Table::new)
}

/// Every place a key may be in `config`, compared with the current
/// settings `current` and the file on disk `disk`.
fn slots<'a>(
    config: &'a mut Map<String, Value>,
    current: &'a Table,
    disk: &Table,
) -> Vec<Slot<'a>> {
    let mut found = Vec::new();
    let mut endpoints = None;
    let mut hf = None;
    let mut tools = None;
    for (name, value) in config.iter_mut() {
        match name.as_str() {
            "hf" => hf = value.as_object_mut(),
            "tools" => tools = value.as_object_mut(),
            "endpoint" => endpoints = value.as_array_mut(),
            _ => {}
        }
    }
    if let Some(parent) = hf {
        // The token has no address: its place is always there.
        let entry = table_at(current, &["hf"]).unwrap_or_else(|| no_table());
        found.push(slot(
            (HF_TOKEN.to_owned(), Place::key(&["hf", "token"])),
            parent,
            "token",
            (Some(entry), None),
            false,
        ));
    }
    if let Some(parent) = tools
        .and_then(|tools| tools.get_mut("web_search"))
        .and_then(Value::as_object_mut)
    {
        let entry = table_at(current, &["tools", "web_search"]);
        let on_disk = table_at(disk, &["tools", "web_search"]);
        let place = (entry, on_disk);
        let named = (SEARCH_KEY.to_owned(), Place::setting(SEARCH_KEY));
        found.push(slot(named, parent, "api_key", place, true));
    }
    let entries = labelled(current, "endpoint");
    let on_disk = labelled(disk, "endpoint");
    for (index, item) in endpoints.into_iter().flatten().enumerate() {
        let Some(parent) = item.as_object_mut() else {
            continue;
        };
        let named = label(
            parent.get("id").and_then(Value::as_str),
            parent.get("name").and_then(Value::as_str),
            index,
        );
        let entry = entries
            .iter()
            .find(|(had, _)| *had == named)
            .map(|(_, entry)| *entry);
        let disk_entry = on_disk
            .iter()
            .find(|(had, _)| *had == named)
            .map(|(_, entry)| *entry);
        let setting = (
            format!("endpoint.{named}.api_key"),
            Place::item("endpoint", index).then("api_key"),
        );
        found.push(slot(setting, parent, "api_key", (entry, disk_entry), true));
    }
    found
}

/// The saved key of `setting` in `keys`, the last when there are several.
fn find<'a>(keys: &'a [Raw], setting: &str) -> Option<&'a Raw> {
    keys.iter().rev().find(|raw| raw.setting() == setting)
}

/// Whether `setting` is a key this Gateway knows a place for in the
/// document (so a staged edit without that place removes it).
fn has_place(setting: &str) -> bool {
    setting == HF_TOKEN
        || setting == SEARCH_KEY
        || setting
            .strip_prefix("endpoint.")
            .is_some_and(|rest| rest.ends_with(".api_key"))
}

/// The key `"***"` keeps in `slot`, with `keys` the current saved keys;
/// the document is changed so the staged file keeps the current file's
/// value as written, or gets none. A problem when there is none to keep.
/// For an import (`missing` given), none to keep is no problem: the setting
/// is named in `missing` and staged without a key.
fn keep(
    slot: &mut Slot<'_>,
    keys: &[Raw],
    problems: &mut Problems,
    missing: Option<&mut Vec<String>>,
) -> Option<Key> {
    if slot.moved {
        // A new address: nothing is kept, and that is no problem; the key
        // shows as missing until it is entered again; an import lists it
        // (E-1.21: every key staged without a value).
        slot.parent.remove(slot.key);
        if let Some(missing) = missing {
            missing.push(slot.setting.clone());
        }
        return None;
    }
    let saved = find(keys, &slot.setting).cloned().map(Key::Kept);
    let written = slot
        .current
        .filter(|value| value.as_str().is_some_and(|text| !text.is_empty()));
    if let Some(value) = written {
        let value = json(value, &|t| t.to_owned());
        slot.parent.insert(slot.key.to_owned(), value);
        return saved;
    }
    slot.parent.remove(slot.key);
    if saved.is_none() || !slot.placed {
        if let Some(missing) = missing {
            missing.push(slot.setting.clone());
            return None;
        }
        problems.add(
            Problem::at(
                slot.place.clone(),
                format!("{}: there is no saved key to keep", slot.setting),
            )
            .hinted(NO_KEY_HINT),
        );
        return None;
    }
    saved
}

/// Removes from `config` each section the file on disk `disk` lacks that
/// is left empty: `[hf]`, `[tools.web_search]`, then `[tools]`.
fn drop_empty(config: &mut Map<String, Value>, disk: &Table) {
    let empty = |value: Option<&Value>| value.and_then(Value::as_object).is_some_and(Map::is_empty);
    if empty(config.get("hf")) && !disk.contains_key("hf") {
        config.remove("hf");
    }
    if let Some(tools) = config.get_mut("tools").and_then(Value::as_object_mut)
        && empty(tools.get("web_search"))
        && table_at(disk, &["tools", "web_search"]).is_none()
    {
        tools.remove("web_search");
    }
    if empty(config.get("tools")) && !disk.contains_key("tools") {
        config.remove("tools");
    }
}

/// Works out the keys of a staged edit from `config` (the document sent),
/// changing it into what the staged file holds: a new key or a kept saved
/// key leaves the file with no value; a kept file value is set back to the
/// value as written, so the file's own value is kept.
#[cfg(test)]
pub(in crate::settings) fn plan(config: &mut Map<String, Value>, current: &Current<'_>) -> Plan {
    plan_as(config, current, false)
}

/// The keys of a staged edit, worked out as the module says; for an import
/// when `import`: `"***"` with no key to
/// keep is then no problem but a key staged without a value, named in
/// [`Plan::missing`].
pub(in crate::settings) fn plan_as(
    config: &mut Map<String, Value>,
    current: &Current<'_>,
    import: bool,
) -> Plan {
    let mut plan = Plan::default();
    // The current settings: the staged edit when one is staged.
    let file = current.staged_file.unwrap_or(current.disk);
    let keys = match current.staged_file {
        Some(_) => current.staged.unwrap_or(current.applied),
        None => current.applied,
    };
    // A staged file whose staged keys are missing, unpaired or unreadable:
    // the applied keys stand in, each only for the address it was applied
    // with (the file on disk's).
    let applied_only = current.staged_file.is_some() && current.staged.is_none();
    // The decision for each setting with a place: its key in the staged
    // store, if any.
    let mut decided: Vec<(String, Option<Key>)> = Vec::new();
    for mut slot in slots(config, file, current.disk) {
        let keys = if applied_only && !slot.applied_here {
            &[]
        } else {
            keys
        };
        let sent = slot.parent.get(slot.key).cloned();
        let key = match sent {
            Some(Value::String(text)) if text == STARS => {
                let missing = import.then_some(&mut plan.missing);
                keep(&mut slot, keys, &mut plan.problems, missing)
            }
            Some(Value::String(text)) if names_a_variable(&text) => {
                let same = slot.current.and_then(Toml::as_str) == Some(text.as_str());
                if same && !slot.moved {
                    find(keys, &slot.setting).cloned().map(Key::Kept)
                } else {
                    // Moved, or new (`super::references` refuses it): never
                    // written, whatever else checks it.
                    slot.parent.remove(slot.key);
                    None
                }
            }
            Some(Value::String(text)) if text.trim().is_empty() => None,
            Some(Value::String(text)) => {
                slot.parent.remove(slot.key);
                plan.new_hf_token |= slot.setting == HF_TOKEN;
                Some(Key::New(slot.setting.clone(), Typed(text)))
            }
            None | Some(Value::Null) => {
                slot.parent.remove(slot.key);
                None
            }
            // Not text: the checks refuse it.
            Some(_) => None,
        };
        decided.retain(|(setting, _)| *setting != slot.setting);
        decided.push((slot.setting, key));
    }
    drop_empty(config, current.disk);
    // The current store's order first, then the keys new to it.
    for raw in keys {
        match decided
            .iter_mut()
            .find(|(setting, _)| setting == raw.setting())
        {
            Some((_, key)) => plan.keys.extend(key.take()),
            None if raw.setting() == OWN_KEY || !has_place(raw.setting()) => {
                plan.keys.push(Key::Kept(raw.clone()));
            }
            None => {}
        }
    }
    plan.keys
        .extend(decided.into_iter().filter_map(|(_, key)| key));
    plan
}

/// How to fix a header's `"***"` with no value to keep.
const NO_VALUE_HINT: &str = "Send the value itself, or leave the header out.";

/// Works out each `"***"` sent in `config` (the document sent) for a
/// header's value, against `current` (the staged file, else the file on
/// disk), and for a model's `env` value, against `disk` (the file on
/// disk); the problems found.
#[cfg(test)]
pub(in crate::settings) fn keep_hidden(
    config: &mut Map<String, Value>,
    current: &Table,
    disk: &Table,
) -> Problems {
    keep_as(config, current, disk, None)
}

/// The `"***"` values of headers and `env` worked out as the module says;
/// for an import, with `missing` given, a header's `"***"` with
/// no value to keep (none, or its connection's address changed) is no
/// problem: the header is left out and named in `missing`.
pub(in crate::settings) fn keep_as(
    config: &mut Map<String, Value>,
    current: &Table,
    disk: &Table,
    missing: Option<&mut Vec<String>>,
) -> Problems {
    let mut problems = Problems::default();
    headers(config, current, &mut problems, missing);
    env(config, disk);
    problems
}

/// An entry sent in an array of tables: its place, its label, the entry
/// itself, and the current entry with the same label.
type Sent<'a, 'b> = (usize, String, &'a mut Map<String, Value>, Option<&'b Table>);

/// The entries of the array of tables `list` in `config`, each with its
/// place and label, and the entry of `had` with the same label.
fn entries<'a, 'b>(
    config: &'a mut Map<String, Value>,
    list: &str,
    had: &'b Table,
) -> Vec<Sent<'a, 'b>> {
    let had = labelled(had, list);
    let Some(Value::Array(items)) = config.get_mut(list) else {
        return Vec::new();
    };
    items
        .iter_mut()
        .enumerate()
        .filter_map(|(index, item)| {
            let entry = item.as_object_mut()?;
            let named = label(
                entry.get("id").and_then(Value::as_str),
                entry.get("name").and_then(Value::as_str),
                index,
            );
            let before = had
                .iter()
                .find(|(label, _)| *label == named)
                .map(|(_, table)| *table);
            Some((index, named, entry, before))
        })
        .collect()
}

/// The table `key` of `entry`, when it is one.
fn table_of<'a>(entry: Option<&'a Table>, key: &str) -> Option<&'a Table> {
    entry?.get(key)?.as_table()
}

/// The names in `values` sent as `"***"`.
fn starred(values: &Map<String, Value>) -> Vec<String> {
    values
        .iter()
        .filter(|(_, value)| value.as_str() == Some(STARS))
        .map(|(name, _)| name.clone())
        .collect()
}

/// Each header's `"***"` in `config`, worked out against `current`.
/// For an import (`missing` given), a header with no value to keep is
/// named there instead of being a problem.
fn headers(
    config: &mut Map<String, Value>,
    current: &Table,
    problems: &mut Problems,
    mut missing: Option<&mut Vec<String>>,
) {
    for (index, named, entry, before) in entries(config, "endpoint", current) {
        let moved =
            before.is_some_and(|before| address(before) != address_sent(entry.get("base_url")));
        let had = table_of(before, "headers");
        let Some(Value::Object(sent)) = entry.get_mut("headers") else {
            continue;
        };
        for name in starred(sent) {
            let value = had
                .and_then(|had| had.get(&name))
                .and_then(Toml::as_str)
                .filter(|text| !text.is_empty());
            match value {
                Some(text) if !moved => {
                    sent.insert(name, Value::String(text.to_owned()));
                }
                _ => {
                    sent.remove(&name);
                    let setting = format!("endpoint.{named}.headers.{name}");
                    if let Some(missing) = missing.as_deref_mut() {
                        missing.push(setting);
                    } else if !moved {
                        let place = Place::item("endpoint", index).then("headers").then(&name);
                        let message = format!("{setting}: there is no saved value to keep");
                        problems.add(Problem::at(place, message).hinted(NO_VALUE_HINT));
                    }
                }
            }
        }
    }
}

/// Each `env` value's `"***"` in `config`, worked out against `disk`.
fn env(config: &mut Map<String, Value>, disk: &Table) {
    for (_, _, entry, before) in entries(config, "local_model", disk) {
        let had = table_of(before, "env");
        let Some(Value::Object(sent)) = entry.get_mut("env") else {
            continue;
        };
        for name in starred(sent) {
            if let Some(text) = had.and_then(|had| had.get(&name)).and_then(Toml::as_str) {
                sent.insert(name, Value::String(text.to_owned()));
            }
        }
    }
}

use crate::settings::stage::DOCUMENT;

/// How to fix new key text from such a key.
pub(in crate::settings) const HINT: &str = "Stage it without the key (\"***\" keeps the current one); the owner enters keys on the Settings page.";

/// Whether `value` is new key text.
fn new_text(value: &Value) -> bool {
    value.as_str().is_some_and(is_new_key)
}

/// Whether `text`, sent where a key goes, is new key text: not blank, not
/// `"***"` and not a `${NAME}` reference.
pub(in crate::settings) fn is_new_key(text: &str) -> bool {
    !text.trim().is_empty() && text != STARS && !names_a_variable(text)
}

/// The JSON Pointer (RFC 6901) to `parts` in the body, under the document.
fn pointer(parts: &[&str]) -> String {
    parts.iter().fold(DOCUMENT.to_owned(), |mut at, part| {
        at.push('/');
        at.push_str(&part.replace('~', "~0").replace('/', "~1"));
        at
    })
}

/// Where the document `sent` holds new key text, as pointers into the
/// body, in document order.
pub(in crate::settings) fn sent_keys(sent: &Map<String, Value>) -> Vec<String> {
    let at = |path: &[&str]| {
        let (last, parents) = path.split_last()?;
        let mut table = sent;
        for part in parents {
            table = table.get(*part)?.as_object()?;
        }
        table.get(*last)
    };
    let mut found: Vec<String> = [
        &["server", "api_key"][..],
        &["hf", "token"],
        &["tools", "web_search", "api_key"],
    ]
    .into_iter()
    .filter(|path| at(path).is_some_and(new_text))
    .map(pointer)
    .collect();
    let endpoints = sent.get("endpoint").and_then(Value::as_array);
    for (place, entry) in endpoints.into_iter().flatten().enumerate() {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let place = place.to_string();
        if entry.get("api_key").is_some_and(new_text) {
            found.push(pointer(&["endpoint", &place, "api_key"]));
        }
        let headers = entry.get("headers").and_then(Value::as_object);
        for (name, value) in headers.into_iter().flatten() {
            if new_text(value) {
                found.push(pointer(&["endpoint", &place, "headers", name]));
            }
        }
    }
    found
}

use crate::settings::stage::Refusal;

use gateway_secrets::SecretStore as Store;
/// How the new keys of a staging write are held.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Keys {
    /// Encrypted, to be written.
    Sealed,
    /// Stand-ins for a dry run: nothing encrypted, no key file made.
    StandIn,
}

/// The staged store for `keys`, new keys held as `how` says (encrypted,
/// S-2.13); `None` when it is the store as applied (`applied`), so no
/// staged store is written. A store that cannot be read is kept as it is:
/// keys cannot be staged over it.
pub(super) fn keys_to_stage(
    store: &Store,
    keys: &[Key],
    applied: &Result<Vec<Raw>, gateway_secrets::SecretsError>,
    how: Keys,
) -> Result<Option<Vec<Raw>>, Refusal> {
    let unchanged = match applied {
        Ok(applied) => {
            keys.len() == applied.len()
                && keys
                    .iter()
                    .zip(applied)
                    .all(|(key, had)| matches!(key, Key::Kept(raw) if raw == had))
        }
        Err(_) => keys.is_empty(),
    };
    if unchanged {
        return Ok(None);
    }
    if let Err(why) = applied {
        return Err(Refusal::NotWritten(format!(
            "{why}; it is kept as it is, so keys cannot be staged until it can be read"
        )));
    }
    // A dry run makes no key file: a damaged one refuses it as sealing
    // would.
    let new = keys.iter().any(|key| matches!(key, Key::New(..)));
    if let (Keys::StandIn, true, Some(why)) = (how, new, store.key_problem()) {
        return Err(Refusal::NotWritten(why));
    }
    keys.iter()
        .enumerate()
        .map(|(index, key)| match (key, how) {
            (Key::Kept(raw), _) => Ok(raw.clone()),
            (Key::New(setting, typed), Keys::Sealed) => store.seal(setting, &typed.0),
            (Key::New(setting, _), Keys::StandIn) => {
                Ok(Raw::stand_in(setting, &format!("dry-run-{index}")))
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
        .map_err(|e| Refusal::NotWritten(e.to_string()))
}

#[cfg(test)]
#[path = "secrets-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "secrets-hidden_values-tests.rs"]
mod hidden_values_tests;

#[cfg(test)]
#[path = "secrets-keys_sent-tests.rs"]
mod keys_sent_tests;
