//! A staged edit's settings file (S-2.7): the JSON document sent, in the
//! shape `GET /admin/config` gives (sections as objects, arrays of tables
//! as arrays), written over `gateway.toml` as it is on disk now so its
//! layout survives (S-2.9 b, E-1.22). A value the edit leaves as it is
//! keeps its spelling, comment and place; a changed value keeps the
//! comment beside it; a removed key goes with its line; a new key goes at
//! the end of its section, and a new section in S-2.1's order. The entries
//! of an array of tables are matched by their `id` or `name` (else their
//! place), so editing one keeps the others' comments. A value is "left as
//! it is" when the file's value, shown as `GET /admin/config` shows it
//! (a key as `"***"`), equals the one sent; `null` leaves a key out.

use crate::settings::view as config;
use crate::settings::view::Values;
use serde_json::Map;
use serde_json::Value as Json;
use toml_edit::Array;
use toml_edit::ArrayOfTables;
use toml_edit::DocumentMut;
use toml_edit::InlineTable;
use toml_edit::Item;
use toml_edit::Table;
use toml_edit::TableLike;
use toml_edit::Value;
/// The top-level sections in the order S-2.1 gives for a section an apply
/// adds.
const ORDER: &[&str] = &[
    "server",
    "timeouts",
    "local",
    "downloads",
    "hf",
    "tools",
    "stt",
    "ui",
    "workshop",
    "dominion",
    "endpoint",
    "model",
    "local_model",
    "alias",
    "stt_model",
    "profile",
];

/// The text of `on_disk` (a settings file's text) changed into `wanted`;
/// why, when `on_disk` is not TOML.
pub(crate) fn merged(on_disk: &str, wanted: &Map<String, Json>) -> Result<String, String> {
    let mut document: DocumentMut = on_disk
        .parse()
        .map_err(|_| "the settings file on disk is not valid TOML".to_owned())?;
    let before: Vec<String> = document
        .as_table()
        .iter()
        .map(|(key, _)| key.to_owned())
        .collect();
    merge(document.as_table_mut(), wanted, true);
    place_new_sections(document.as_table_mut(), &before);
    Ok(document.to_string())
}

/// `item` as a plain TOML value, for comparing.
fn plain(item: &Item) -> Option<toml::Value> {
    match item {
        Item::None => None,
        Item::Value(value) => Some(plain_value(value)),
        Item::Table(table) => Some(plain_table(table)),
        Item::ArrayOfTables(tables) => Some(toml::Value::Array(
            tables.iter().map(|table| plain_table(table)).collect(),
        )),
    }
}

/// `table` as a plain TOML table value.
fn plain_table(table: &dyn TableLike) -> toml::Value {
    toml::Value::Table(
        table
            .iter()
            .filter_map(|(key, item)| Some((key.to_owned(), plain(item)?)))
            .collect(),
    )
}

/// `value` as a plain TOML value.
fn plain_value(value: &Value) -> toml::Value {
    match value {
        Value::String(text) => toml::Value::String(text.value().clone()),
        Value::Integer(number) => toml::Value::Integer(*number.value()),
        Value::Float(number) => toml::Value::Float(*number.value()),
        Value::Boolean(switch) => toml::Value::Boolean(*switch.value()),
        Value::Datetime(when) => toml::Value::Datetime(*when.value()),
        Value::Array(items) => toml::Value::Array(items.iter().map(plain_value).collect()),
        Value::InlineTable(table) => plain_table(table),
    }
}

/// `item`, the value of `key`, as `GET /admin/config` shows it, but for
/// the values of `headers` and `env`, compared as written: a `"***"`
/// sent for one of them is worked out before (`hidden_values`).
fn shown(key: &str, item: &Item) -> Option<Json> {
    let mut one = toml::Table::new();
    one.insert(key.to_owned(), plain(item)?);
    config::object_as(&one, &|text| text.to_owned(), Values::Written).remove(key)
}

/// `item` as JSON with its keys as written (not hidden), for comparing with
/// a kept key the document carries as written.
fn written(item: &Item) -> Option<Json> {
    plain(item).map(|value| config::json_as(&value, &|text| text.to_owned(), Values::Written))
}

