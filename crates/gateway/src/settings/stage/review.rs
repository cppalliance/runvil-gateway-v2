//! Reviewing a staged edit (S-2.8): `GET /admin/config-pending` shows what
//! applying would change, one row per changed setting or entry
//! ([`rows`]), and `GET /admin/config-dirty` cheaply says whether anything
//! is staged, checking nothing. Keys show only as `"***"` or null. Each
//! row says who staged it (`by`, E-1.15), and the review says whether
//! `gateway.toml` was edited by hand since the edit was staged (E-1.3).

use crate::settings::profiles;
use crate::settings::profiles::Saved as SavedProfile;
use crate::settings::stage::files;
use crate::settings::store::Raw;
use crate::settings::store::Store;
use crate::settings::view::STARS;
use crate::settings::view::Staging;
use crate::settings::view::Values;
use crate::settings::view::View;
use crate::settings::view::add_saved_as;
use crate::settings::view::entries::Entry;
use crate::settings::view::object_as;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::path::Path;
use toml::Table;
/// `GET /admin/config-pending`'s answer, read now (S-2.8), with the
/// running profile `running_profile`: the revision first, then the
/// content, so a change in between leaves the revision stale and the next
/// write is refused (E-1.2). `between` runs between the two reads (a test
/// hook).
pub(crate) fn pending_now(
    view: &View,
    staging: &Staging,
    running_profile: Option<&str>,
    between: &dyn Fn(),
) -> Result<Pending, String> {
    let revision = view.revision();
    between();
    let settings = view.report().settings(&|name| std::env::var_os(name));
    let mut pending = pending(&Review {
        settings_file: view.settings_file(),
        store: &staging.store,
        state_file: &staging.state_file,
        running: staging.live.get().written.table(),
        settings: &settings,
        running_profile,
    })?;
    pending.revision = revision;
    Ok(pending)
}

/// `GET /admin/config-dirty`'s answer, read now (S-2.8): the revision
/// first, then the content, as [`pending_now`]. `between` runs between
/// the two reads (a test hook).
pub(crate) fn dirty_now(
    view: &View,
    staging: &Staging,
    between: &dyn Fn(),
) -> Result<Dirty, String> {
    let revision = view.revision();
    between();
    let mut found = dirty(view.settings_file(), &staging.store)?;
    found.revision = revision;
    Ok(found)
}

/// `GET /admin/config-pending`'s answer (S-2.8).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "PendingConfig")]
#[expect(
    clippy::struct_field_names,
    reason = "the spec names the field `pending` (S-2.8)"
)]
pub(crate) struct Pending {
    /// Whether an edit is staged.
    pub(crate) pending: bool,
    /// The staged settings file, shaped as `get_config`'s `config`; null
    /// when nothing is staged.
    #[schemars(schema_with = "crate::http::registry::operation::settings_file_or_null")]
    pub(crate) config: Option<Map<String, Value>>,
    /// One row per changed setting or entry.
    pub(crate) changes: Vec<self::Change>,
    /// Whether a change takes effect only at the next start.
    pub(crate) restart_required: bool,
    /// The saved profile selection, whatever profile is running.
    pub(crate) profile: Profile,
    /// Whether `gateway.toml` was changed by hand since the edit was
    /// staged, so the apply is refused until it is staged again or reverted
    /// (E-1.3); false when nothing is staged.
    pub(crate) file_changed_since_staged: bool,
    /// The settings' revision (E-1.1), also in `ETag`.
    pub(crate) revision: String,
}

/// The saved profile selection (C-12.2).
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "PendingProfile")]
pub(crate) struct Profile {
    /// The profile saved in `gateway.state.toml`, or null.
    pub(crate) active_profile: Option<String>,
}

/// `GET /admin/config-dirty`'s answer (S-2.8).
#[derive(Debug, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ConfigDirty")]
#[expect(
    clippy::struct_field_names,
    reason = "the spec names the field `dirty` (S-2.8)"
)]
pub(crate) struct Dirty {
    /// Whether anything is staged.
    pub(crate) dirty: bool,
    /// The settings files that have a staged edit.
    pub(crate) files: Vec<String>,
    /// The top-level sections the staged edit changes, sorted.
    pub(crate) sections: Vec<String>,
    /// The settings' revision (E-1.1), also in `ETag`; it changes whenever
    /// the settings or the staged edit change.
    pub(crate) revision: String,
}

/// What a review reads.
pub(crate) struct Review<'a> {
    /// The settings file.
    pub(crate) settings_file: &'a Path,
    /// The saved keys.
    pub(crate) store: &'a Store,
    /// `gateway.state.toml`, the saved profile selection.
    pub(crate) state_file: &'a Path,
    /// The settings file as written at start-up: what runs.
    pub(crate) running: &'a Table,
    /// Each setting's entry, with its value in effect.
    pub(crate) settings: &'a BTreeMap<String, Entry>,
    /// The profile running.
    pub(crate) running_profile: Option<&'a str>,
}

/// A table as `GET /admin/config` shows it (`json`, its header and `env`
/// values as `values` gives them), with each key of `keys` shown where
/// the file has none as `"***"` followed by `mark`'s text for it.
fn shown(
    (table, values): (&Table, Values),
    keys: &[Raw],
    mark: &dyn Fn(&Raw) -> String,
) -> Map<String, Value> {
    let mut json = object_as(table, &|text| text.to_owned(), values);
    let saved: Vec<(String, String)> = keys
        .iter()
        .map(|raw| (raw.setting().to_owned(), format!("{STARS}{}", mark(raw))))
        .collect();
    add_saved_as(&mut json, &saved);
    json
}

/// `table` as `GET /admin/config` shows it, with `keys` marked so two
/// saves of a key differ, and header and `env` values as written (the
/// rows hide them): what the rows compare.
pub(crate) fn marked(table: &Table, keys: &[Raw]) -> Map<String, Value> {
    shown((table, Values::Written), keys, &Raw::mark)
}

/// The rows of the staged file `staged` with the keys `future` against
/// what runs (`review`, with the saved keys `applied`), each credited as
/// `who` says (E-1.15; null without it), and each row of a connection
/// that will have no key once applied marked `needs_secret` (E-3.5).
pub(crate) fn rows_of(
    review: &Review<'_>,
    applied: &[Raw],
    (staged, future): (&Table, &[Raw]),
    who: Option<&self::Who>,
) -> Vec<self::Change> {
    let running = marked(review.running, applied);
    let pending = marked(staged, future);
    let context = self::Context {
        settings: review.settings,
        running_profile: review.running_profile,
    };
    let mut changes = self::changes(&running, &pending, &context);
    for change in &mut changes {
        change.staged_by = who.and_then(|who| who.of(&change.segments));
        change.needs_secret = needs_secret(staged, future, &change.segments);
    }
    changes
}

/// Whether the change at `segments` is about a connection (`endpoint.<id>`)
/// still in the staged file `staged` with no key there and none in the
/// keys `future`: its key will be `missing` once applied (E-1.15, E-3.5).
fn needs_secret(staged: &Table, future: &[Raw], segments: &[String]) -> bool {
    let [section, id, ..] = segments else {
        return false;
    };
    if section != "endpoint" {
        return false;
    }
    let entry = staged
        .get("endpoint")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .find(|entry| entry.get("id").and_then(toml::Value::as_str) == Some(id.as_str()));
    let Some(entry) = entry else {
        return false;
    };
    let written = entry
        .get("api_key")
        .and_then(toml::Value::as_str)
        .is_some_and(|key| !key.trim().is_empty());
    let saved = format!("endpoint.{id}.api_key");
    !written && !future.iter().any(|raw| raw.setting() == saved)
}

/// The rows from what runs to the settings as they will be (E-1.6): the
/// staged edit, else `gateway.toml` as it is now, so a hand edit not yet
/// in effect shows too; with the running profile `running_profile`. Why,
/// when a file cannot be read.
pub(crate) fn rows_now(
    view: &View,
    staging: &Staging,
    running_profile: Option<&str>,
) -> Result<Vec<self::Change>, String> {
    let settings_file = view.settings_file();
    let settings = view.report().settings(&|name| std::env::var_os(name));
    let live = staging.live.get();
    let review = Review {
        settings_file,
        store: &staging.store,
        state_file: &staging.state_file,
        running: live.written.table(),
        settings: &settings,
        running_profile,
    };
    files::drop_stale(settings_file, &staging.store)?;
    let applied = staging.store.raw().unwrap_or_default();
    let (table, staged_keys) = match staged_table(settings_file)? {
        Some(staged) => {
            let edit = files::staged_edit(settings_file, &staging.store)?;
            (staged, edit.and_then(|(_, keys)| keys))
        }
        None => (crate::settings::view::read_text(settings_file)?.1, None),
    };
    let future = staged_keys.as_deref().unwrap_or(&applied);
    Ok(rows_of(&review, &applied, (&table, future), None))
}