/// Changes `table` into `wanted`: keys not wanted (or `null`) are removed,
/// those left as they are kept untouched, others changed or added. New
/// objects become `[tables]` when `standard` (in the file's top level and
/// its sections), else inline tables.
fn merge(table: &mut dyn TableLike, wanted: &Map<String, Json>, standard: bool) {
    let gone: Vec<String> = table
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| wanted.get(key).is_none_or(Json::is_null))
        .collect();
    for key in gone {
        table.remove(&key);
    }
    for (key, value) in wanted {
        if value.is_null() {
            continue;
        }
        match table.get_mut(key) {
            Some(item)
                if shown(key, item).as_ref() == Some(value)
                    || written(item).as_ref() == Some(value) => {}
            Some(item) => change(item, value, standard),
            None => {
                table.insert(key, new_item(value, standard));
            }
        }
    }
}

/// Changes `item` into `wanted`, keeping what can be kept: a table or an
/// array of tables is merged, and so is a list of inline tables; a value
/// keeps its decoration (the spaces and comment around it).
fn change(item: &mut Item, wanted: &Json, standard: bool) {
    match (item, wanted) {
        (Item::Table(table), Json::Object(object)) => merge(table, object, standard),
        (Item::Value(Value::InlineTable(table)), Json::Object(object)) => {
            merge(table, object, false);
        }
        (Item::ArrayOfTables(tables), Json::Array(items)) if all_objects(items) => {
            merge_entries(tables, items);
        }
        (Item::Value(Value::Array(array)), Json::Array(items)) => merge_inline(array, items),
        (Item::Value(old), wanted) => {
            if let Some(mut new) = value(wanted) {
                *new.decor_mut() = old.decor().clone();
                *old = new;
            }
        }
        (item, wanted) => *item = new_item(wanted, standard),
    }
}

/// Whether `items` is a list of objects with at least one.
fn all_objects(items: &[Json]) -> bool {
    !items.is_empty() && items.iter().all(Json::is_object)
}

/// How an entry is matched: its `id`, else its `name`.
fn entry_label<'a>(id: Option<&'a str>, name: Option<&'a str>) -> Option<&'a str> {
    id.or(name)
}

/// What an entry already there is, for matching.
enum Had {
    /// A table with this label.
    Labelled(String),
    /// A table with no label.
    Unlabelled,
    /// Not a table.
    Other,
}

impl Had {
    /// What the table `table` is.
    fn table(table: &dyn TableLike) -> Self {
        label_of(table).map_or(Self::Unlabelled, Self::Labelled)
    }
}

/// For each entry of `wanted`, the place in `old` of the entry it is:
/// the same label, else, with neither labelled, the same place; `None`
/// for a new one.
fn matched(old: &[Had], wanted: &[Json]) -> Vec<Option<usize>> {
    let mut used = vec![false; old.len()];
    wanted
        .iter()
        .enumerate()
        .map(|(place, item)| {
            let object = item.as_object()?;
            let label = entry_label(
                object.get("id").and_then(Json::as_str),
                object.get("name").and_then(Json::as_str),
            );
            let found = old.iter().enumerate().position(|(index, had)| {
                !used[index]
                    && match (label, had) {
                        (Some(wanted), Had::Labelled(had)) => wanted == had,
                        (None, Had::Unlabelled) => index == place,
                        _ => false,
                    }
            })?;
            used[found] = true;
            Some(found)
        })
        .collect()
}

/// The label of the table `table`.
fn label_of(table: &dyn TableLike) -> Option<String> {
    let text = |key| table.get(key).and_then(Item::as_str);
    entry_label(text("id"), text("name")).map(str::to_owned)
}