/// The staged settings file's table, `None` when nothing is staged; why,
/// when it cannot be read.
fn staged_table(settings_file: &Path) -> Result<Option<Table>, String> {
    files::read_next(settings_file)?
        .map(|text| {
            text.parse::<Table>().map_err(|_| {
                format!(
                    "{} is not valid TOML",
                    files::next_file(settings_file).display()
                )
            })
        })
        .transpose()
}

/// The staged edit as `GET /admin/config` shows a file, keys as `"***"`
/// (what a resource route changes, E-1.6); `None` when nothing is staged;
/// why, when a staged file cannot be read.
pub(crate) fn staged_config(
    settings_file: &Path,
    store: &Store,
) -> Result<Option<Map<String, Value>>, String> {
    files::drop_stale(settings_file, store)?;
    let Some(staged) = staged_table(settings_file)? else {
        return Ok(None);
    };
    let applied = store.raw().unwrap_or_default();
    let keys = files::staged_edit(settings_file, store)?.and_then(|(_, keys)| keys);
    let future = keys.as_deref().unwrap_or(&applied);
    Ok(Some(shown((&staged, Values::Hidden), future, &|_| {
        String::new()
    })))
}

/// The review of the staged edit (S-2.8); why, when a staged file cannot
/// be read (`pending_config_error`).
pub(crate) fn pending(review: &Review<'_>) -> Result<Pending, String> {
    let active_profile = match profiles::read_saved(review.state_file) {
        SavedProfile::Named(name) => Some(name),
        _ => None,
    };
    let profile = Profile { active_profile };
    files::drop_stale(review.settings_file, review.store)?;
    let Some(staged) = staged_table(review.settings_file)? else {
        return Ok(Pending {
            pending: false,
            config: None,
            changes: Vec::new(),
            restart_required: false,
            profile,
            file_changed_since_staged: false,
            revision: String::new(),
        });
    };
    let applied = review.store.raw().unwrap_or_default();
    let (text, staged_keys) = files::staged_edit(review.settings_file, review.store)?
        .map_or((None, None), |(text, keys)| (Some(text), keys));
    let future = staged_keys.as_deref().unwrap_or(&applied);
    let config = shown((&staged, Values::Hidden), future, &|_| String::new());
    let (who, file_changed_since_staged) = match &text {
        Some(text) => (
            files::who_for(review.settings_file, text)?,
            changed_since(review.settings_file, text)?,
        ),
        None => (None, false),
    };
    let changes = rows_of(review, &applied, (&staged, future), who.as_ref());
    let restart_required = changes.iter().any(self::Change::needs_restart);
    Ok(Pending {
        pending: true,
        config: Some(config),
        changes,
        restart_required,
        profile,
        file_changed_since_staged,
        revision: String::new(),
    })
}

/// Whether `gateway.toml` (`settings_file`) differs from the one the staged
/// file `text` was made from (E-1.3); a settings file that cannot be read
/// counts as changed, as the apply cannot be made then either. Why, when
/// the record cannot be read.
fn changed_since(settings_file: &Path, text: &str) -> Result<bool, String> {
    match crate::settings::view::read_text(settings_file) {
        Ok((now, _)) => files::staged_from(settings_file, text, &now).map(|from| !from),
        Err(_) => Ok(true),
    }
}

/// Whether anything is staged, for `settings_file` and `store`, checking
/// nothing (S-2.8); why, when a staged file cannot be read.
pub(crate) fn dirty(settings_file: &Path, store: &Store) -> Result<Dirty, String> {
    let staged = staged_table(settings_file)?;
    // Dirty checks nothing (S-2.8): an edit a review would call incomplete
    // is still staged, so the page can offer Revert.
    let staged_keys = match files::staged_edit(settings_file, store) {
        Ok(edit) => edit.and_then(|(_, keys)| keys),
        Err(why) if why == files::INCOMPLETE => None,
        Err(why) => return Err(why),
    };
    let mut files = Vec::new();
    let mut sections = BTreeSet::new();
    if let Some(staged) = &staged {
        files.push(settings_file.display().to_string());
        let disk = crate::settings::view::read_text(settings_file)
            .map_or_else(|_| Table::new(), |(_, table)| table);
        for name in staged.keys().chain(disk.keys()) {
            if staged.get(name) != disk.get(name) {
                sections.insert(name.clone());
            }
        }
    }
    if let Some(next) = &staged_keys {
        files.push(store.file().display().to_string());
        let applied = store.raw().unwrap_or_default();
        let marks = |keys: &[Raw]| -> BTreeSet<(String, String)> {
            keys.iter()
                .map(|raw| (raw.setting().to_owned(), raw.mark()))
                .collect()
        };
        let (before, after) = (marks(&applied), marks(next));
        for (setting, _) in before.symmetric_difference(&after) {
            let section = setting.split('.').next().unwrap_or_default();
            sections.insert(section.to_owned());
        }
    }
    Ok(Dirty {
        dirty: !files.is_empty(),
        files,
        sections: sections.into_iter().collect(),
        revision: String::new(),
    })
}