/// Changes the entries `tables` into `wanted`, in `wanted`'s order: an
/// entry matched ([`matched`]) is merged, keeping its comments; others are
/// new. When the order changes, the entries take the places the old ones
/// had, in the new order, and the tables inside each follow their entry.
fn merge_entries(tables: &mut ArrayOfTables, wanted: &[Json]) {
    let old: Vec<Table> = tables.iter().cloned().collect();
    let labels: Vec<Had> = old.iter().map(|table| Had::table(table)).collect();
    let found = matched(&labels, wanted);
    let mut entries = Vec::new();
    for (item, at) in wanted.iter().zip(&found) {
        let Some(object) = item.as_object() else {
            continue;
        };
        let table = match at {
            Some(index) => {
                let mut table = old[*index].clone();
                merge(&mut table, object, false);
                table
            }
            None => new_table(object, false),
        };
        entries.push(table);
    }
    let kept: Vec<usize> = found.iter().flatten().copied().collect();
    if kept.windows(2).any(|pair| pair[0] > pair[1]) {
        let mut places: Vec<isize> = old.iter().filter_map(Table::position).collect();
        places.sort_unstable();
        for (index, table) in entries.iter_mut().enumerate() {
            table.set_position(places.get(index).copied());
            follow(table);
        }
    }
    tables.clear();
    for table in entries {
        tables.push(table);
    }
}

/// Lets every table and array of tables inside `table`, at any depth, be
/// written right after it, so each stays with its entry.
fn follow(table: &mut Table) {
    for (_, item) in table.iter_mut() {
        match item {
            Item::Table(inner) => {
                inner.set_position(None);
                follow(inner);
            }
            Item::ArrayOfTables(inner) => {
                for entry in inner.iter_mut() {
                    entry.set_position(None);
                    follow(entry);
                }
            }
            _ => {}
        }
    }
}

/// Changes the inline list `array` into `wanted`, in `wanted`'s order: an
/// inline table matched ([`matched`]) is merged, keeping its keys as
/// written (a key kept as `"***"` stays the file's own); an item left as
/// it is at its place is kept; others are new.
fn merge_inline(array: &mut Array, wanted: &[Json]) {
    let old: Vec<Value> = array.iter().cloned().collect();
    let labels: Vec<Had> = old
        .iter()
        .map(|item| {
            item.as_inline_table()
                .map_or(Had::Other, |table| Had::table(table))
        })
        .collect();
    let found = matched(&labels, wanted);
    let mut items = Vec::new();
    for (place, (item, at)) in wanted.iter().zip(&found).enumerate() {
        let new = match (at, item) {
            (Some(index), Json::Object(object)) => {
                let mut kept = old[*index].clone();
                if let Value::InlineTable(table) = &mut kept {
                    merge(table, object, false);
                }
                Some(kept)
            }
            _ => match old.get(place) {
                Some(had) if Some(item) == written(&Item::Value(had.clone())).as_ref() => {
                    Some(had.clone())
                }
                _ => value(item),
            },
        };
        items.extend(new);
    }
    array.clear();
    for item in items {
        array.push_formatted(item);
    }
}

/// A new item for `wanted`: an object is a `[table]` when `standard`, a
/// list of objects an array of tables when `standard`, others values.
fn new_item(wanted: &Json, standard: bool) -> Item {
    match wanted {
        Json::Object(object) if standard => Item::Table(new_table(object, true)),
        Json::Array(items) if standard && all_objects(items) => {
            let mut tables = ArrayOfTables::new();
            for object in items.iter().filter_map(Json::as_object) {
                tables.push(new_table(object, false));
            }
            Item::ArrayOfTables(tables)
        }
        other => value(other).map_or(Item::None, Item::Value),
    }
}

/// A new table holding `object`; its objects are tables too when
/// `standard`. A table holding only tables writes no header of its own.
fn new_table(object: &Map<String, Json>, standard: bool) -> Table {
    let mut table = Table::new();
    merge(&mut table, object, standard);
    let only_tables = !table.is_empty() && table.iter().all(|(_, item)| item.is_table());
    table.set_implicit(only_tables);
    table
}