use self as rows;
use crate::http::key::KeyName;
use crate::http::registry::Credential;
use crate::http::registry::Scope;
use crate::settings::profiles::toml_string;
/// Who staged a change (E-1.15), as the change log's `by` (E-1.19).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "StagedBy")]
pub(crate) struct By {
    /// `page` for the sign-in cookie, `gateway_key` for the Gateway's own
    /// key (which Workshop's panel also uses).
    pub(crate) kind: Kind,
    /// A named key's name; null for the page and the Gateway's own key.
    pub(crate) name: Option<String>,
    /// How the change came: `admin_api`.
    pub(crate) via: Via,
    /// A named key's id and scope; never answered.
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) key: Option<KeyRef>,
}

/// A named key, as who staged a change keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct KeyRef {
    /// Its id (S-3.16).
    pub(crate) id: String,
    /// Its scope (E-1.17).
    pub(crate) scope: Scope,
}

/// Who a caller is (E-1.19's `kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StagedByKind")]
pub(crate) enum Kind {
    /// The sign-in cookie.
    Page,
    /// The Gateway's own key.
    GatewayKey,
    /// A named key (S-3.16).
    NamedKey,
}

/// How a change came (E-1.19's `via`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "StagedVia")]
pub(crate) enum Via {
    /// The admin routes.
    AdminApi,
}

impl Kind {
    /// Its name, as answered and recorded.
    fn name(self) -> &'static str {
        match self {
            Self::Page => "page",
            Self::GatewayKey => "gateway_key",
            Self::NamedKey => "named_key",
        }
    }

    /// The kind named `text`.
    fn named(text: &str) -> Option<Self> {
        [Self::Page, Self::GatewayKey, Self::NamedKey]
            .into_iter()
            .find(|kind| kind.name() == text)
    }
}

impl By {
    /// A caller of this kind, through the admin routes.
    pub(crate) fn kind(kind: Kind) -> Self {
        Self {
            kind,
            name: None,
            via: Via::AdminApi,
            key: None,
        }
    }

    /// The caller of a request with the `extensions` the gate gave it: the
    /// page for the sign-in cookie, a named key with its name, id and
    /// scope, else the Gateway's own key.
    pub(crate) fn of(extensions: &axum::http::Extensions) -> Self {
        match extensions.get::<Credential>() {
            Some(Credential::Cookie) => Self::kind(Kind::Page),
            Some(Credential::NamedKey(id, scope)) => Self {
                kind: Kind::NamedKey,
                name: Some(
                    extensions
                        .get::<KeyName>()
                        .map_or_else(String::new, |KeyName(name)| name.clone()),
                ),
                via: Via::AdminApi,
                key: Some(KeyRef {
                    id: id.as_str().to_owned(),
                    scope: *scope,
                }),
            },
            _ => Self::kind(Kind::GatewayKey),
        }
    }

    /// Whether this caller may send key text (E-3.5): all but a named key
    /// whose scope is below `admin`.
    pub(crate) fn may_send_keys(&self) -> bool {
        self.key
            .as_ref()
            .is_none_or(|key| key.scope == Scope::Admin)
    }

    /// Whether this caller may revert only its own changes (E-3.6): a
    /// named key whose scope is below `admin`.
    pub(crate) fn reverts_only_its_own(&self) -> bool {
        !self.may_send_keys()
    }

    /// Whether `other` is the same named key as this one (by its id).
    pub(crate) fn same_key(&self, other: &Self) -> bool {
        matches!((&self.key, &other.key), (Some(mine), Some(theirs)) if mine.id == theirs.id)
    }

    /// Its lines in a record (`by`, and a named key's `by_name`,
    /// `by_key` and `by_scope`).
    fn record(&self) -> String {
        let mut lines = format!("by = {}\n", toml_string(self.kind.name()));
        if let Some(key) = &self.key {
            let name = self.name.as_deref().unwrap_or_default();
            lines.push_str("by_name = ");
            lines.push_str(&toml_string(name));
            lines.push_str("\nby_key = ");
            lines.push_str(&toml_string(&key.id));
            lines.push_str("\nby_scope = ");
            lines.push_str(&toml_string(key.scope.name()));
            lines.push('\n');
        }
        lines
    }

    /// The caller a record's `table` keeps; `None` when it keeps none
    /// (or a named key without its id or scope).
    fn from_record(table: &toml::Table) -> Option<Self> {
        let text = |name: &str| table.get(name).and_then(toml::Value::as_str);
        let kind = Kind::named(text("by")?)?;
        if kind != Kind::NamedKey {
            return Some(Self::kind(kind));
        }
        let scope = [Scope::Read, Scope::Stage, Scope::Admin]
            .into_iter()
            .find(|scope| Some(scope.name()) == text("by_scope"))?;
        Some(Self {
            kind,
            name: Some(text("by_name").unwrap_or_default().to_owned()),
            via: Via::AdminApi,
            key: Some(KeyRef {
                id: text("by_key")?.to_owned(),
                scope,
            }),
        })
    }
}

/// Who staged what in one staged edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Who {
    /// The caller who first staged it; `None` when its record was written
    /// before this build, which kept no one.
    pub(crate) first: Option<By>,
    /// Each path a later staging write changed, piece by piece (an entry's
    /// label one piece), with its caller, oldest first.
    pub(crate) later: Vec<(Vec<String>, By)>,
}

impl Who {
    /// A staged edit first staged by `caller`.
    pub(crate) fn new(caller: &By) -> Self {
        Self {
            first: Some(caller.clone()),
            later: Vec::new(),
        }
    }

    /// A staged edit whose record keeps no one (written before this
    /// build): its changes are credited to no one until a write changes
    /// them.
    pub(crate) fn unknown() -> Self {
        Self {
            first: None,
            later: Vec::new(),
        }
    }

    /// After a staging write by `caller` that changed the paths `changed`:
    /// each takes the caller, and an earlier entry for the same path or a
    /// path inside it is dropped (the newer one covers it).
    pub(crate) fn after(&self, changed: &[Vec<String>], caller: &By) -> Self {
        let mut later: Vec<(Vec<String>, By)> = self
            .later
            .iter()
            .filter(|(path, _)| !changed.iter().any(|new| inside(path, new)))
            .cloned()
            .collect();
        later.extend(changed.iter().map(|path| (path.clone(), caller.clone())));
        Self {
            first: self.first.clone(),
            later,
        }
    }

    /// Who staged the change at `path` (piece by piece): the newest later
    /// write that changed it, a part of it or something it is in, else the
    /// first; `None` when no one is known.
    pub(crate) fn of(&self, path: &[String]) -> Option<By> {
        self.later
            .iter()
            .rev()
            .find(|(changed, _)| inside(changed, path) || inside(path, changed))
            .map_or_else(|| self.first.clone(), |(_, by)| Some(by.clone()))
    }

    /// Its lines in the record, after its pair's own: `by` for the first
    /// (none when unknown), then an `[[edit.later]]` for each later change,
    /// its path a list of pieces.
    pub(crate) fn record(&self) -> String {
        let mut lines = self.first.as_ref().map_or_else(String::new, By::record);
        for (path, by) in &self.later {
            let pieces: Vec<String> = path.iter().map(|piece| toml_string(piece)).collect();
            lines.push_str("[[edit.later]]\npath = [");
            lines.push_str(&pieces.join(", "));
            lines.push_str("]\n");
            lines.push_str(&by.record());
        }
        lines
    }

    /// The one in the record's `[[edit]]` `table`; `None` when it keeps no
    /// one (a record written before this build) or cannot be read.
    pub(crate) fn from_record(table: &toml::Table) -> Option<Self> {
        let kind = By::from_record;
        let first = kind(table);
        let later = table
            .get("later")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .map(|item| {
                let item = item.as_table()?;
                let path = item
                    .get("path")?
                    .as_array()?
                    .iter()
                    .map(|piece| piece.as_str().map(str::to_owned))
                    .collect::<Option<Vec<_>>>()?;
                Some((path, kind(item)?))
            })
            .collect::<Option<Vec<_>>>()?;
        (first.is_some() || !later.is_empty()).then_some(Self { first, later })
    }
}