/// `wanted` as a TOML value; `None` for `null` (TOML has none). A number
/// is whole when JSON gives a whole number that fits, else a float.
fn value(wanted: &Json) -> Option<Value> {
    Some(match wanted {
        Json::Null => return None,
        Json::Bool(switch) => Value::from(*switch),
        Json::Number(number) => match number.as_i64() {
            Some(whole) => Value::from(whole),
            None => Value::from(number.as_f64().unwrap_or(f64::NAN)),
        },
        Json::String(text) => Value::from(text.as_str()),
        Json::Array(items) => Value::Array(items.iter().filter_map(value).collect::<Array>()),
        Json::Object(object) => {
            let mut table = InlineTable::new();
            merge(&mut table, object, false);
            Value::InlineTable(table)
        }
    })
}

/// The place in the document of the top-level `item` (its last entry's,
/// for an array of tables); `None` for a value.
fn position(item: &Item) -> Option<isize> {
    match item {
        Item::Table(table) => table.position(),
        Item::ArrayOfTables(tables) => tables.iter().filter_map(Table::position).max(),
        _ => None,
    }
}

/// Places each top-level section added (not in `before`) in S-2.1's order:
/// just after the last section there that S-2.1 puts before it, else
/// before them all. A section S-2.1 does not name stays at the end.
fn place_new_sections(root: &mut Table, before: &[String]) {
    let rank = |name: &str| ORDER.iter().position(|known| *known == name);
    let placed: Vec<(usize, isize)> = before
        .iter()
        .filter_map(|name| Some((rank(name)?, position(root.get(name)?)?)))
        .collect();
    let first = placed.iter().map(|(_, at)| *at).min();
    let added: Vec<String> = root
        .iter()
        .map(|(key, _)| key.to_owned())
        .filter(|key| !before.contains(key))
        .collect();
    for name in added {
        let Some(own) = rank(&name) else {
            continue;
        };
        let after = placed
            .iter()
            .filter(|(other, _)| *other < own)
            .max_by_key(|(other, _)| *other)
            .map(|(_, at)| *at);
        let Some(at) = after.or_else(|| first.map(|first| first - 1)) else {
            continue;
        };
        match root.get_mut(&name) {
            Some(Item::Table(table)) => table.set_position(Some(at)),
            Some(Item::ArrayOfTables(tables)) => {
                for table in tables.iter_mut() {
                    table.set_position(Some(at));
                }
            }
            _ => {}
        }
    }
}

use crate::settings::dot_env::resolve;
use crate::settings::problem::Place;
use crate::settings::problem::Problem;
use crate::settings::problem::Problems;
use crate::settings::stage::secrets::address;
use crate::settings::stage::secrets::address_sent;
use crate::settings::view::label;
use toml::Value as Toml;
/// How to fix a reference a staged write may not write (E-1.5).
pub(crate) const HINT: &str =
    "References can only be written by editing gateway.toml by hand; send the key itself instead.";

/// Whether `text` names a variable as the file's values are read (S-2.3):
/// a `${` not written `$${`, closed or not.
pub(crate) fn names_a_variable(text: &str) -> bool {
    resolve(text, &|_| None).is_err()
}

/// Which table is being walked, for the places its position settles.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Within {
    /// The document itself.
    Top,
    /// `[tools]`.
    Tools,
    /// Any other.
    Other,
}

/// The rules of a table (or of each entry of a list of entries).
#[derive(Debug, Clone, Copy, Default)]
struct Rules {
    /// Whether its `base_url` must be the current one for a reference in
    /// it to be kept.
    addressed: bool,
    /// Whether it is an online model, whose connections must be the same.
    online: bool,
}

/// The kind of the value at `key` in a table that is `within`, and its
/// rules.
fn rules_of(within: Within, key: &str) -> (Within, Rules) {
    let rules = |addressed, online| Rules { addressed, online };
    match (within, key) {
        (Within::Top, "tools") => (Within::Tools, Rules::default()),
        (Within::Tools, "web_search") | (Within::Top, "endpoint") => {
            (Within::Other, rules(true, false))
        }
        (Within::Top, "model") => (Within::Other, rules(false, true)),
        _ => (Within::Other, Rules::default()),
    }
}