/// Whether `path` is `of` or inside it, piece by piece: (`local_model`,
/// `llama-3.1-8b`, `context`) is inside (`local_model`, `llama-3.1-8b`),
/// not inside (`local_model`, `llama-3`).
fn inside(path: &[String], of: &[String]) -> bool {
    path.starts_with(of)
}

/// The paths a staging write changes, from the staged edit `before` to
/// `after`, both shown with the saved keys' marks.
pub(crate) fn changed(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<Vec<String>> {
    let settings = BTreeMap::new();
    let context = rows::Context {
        settings: &settings,
        running_profile: None,
    };
    rows::changes(before, after, &context)
        .into_iter()
        .map(|row| row.segments)
        .collect()
}

use crate::settings::view::entries::Applies;
use crate::settings::view::holds_keys;
use crate::settings::view::label;

use crate::settings::view::entries::SETTINGS;
use crate::settings::view::entries::any_json;

/// The top-level names that are arrays of tables.
const ENTRIES: &[&str] = &[
    "dominion",
    "endpoint",
    "model",
    "local_model",
    "alias",
    "stt_model",
    "profile",
];

/// One change a staged edit makes (S-2.8).
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
#[schemars(rename = "StagedChange")]
pub(crate) struct Change {
    /// The setting or entry changed.
    pub(crate) path: String,
    /// The value in effect; null for something added.
    #[schemars(schema_with = "any_json")]
    pub(crate) running: Value,
    /// The staged value; null for something removed.
    #[schemars(schema_with = "any_json")]
    pub(crate) pending: Value,
    /// When the change would take effect.
    pub(crate) applies: Applies,
    /// Present and true for a key, whose values show only as "***" or
    /// null.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub(crate) secret: bool,
    /// Who last staged this change (E-1.15); null for an edit staged
    /// before the Gateway kept it.
    pub(crate) staged_by: Option<By>,
    /// Whether it takes effect only at the next start (E-1.15).
    pub(crate) restart_required: bool,
    /// Whether it is about a connection that will have no key once
    /// applied (E-1.15, E-3.5).
    pub(crate) needs_secret: bool,
    /// `path` piece by piece, an entry's label one piece even when it
    /// holds a dot: what tells changes apart (E-1.15).
    #[serde(skip)]
    #[schemars(skip)]
    pub(crate) segments: Vec<String>,
}

impl Change {
    /// The change at `path` from `running` to `pending`, taking effect as
    /// `applies` says; `secret` for a key; each dot in `path` separates
    /// two pieces (tests).
    #[cfg(test)]
    pub(crate) fn new(path: &str, values: (Value, Value), applies: Applies, secret: bool) -> Self {
        let segments = path.split('.').map(str::to_owned).collect();
        Self::at(segments, values, applies, secret)
    }

    /// The change at the path of `segments` from `running` to `pending`,
    /// taking effect as `applies` says; `secret` for a key. Who staged it
    /// is filled in by the review.
    pub(crate) fn at(
        segments: Vec<String>,
        (running, pending): (Value, Value),
        applies: Applies,
        secret: bool,
    ) -> Self {
        Self {
            path: segments.join("."),
            segments,
            running,
            pending,
            applies,
            secret,
            staged_by: None,
            restart_required: applies == Applies::NextStart,
            needs_secret: false,
        }
    }

    /// Whether it takes effect only at the next start.
    pub(crate) fn needs_restart(&self) -> bool {
        self.applies == Applies::NextStart
    }
}

/// What the rows are worked out with.
pub(crate) struct Context<'a> {
    /// Each setting's entry, with its value in effect.
    pub(crate) settings: &'a BTreeMap<String, Entry>,
    /// The profile running.
    pub(crate) running_profile: Option<&'a str>,
}

/// Whether `key` holds a key (S-2.12).
fn is_key(key: &str) -> bool {
    matches!(key, "api_key" | "token")
}

/// A key's value as a row shows it: `"***"` when it has one, else null.
fn key_shown(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(text)) if text.is_empty() => Value::Null,
        Some(Value::Null) | None => Value::Null,
        Some(_) => Value::String(STARS.to_owned()),
    }
}

/// A table of keys (`headers`, `env`) as a row shows it: each value
/// `"***"` or null, its names as written (OVERNIGHT-DECISIONS.md 397).
fn keys_shown(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(name, item)| (name.clone(), key_shown(Some(item))))
                .collect(),
        ),
        other => key_shown(Some(other)),
    }
}