/// Where a value is: the setting as messages name it, and its place in
/// the document sent.
type At<'a> = (&'a str, &'a Place);

/// `name.more`, or `more` at the top.
fn joined(name: &str, more: &str) -> String {
    if name.is_empty() {
        more.to_owned()
    } else {
        format!("{name}.{more}")
    }
}

/// The entry labelled `named` in the list `list`, as JSON or TOML.
fn labelled<'a, T>(
    list: impl IntoIterator<Item = &'a T>,
    named: &str,
    fields: impl Fn(&'a T) -> Option<(Option<&'a str>, Option<&'a str>)>,
) -> Option<&'a T>
where
    T: 'a,
{
    list.into_iter().enumerate().find_map(|(index, item)| {
        let (id, name) = fields(item)?;
        (label(id, name, index) == named).then_some(item)
    })
}

/// The `id` and `name` of a TOML entry.
fn toml_fields(item: &Toml) -> Option<(Option<&str>, Option<&str>)> {
    let item = item.as_table()?;
    Some((
        item.get("id").and_then(Toml::as_str),
        item.get("name").and_then(Toml::as_str),
    ))
}

/// The `id` and `name` of a JSON entry.
fn json_fields(item: &serde_json::Value) -> Option<(Option<&str>, Option<&str>)> {
    let item = item.as_object()?;
    Some((
        item.get("id").and_then(serde_json::Value::as_str),
        item.get("name").and_then(serde_json::Value::as_str),
    ))
}

/// One walk of a document sent against the current settings.
struct Walk<'a> {
    /// The document sent.
    sent: &'a Map<String, serde_json::Value>,
    /// The current settings.
    current: &'a toml::Table,
    /// The problems found.
    problems: Problems,
}

impl Walk<'_> {
    /// Whether the connection `id` has the same address sent as now.
    fn same_connection(&self, id: &str) -> bool {
        let sent = self
            .sent
            .get("endpoint")
            .and_then(serde_json::Value::as_array)
            .and_then(|list| labelled(list, id, json_fields))
            .and_then(serde_json::Value::as_object)
            .map(|entry| entry.get("base_url").cloned());
        let now = self
            .current
            .get("endpoint")
            .and_then(Toml::as_array)
            .and_then(|list| labelled(list, id, toml_fields))
            .and_then(Toml::as_table)
            .map(address);
        sent == now
    }

    /// `had` when the table `sent` holds what it holds at the same place:
    /// the same address, and for an online model the same connections at
    /// the same addresses.
    fn kept<'h>(
        &self,
        had: Option<&'h toml::Table>,
        sent: &Map<String, serde_json::Value>,
        rules: Rules,
    ) -> Option<&'h toml::Table> {
        let had = had
            .filter(|had| !rules.addressed || address(had) == address_sent(sent.get("base_url")))?;
        if rules.online {
            let names = sent.get("endpoints").and_then(serde_json::Value::as_array);
            let ids: Vec<&str> = names
                .into_iter()
                .flatten()
                .filter_map(serde_json::Value::as_str)
                .collect();
            let before: Vec<&str> = had
                .get("endpoints")
                .and_then(Toml::as_array)
                .into_iter()
                .flatten()
                .filter_map(Toml::as_str)
                .collect();
            if ids != before || !ids.iter().all(|id| self.same_connection(id)) {
                return None;
            }
        }
        Some(had)
    }

    /// Each reference in the table `sent`, which is `within`, that `had`
    /// (the current table at the same place) does not hold.
    fn table(
        &mut self,
        sent: &Map<String, serde_json::Value>,
        had: Option<&toml::Table>,
        within: Within,
        (name, place): At<'_>,
    ) {
        for (key, value) in sent {
            let here = joined(name, key);
            let at = place.clone().then(key);
            let had = had.and_then(|had| had.get(key));
            self.value(value, had, rules_of(within, key), (&here, &at));
        }
    }

    /// [`Walk::table`] for `value`, where the current settings hold `had`;
    /// its kind and rules.
    fn value(
        &mut self,
        value: &serde_json::Value,
        had: Option<&Toml>,
        (within, rules): (Within, Rules),
        (name, place): At<'_>,
    ) {
        match value {
            serde_json::Value::String(text) => {
                if names_a_variable(text) && had.and_then(Toml::as_str) != Some(text.as_str()) {
                    let message = format!(
                        "{name}: a ${{...}} reference can only be added by editing gateway.toml"
                    );
                    self.problems
                        .add(Problem::at(place.clone(), message).hinted(HINT));
                }
            }
            serde_json::Value::Object(sent) => {
                let had = self.kept(had.and_then(Toml::as_table), sent, rules);
                self.table(sent, had, within, (name, place));
            }
            serde_json::Value::Array(items) => {
                let had = had.and_then(Toml::as_array);
                for (index, item) in items.iter().enumerate() {
                    let at = place.clone().at(index);
                    if let serde_json::Value::Object(entry) = item {
                        let named = label(
                            entry.get("id").and_then(serde_json::Value::as_str),
                            entry.get("name").and_then(serde_json::Value::as_str),
                            index,
                        );
                        let before = had
                            .and_then(|had| labelled(had, &named, toml_fields))
                            .and_then(Toml::as_table);
                        let before = self.kept(before, entry, rules);
                        let here = joined(name, &named);
                        self.table(entry, before, Within::Other, (&here, &at));
                    } else {
                        let here = format!("{name}[{}]", index + 1);
                        let had = had.and_then(|had| had.get(index));
                        let plain = (Within::Other, Rules::default());
                        self.value(item, had, plain, (&here, &at));
                    }
                }
            }
            _ => {}
        }
    }
}

/// The problems of each `${NAME}` reference `sent` (the document sent)
/// puts where `current` does not already hold it.
pub(crate) fn added(sent: &Map<String, serde_json::Value>, current: &toml::Table) -> Problems {
    let mut walk = Walk {
        sent,
        current,
        problems: Problems::default(),
    };
    walk.table(sent, Some(current), Within::Top, ("", &Place::whole()));
    walk.problems
}

use crate::settings::model as model_edits;
use crate::settings::problem::Refused;
use crate::settings::stage::DOCUMENT;
use crate::settings::stage::Place as Staging;
use crate::settings::stage::Refusal;
use crate::settings::stage::SET_BY_ENVIRONMENT_HINT;
use crate::settings::view as hf_cache;
use crate::settings::view::entries::SETTINGS;
/// The value at `name` (`<section>.<key>`, with the section's own dots) in
/// `object`.
pub(super) fn at<'a>(
    object: &'a Map<String, serde_json::Value>,
    name: &str,
) -> Option<&'a serde_json::Value> {
    let mut parts = name.split('.');
    let mut value = object.get(parts.next()?)?;
    for part in parts {
        value = value.as_object()?.get(part)?;
    }
    Some(value).filter(|value| !value.is_null())
}

/// The settings `sent` (the document sent) changes that only a hand edit
/// may change, each with where it is (E-1.5): those of S-2.11 compared with
/// `disk` as `GET /admin/config` shows it, then each model's `env` the
/// staged file `staged` adds, changes or removes (S-11.24).
pub(crate) fn hand_edits(
    sent: &Map<String, serde_json::Value>,
    disk: &toml::Table,
    staged: &toml::Table,
) -> Vec<(String, Place)> {
    let shown = config::object(disk, &|text| text.to_owned());
    let mut names: Vec<(String, Place)> = SETTINGS
        .iter()
        .filter(|setting| setting.hand_edit)
        .filter(|setting| at(sent, setting.name) != at(&shown, setting.name))
        .map(|setting| (setting.name.to_owned(), Place::setting(setting.name)))
        .collect();
    names.extend(
        model_edits::env_changes(staged, disk)
            .into_iter()
            .map(|(index, name)| {
                let place = Place::item("local_model", index).then("env");
                (format!("local_model.{name}.env"), place)
            }),
    );
    names
}

/// The text written at `[hf] <key>` in `table`, when it is text.
fn hf_text<'a>(table: &'a toml::Table, key: &str) -> Option<&'a str> {
    table.get("hf")?.as_table()?.get(key)?.as_str()
}