/// `value` with every key in it shown as `"***"` (or null).
fn scrubbed(value: &Value) -> Value {
    match value {
        Value::Object(object) => Value::Object(
            object
                .iter()
                .map(|(key, item)| {
                    let shown = if is_key(key) {
                        key_shown(Some(item))
                    } else if holds_keys(key) {
                        keys_shown(item)
                    } else {
                        scrubbed(item)
                    };
                    (key.clone(), shown)
                })
                .collect(),
        ),
        Value::Array(items) => Value::Array(items.iter().map(scrubbed).collect()),
        other => other.clone(),
    }
}

/// The keys of a `[[local_model]]` entry that are not load settings
/// (S-11.1): a change takes effect at apply, in the model list at once;
/// so do the sampling defaults, `default_*` (S-2.26). `source` changes
/// the model file, so it takes effect at the next load (the conductor's
/// decision, 13.6 review).
const NOT_LOAD_SETTINGS: &[&str] = &[
    "name",
    "kind",
    "description",
    "thinking",
    "max_output",
    "parallel_tool_calls",
    "sha256",
    "vram_gb",
    "dominion",
];

/// Whether `key` of a `[[local_model]]` entry is a load setting.
fn is_load_setting(key: &str) -> bool {
    !NOT_LOAD_SETTINGS.contains(&key) && !key.starts_with("default_")
}

/// When a change to the section setting `path` takes effect: its entry's
/// words (S-2.6), or the next start for a setting this build does not yet
/// take while running ([`crate::settings::live::NOT_YET_LIVE`]); speech
/// settings at the next start, web search and the keys with no effect at
/// apply, anything else at the next start.
fn section_applies(path: &str) -> Applies {
    if crate::settings::live::not_yet_live(path) {
        return Applies::NextStart;
    }
    if let Some(setting) = SETTINGS.iter().find(|setting| setting.name == path) {
        return setting.applies();
    }
    if path.starts_with("tools.") || path.starts_with("workshop.") {
        Applies::Apply
    } else {
        Applies::NextStart
    }
}

/// When a change to an entry of `section` labelled `label` takes effect,
/// for its `key` (or the whole entry): S-2.26, S-2.27 and S-2.9 step 4.
fn entry_applies(section: &str, label: &str, key: Option<&str>, context: &Context<'_>) -> Applies {
    if section == "profile" && context.running_profile == Some(label) {
        return Applies::NextStart;
    }
    entry_key_applies(section, key)
}

/// When a change to `key` (or the whole entry) of any entry of `section`
/// takes effect: S-2.26, S-2.27, S-2.9 step 4 and S-11.24; a change to the
/// running profile waits for the next start ([`entry_applies`]). The
/// settings schema shows it as each entry key's `x-applies` (E-2.3,
/// decision 517).
pub(crate) fn entry_key_applies(section: &str, key: Option<&str>) -> Applies {
    match (section, key) {
        ("local_model", Some("env")) => Applies::NextStart,
        ("local_model", Some(key)) if is_load_setting(key) => Applies::NextLoad,
        ("local_model" | "endpoint" | "model" | "alias" | "dominion" | "profile", _) => {
            Applies::Apply
        }
        _ => Applies::NextStart,
    }
}

/// Adds the row for the path of `segments`, a change from `running` to
/// `pending`; a key (`secret`) shows only as `"***"` or null.
fn row(
    rows: &mut Vec<Change>,
    segments: Vec<String>,
    (running, pending): (Option<&Value>, Option<&Value>),
    applies: Applies,
    secret: bool,
) {
    let (running, pending) = if secret {
        (key_shown(running), key_shown(pending))
    } else {
        let shown = |value: Option<&Value>| value.map_or(Value::Null, scrubbed);
        (shown(running), shown(pending))
    };
    rows.push(Change::at(segments, (running, pending), applies, secret));
}

/// The names in `a`, then those only in `b`.
fn union<'a>(a: &'a Map<String, Value>, b: &'a Map<String, Value>) -> Vec<&'a String> {
    a.keys()
        .chain(b.keys().filter(|key| !a.contains_key(*key)))
        .collect()
}

/// `value` as an object, empty when it is none.
fn inner(value: Option<&Value>) -> &Map<String, Value> {
    value.and_then(Value::as_object).unwrap_or_else(|| empty())
}

/// An empty object, for a side that has none.
fn empty() -> &'static Map<String, Value> {
    static EMPTY: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
    EMPTY.get_or_init(Map::new)
}