/// The variable that decides `[hf] cache_dir` when the document `sent`
/// gives it a value while `disk` leaves it out (blank counts as left out):
/// `HF_HUB_CACHE` or `HF_HOME`, read through `var`. Sending it blank, as
/// `GET /admin/config` shows a blank one, is not a value.
pub(crate) fn cache_set_by(
    sent: &Map<String, serde_json::Value>,
    disk: &toml::Table,
    var: &dyn Fn(&str) -> Option<String>,
) -> Option<&'static str> {
    let in_file = hf_text(disk, "cache_dir").is_some_and(|text| !text.trim().is_empty());
    let given = at(sent, "hf.cache_dir")
        .is_some_and(|value| value.as_str().is_none_or(|text| !text.trim().is_empty()));
    if in_file || !given {
        return None;
    }
    hf_cache::set_by(false, var)
}

/// Whether `sent` (the document sent) changes `[server] log_level` from
/// `disk` while `RUST_LOG` (read through `var_os`, as it is) is there and
/// decides it (E-1.23); the value on disk sent back is no change.
pub(crate) fn log_level_set_by(
    sent: &Map<String, serde_json::Value>,
    disk: &toml::Table,
    var_os: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> bool {
    let decides = gateway_platform::set_by_environment(var_os("RUST_LOG").as_deref());
    let shown = config::object(disk, &|text| text.to_owned());
    decides && at(sent, LOG_LEVEL) != at(&shown, LOG_LEVEL)
}

/// Whether `sent` changes `[server] cloud_models_url` from `disk` while
/// `RUNVIL_MODELS_SHEET_URL` (read through `var_os`) decides it (E-1.23).
pub(crate) fn sheet_address_set_by(
    sent: &Map<String, serde_json::Value>,
    disk: &toml::Table,
    var_os: &dyn Fn(&str) -> Option<std::ffi::OsString>,
) -> bool {
    let decides =
        crate::download::sheet::decided(var_os(crate::download::sheet::VARIABLE)).is_some();
    let shown = config::object(disk, &|text| text.to_owned());
    decides && at(sent, SHEET_ADDRESS) != at(&shown, SHEET_ADDRESS)
}

/// The cloud model sheet's address setting (E-1.23).
pub(crate) const SHEET_ADDRESS: &str = "server.cloud_models_url";

/// The log level's setting (E-1.23).
pub(crate) const LOG_LEVEL: &str = "server.log_level";

/// Whether `HF_TOKEN` (read through `var`) decides the Hugging Face token:
/// it is set and `disk` gives no token (none, blank, or a reference with
/// no value; S-2.2).
pub(crate) fn token_set_by(disk: &toml::Table, var: &dyn Fn(&str) -> Option<String>) -> bool {
    let in_file = hf_text(disk, "token")
        .and_then(|text| crate::settings::dot_env::resolve(text, var).ok())
        .is_some_and(|token| !token.trim().is_empty());
    !in_file && var("HF_TOKEN").is_some_and(|token| !token.trim().is_empty())
}

/// The 422 `set_by_environment` with `message`, pointing at `at`.
pub(super) fn one(at: Place, message: String) -> Refusal {
    let mut problems = Problems::default();
    problems.add(Problem::at(at, message.clone()).hinted(SET_BY_ENVIRONMENT_HINT));
    Refusal::SetByEnvironment(Refused {
        message,
        errors: problems.listed(Some(DOCUMENT)),
    })
}

/// S-2.7's refusals of a change to a setting an environment variable
/// decides: `[hf] cache_dir`, the log level and the cloud model sheet's
/// address (E-1.23).
pub(super) fn set_by_environment(
    sent: &Map<String, serde_json::Value>,
    disk: &toml::Table,
    place: &Staging<'_>,
) -> Option<Refusal> {
    if let Some(name) = cache_set_by(sent, disk, place.var) {
        return Some(one(
            Place::key(&["hf", "cache_dir"]),
            format!("The Hugging Face cache location is set by the environment variable {name}."),
        ));
    }
    if log_level_set_by(sent, disk, place.var_os) {
        let message = "The log level is set by the environment variable RUST_LOG.";
        return Some(one(
            Place::key(&["server", "log_level"]),
            message.to_owned(),
        ));
    }
    if sheet_address_set_by(sent, disk, place.var_os) {
        let message = "The cloud model sheet's address is set by the environment variable RUNVIL_MODELS_SHEET_URL.";
        return Some(one(
            Place::key(&["server", "cloud_models_url"]),
            message.to_owned(),
        ));
    }
    None
}

/// Whether staging `after` turns the public address on (S-3.21):
/// `[server] public_tunnel` is true in it and was not in `before`, the
/// staged edit so far, else the settings file on disk (a hand edit is the
/// owner's own).
pub(super) fn turns_tunnel_on(before: &toml::Table, after: &toml::Table) -> bool {
    let on = |table: &toml::Table| {
        table
            .get("server")
            .and_then(|server| server.get("public_tunnel"))
            .and_then(toml::Value::as_bool)
            == Some(true)
    };
    on(after) && !on(before)
}

#[cfg(test)]
mod refusals_tests {
    use serde_json::json;

    use super::{cache_set_by, hand_edits, token_set_by};

    fn table(text: &str) -> toml::Table {
        text.parse().unwrap()
    }

    fn object(value: &serde_json::Value) -> serde_json::Map<String, serde_json::Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn s2_11_s11_24_hand_edit_settings_compared_with_the_disk() {
        let disk = table(
            "[server]\nbind = \"127.0.0.1:0\"\napi_key = \"secret-key\"\n\
             [[local_model]]\nname = \"m\"\nsource = \"a\"\nenv = { A = \"1\" }\n",
        );
        // Left as on disk (the key as `GET /admin/config` shows it).
        let same = object(&json!({"server": {"bind": "127.0.0.1:0", "api_key": "***"}}));
        assert!(hand_edits(&same, &disk, &disk).is_empty());
        let changed = object(&json!({"server": {"bind": "0.0.0.0:1", "api_key": "other",
            "trust_loopback": false}, "hf": {"base_url": "https://x.example"}}));
        let staged = table("[[local_model]]\nname = \"m\"\nsource = \"a\"\n");
        let names: Vec<String> = hand_edits(&changed, &disk, &staged)
            .into_iter()
            .map(|(name, _)| name)
            .collect();
        assert_eq!(
            names,
            [
                "server.bind",
                "server.api_key",
                "server.trust_loopback",
                "hf.base_url",
                "local_model.m.env"
            ]
        );
    }

    #[test]
    fn s2_17_s2_2_a_variable_decides_only_while_the_file_leaves_it_out() {
        let var = |name: &str| (name == "HF_HOME" || name == "HF_TOKEN").then(|| "x".to_owned());
        let none = |_: &str| None;
        let empty = table("[hf]\ncache_dir = \"\"\n");
        let sent = object(&json!({"hf": {"cache_dir": "C:/cache"}}));
        assert_eq!(cache_set_by(&sent, &empty, &var), Some("HF_HOME"));
        assert_eq!(cache_set_by(&sent, &empty, &none), None);
        let blank = object(&json!({"hf": {"cache_dir": ""}}));
        assert_eq!(cache_set_by(&blank, &empty, &var), None);
        let written = table("[hf]\ncache_dir = \"C:/hub\"\n");
        assert_eq!(cache_set_by(&sent, &written, &var), None);
        assert!(token_set_by(&empty, &var));
        assert!(token_set_by(&table("[hf]\ntoken = \"${NONE}\"\n"), &var));
        assert!(!token_set_by(&table("[hf]\ntoken = \"t\"\n"), &var));
        assert!(!token_set_by(&empty, &none));
    }
}

#[cfg(test)]
#[path = "document-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "document-references-tests.rs"]
mod references_tests;

#[cfg(test)]
#[path = "document-refusals-tunnel_on-tests.rs"]
mod tunnel_on_tests;