/// The pieces `pieces`, owned.
fn owned(pieces: &[&str]) -> Vec<String> {
    pieces.iter().map(|piece| (*piece).to_owned()).collect()
}

/// The rows of the section (or table in one) at `at`, from `running` and
/// `pending`; the value in effect of a setting comes from `context`.
fn section(
    rows: &mut Vec<Change>,
    at: &[String],
    (running, pending): (&Map<String, Value>, &Map<String, Value>),
    context: &Context<'_>,
) {
    for key in union(running, pending) {
        let mut segments = at.to_vec();
        segments.push(key.clone());
        let name = segments.join(".");
        let (had, has) = (running.get(key), pending.get(key));
        if had.is_none_or(Value::is_object) && has.is_none_or(Value::is_object) {
            section(rows, &segments, (inner(had), inner(has)), context);
            continue;
        }
        if had == has {
            continue;
        }
        // Shown with the value in effect, which a hand edit after the
        // start may make differ from the file as written.
        let in_effect = context
            .settings
            .get(&name)
            .and_then(|entry| entry.value.as_ref());
        let running = in_effect.or(had);
        // A value in a table of keys, or such a table hand-written as
        // something else, is a key too.
        let secret = is_key(key) || segments.iter().any(|piece| holds_keys(piece));
        row(
            rows,
            segments,
            (running, has),
            section_applies(&name),
            secret,
        );
    }
}

/// The entries of `value` (a list of objects), each with its label.
fn labelled(value: Option<&Value>) -> Vec<(String, &Map<String, Value>)> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, item)| {
            let entry = item.as_object()?;
            let named = label(
                entry.get("id").and_then(Value::as_str),
                entry.get("name").and_then(Value::as_str),
                index,
            );
            Some((named, entry))
        })
        .collect()
}

/// The rows of the array of tables `name`.
fn entries(
    rows: &mut Vec<Change>,
    name: &str,
    (running, pending): (Option<&Value>, Option<&Value>),
    context: &Context<'_>,
) {
    let (before, after) = (labelled(running), labelled(pending));
    for (named, had) in &before {
        let Some((_, has)) = after.iter().find(|(label, _)| label == named) else {
            let applies = entry_applies(name, named, None, context);
            let had = Value::Object((*had).clone());
            let path = owned(&[name, named]);
            row(rows, path, (Some(&had), None), applies, false);
            continue;
        };
        for key in union(had, has) {
            if had.get(key) == has.get(key) {
                continue;
            }
            let applies = entry_applies(name, named, Some(key), context);
            let path = owned(&[name, named, key]);
            if holds_keys(key) {
                // A key's row: each value "***" or null, names kept.
                let shown = |value: Option<&Value>| value.map_or(Value::Null, keys_shown);
                let values = (shown(had.get(key)), shown(has.get(key)));
                rows.push(Change::at(path, values, applies, true));
                continue;
            }
            let values = (had.get(key), has.get(key));
            row(rows, path, values, applies, is_key(key));
        }
    }
    for (named, has) in &after {
        if !before.iter().any(|(label, _)| label == named) {
            let applies = entry_applies(name, named, None, context);
            let has = Value::Object((*has).clone());
            row(
                rows,
                owned(&[name, named]),
                (None, Some(&has)),
                applies,
                false,
            );
        }
    }
}

/// Every change from `running` (the file running, with saved keys) to
/// `pending` (the staged one), both as `GET /admin/config` shows them, a
/// saved key's text telling two saves apart.
pub(crate) fn changes(
    running: &Map<String, Value>,
    pending: &Map<String, Value>,
    context: &Context<'_>,
) -> Vec<Change> {
    let mut rows = Vec::new();
    for key in union(running, pending) {
        let (had, has) = (running.get(key), pending.get(key));
        if ENTRIES.contains(&key.as_str()) {
            entries(&mut rows, key, (had, has), context);
        } else if had.is_none_or(Value::is_object) && has.is_none_or(Value::is_object) {
            let at = [key.clone()];
            section(&mut rows, &at, (inner(had), inner(has)), context);
        } else if had != has {
            row(
                &mut rows,
                vec![key.clone()],
                (had, has),
                section_applies(key),
                holds_keys(key),
            );
        }
    }
    rows
}

#[cfg(test)]
#[path = "review-by-tests.rs"]
mod by_tests;

#[cfg(test)]
#[path = "review-rows-tests.rs"]
mod rows_tests;
