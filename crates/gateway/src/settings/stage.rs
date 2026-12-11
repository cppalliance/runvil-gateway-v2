//! Staging a settings edit (feature 26, part 26d): `PUT /admin/config`
//! (S-2.7) checks an edited configuration and keeps it as a staged edit,
//! `gateway.toml.next` and, when keys change, `gateway.secrets.toml.next`
//! ([`files`]); nothing takes effect until it is applied (S-2.9, part
//! 26e). The review (`GET /admin/config-pending`, `GET /admin/config-dirty`,
//! S-2.8, [`review`]) and the revert (`POST /admin/config-revert`, S-2.10)
//! read and delete those files. The routes are in `stage/routes.rs`; the
//! three run one at a time (`super::lock`).
//!
//! A staged edit is refused, in S-2.7's order, when the document holds
//! `active_profile` (S-2.5); when it changes a setting only a hand edit
//! changes (S-2.11, S-11.24, `refusals`); when it gives `[hf] cache_dir`
//! or a new `[hf] token` while an environment variable decides it (S-2.2,
//! S-2.17); and when the whole result fails a check a load would make
//! (S-2.4, S-2.5, S-2.17 to S-2.20), every problem in one answer, with
//! `${NAME}` resolved against the environment and `.env` as they are now.
//! A refusal stages nothing. Keys are handled as [`secrets`] says, the
//! values of headers and of a model's `env` as `hidden_values` says, and
//! a `${NAME}` reference as a key only as `references` allows; the
//! staged file is the file on disk edited as [`document`] says; a key that
//! may not send keys sends none (`keys_sent`, E-3.5). Who staged
//! what is kept with the staged edit (`review::by`, E-1.15). A dry run
//! (`?dry_run=true`, E-1.4, `dry_run`) makes every check and writes
//! nothing.

pub(crate) mod document;
pub(crate) mod files;
pub(crate) mod review;
pub(crate) mod routes;
pub(crate) mod secrets;

use self::review as by;
use self::review::By;
use self::review::Who;
use self::secrets::Keys;
use self::secrets::keys_to_stage;
use crate::settings::Settings;
use crate::settings::SettingsError;
use crate::settings::dot_env;
use crate::settings::dot_env as expand;
use crate::settings::folders::READ_CAP;
use crate::settings::parse_against;
use crate::settings::problem::Place as Spot;
use crate::settings::problem::Problem;
use crate::settings::problem::Problems;
use crate::settings::problem::Refused;
use crate::settings::store::Raw;
use crate::settings::store::Store;
use crate::settings::unsaved_key;
use crate::settings::view as config;
use crate::startup::places::Places;
use serde_json::Map;
use serde_json::Value;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use toml::Table;
/// Where the document sent is in the body: problems point under it (E-1.5).
const DOCUMENT: &str = "/config";

/// How to fix a document holding `active_profile` (E-1.5).
const ACTIVE_PROFILE_HINT: &str = "Leave active_profile out of the document.";

/// S-2.7's refusal of a setting only a hand edit changes.
const HAND_EDIT: &str = "these settings can only be changed by editing gateway.toml";

/// How to fix a change to a setting only a hand edit changes (E-1.5).
const HAND_EDIT_HINT: &str =
    "Send it as GET /admin/config shows it; only a hand edit of gateway.toml may change it.";

/// How to fix a value an environment variable decides (E-1.5).
const SET_BY_ENVIRONMENT_HINT: &str = "Leave it as it is while the environment variable is set.";

/// S-2.5's problem with a document holding `active_profile`.
const ACTIVE_PROFILE: &str =
    "active_profile is not a setting: the profile is chosen with POST /admin/switch-profile";

/// What staging reads besides the document sent.
pub(crate) struct Place<'a> {
    /// The settings file; `.env` is beside it.
    pub(crate) settings_file: &'a Path,
    /// The saved keys.
    pub(crate) store: &'a Store,
    /// The places as the environment gives them (the Hugging Face cache's
    /// included), before any settings: for S-2.20's overlap check.
    pub(crate) places: &'a Places,
    /// The environment.
    pub(crate) var: &'a dyn Fn(&str) -> Option<String>,
    /// The environment, for paths.
    pub(crate) var_os: &'a dyn Fn(&str) -> Option<OsString>,
    /// When the request stops waiting: past it, nothing is staged.
    pub(crate) deadline: Option<std::time::Instant>,
}

/// Why an edit was not staged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// 400 `malformed_request`: the body is not a document.
    Malformed(String),
    /// 422 `config_write_rejected`, with the message and the list (E-1.5).
    Rejected(Refused),
    /// 422 `set_by_environment`, with the message and the list.
    SetByEnvironment(Refused),
    /// 500 `config_read_error`: the settings file cannot be read; why,
    /// for the log.
    Unreadable(String),
    /// 500 `config_write_error`: a staged file cannot be written; why.
    NotWritten(String),
    /// The request's time limit passed before anything was written.
    Late,
    /// 403 `api_key_scope_refused`: new key text from a key that may not
    /// send keys (E-3.5), at these pointers into the body.
    KeysNotAllowed(Vec<String>),
    /// 403 `sign_in_required`: an edit that turns the public address on,
    /// from a caller without the sign-in cookie (S-3.21).
    SignInRequired,
}

/// The `config` object of the request body `body` (S-2.7).
fn document_of(body: &[u8]) -> Result<Map<String, Value>, Refusal> {
    let value: Value = serde_json::from_slice(body)
        .map_err(|error| Refusal::Malformed(format!("the body is not JSON: {error}")))?;
    let Value::Object(mut body) = value else {
        return Err(Refusal::Malformed(
            "the body must be a JSON object with a `config` object".to_owned(),
        ));
    };
    match body.remove("config") {
        Some(Value::Object(config)) => Ok(config),
        _ => Err(Refusal::Malformed(
            "the body has no `config` object: send the whole configuration, as GET /admin/config gives it".to_owned(),
        )),
    }
}

/// A staging write checked, nothing written yet.
pub(crate) struct Ready {
    /// The staged settings file's text.
    text: String,
    /// The settings file's text it is made from.
    disk_text: String,
    /// The staged keys; `None` when they are the saved keys.
    keys: Option<Vec<Raw>>,
    /// The staged settings file.
    pub(crate) table: Table,
    /// Every key as it would be once applied.
    pub(crate) future: Vec<Raw>,
    /// Who staged what, this write included (E-1.15).
    pub(crate) who: Who,
    /// What an import left out or kept (E-1.21); empty for other writes.
    pub(crate) imported: Imported,
}

/// Stages the edit in `body` (S-2.7) as the Gateway's own key would.
#[cfg(test)]
pub(crate) fn stage(place: &Place<'_>, body: &[u8]) -> Result<Vec<PathBuf>, Refusal> {
    stage_as(place, body, &By::kind(by::Kind::GatewayKey))
}

/// Stages the edit in `body` (S-2.7) for `caller`: the staged files
/// written, or the refusal; nothing is staged when refused.
pub(crate) fn stage_as(
    place: &Place<'_>,
    body: &[u8],
    caller: &By,
) -> Result<Vec<PathBuf>, Refusal> {
    write(place, &ready(place, body, caller, (Keys::Sealed, false))?)
}

/// Stages the import in `body` (E-1.21) for `caller`: the staged files
/// written and what the import left out or kept, or the refusal; nothing
/// is staged when refused.
pub(crate) fn import_as(
    place: &Place<'_>,
    body: &[u8],
    caller: &By,
) -> Result<(Vec<PathBuf>, Imported), Refusal> {
    let ready = ready(place, body, caller, (Keys::Sealed, true))?;
    Ok((write(place, &ready)?, ready.imported))
}

/// Writes the staged files of `ready`, unless the request stopped waiting.
fn write(place: &Place<'_>, ready: &Ready) -> Result<Vec<PathBuf>, Refusal> {
    // A request that stopped waiting stages nothing (decision 13).
    if place
        .deadline
        .is_some_and(|deadline| std::time::Instant::now() >= deadline)
    {
        return Err(Refusal::Late);
    }
    self::files::write_by(
        place.settings_file,
        place.store,
        (&ready.text, &ready.disk_text),
        ready.keys.as_deref(),
        &ready.who,
    )
    .map_err(Refusal::NotWritten)
}

/// The edit in `body` checked as staging it for `caller` would check it
/// (a dry run, E-1.4), as an import (E-1.21) when `import`, with nothing
/// written: what would be staged, or the same refusal.
pub(crate) fn try_stage(
    place: &Place<'_>,
    body: &[u8],
    caller: &By,
    import: bool,
) -> Result<Ready, Refusal> {
    ready(place, body, caller, (Keys::StandIn, import))
}

/// Every check of staging the edit in `body` for `caller`, nothing
/// written; new keys held as `how` says, as an import when `import`.
fn ready(
    place: &Place<'_>,
    body: &[u8],
    caller: &By,
    (how, import): (Keys, bool),
) -> Result<Ready, Refusal> {
    let mut sent = document_of(body)?;
    let path = place.settings_file;
    // Each problem points into the document as sent (E-1.5).
    let listed = |message: String, problems: &Problems| Refused {
        message,
        errors: problems.listed(Some(DOCUMENT)),
    };
    let rejected = |problems: Problems| {
        let message = SettingsError::Invalid {
            path: path.to_path_buf(),
            problems: problems.clone(),
        };
        Refusal::Rejected(listed(message.to_string(), &problems))
    };
    if sent.contains_key("active_profile") {
        let mut problems = Problems::default();
        let at = Spot::key(&["active_profile"]);
        problems.add(Problem::at(at, ACTIVE_PROFILE).hinted(ACTIVE_PROFILE_HINT));
        return Err(rejected(problems));
    }
    // Keys never pass through a key that may not send them (E-3.5).
    if !caller.may_send_keys() {
        let found = self::secrets::sent_keys(&sent);
        if !found.is_empty() {
            return Err(Refusal::KeysNotAllowed(found));
        }
    }
    let (disk_text, disk) = config::read_text(path).map_err(Refusal::Unreadable)?;
    let mut imported = Imported::default();
    if import {
        imported.kept_from_disk = self::keep_from_disk(&mut sent, &disk);
    }
    let applied = place.store.raw();
    let staged_keys = self::files::staged_edit(path, place.store)
        .ok()
        .flatten()
        .and_then(|(_, keys)| keys);
    let staged_text = self::files::read_next(path).ok().flatten();
    let staged_file: Option<Table> = staged_text.as_deref().and_then(|text| text.parse().ok());
    let mut wanted = sent.clone();
    let mut plan = self::secrets::plan_as(
        &mut wanted,
        &self::secrets::Current {
            disk: &disk,
            applied: applied.as_deref().unwrap_or_default(),
            staged: staged_keys.as_deref(),
            staged_file: staged_file.as_ref(),
        },
        import,
    );
    let current = staged_file.as_ref().unwrap_or(&disk);
    let missing = import.then_some(&mut plan.missing);
    let kept = self::secrets::keep_as(&mut wanted, current, &disk, missing);
    plan.problems.extend(kept);
    imported.secrets_missing = std::mem::take(&mut plan.missing);
    // A setting kept from disk keeps the file's own reference (E-1.21).
    let checked_refs = self::without(&sent, &imported.kept_from_disk);
    plan.problems
        .extend(self::document::added(&checked_refs, current));
    let text = self::document::merged(&disk_text, &wanted).map_err(Refusal::Unreadable)?;
    let staged: Table = text.parse().unwrap_or_default();
    if let Some(refused) = hand_edited(&self::document::hand_edits(&sent, &disk, &staged)) {
        return Err(Refusal::Rejected(refused));
    }
    // Only the owner turns the public address on (S-3.21).
    if caller.kind != by::Kind::Page && self::document::turns_tunnel_on(current, &staged) {
        return Err(Refusal::SignInRequired);
    }
    if let Some(refused) = self::document::set_by_environment(&sent, &disk, place) {
        return Err(refused);
    }
    if plan.new_hf_token && self::document::token_set_by(&disk, place.var) {
        return Err(self::document::one(
            Spot::key(&["hf", "token"]),
            "The Hugging Face token is set by the environment variable HF_TOKEN.".to_owned(),
        ));
    }
    let (mut problems, _) = checked(place, &text, (&disk, &staged), plan.problems);
    problems.extend(star_keys(&staged));
    if !problems.is_empty() {
        return Err(rejected(problems));
    }
    let keys = keys_to_stage(place.store, &plan.keys, &applied, how)?;
    let saved = applied.unwrap_or_default();
    let future = keys.clone().unwrap_or_else(|| saved.clone());
    let who = match (&staged_file, staged_text.as_deref()) {
        (Some(before), text) => {
            let before = (before, staged_keys.as_deref().unwrap_or(&saved));
            credited(path, (before, text), (&staged, &future), caller)
        }
        (None, _) => Who::new(caller),
    };
    Ok(Ready {
        text,
        disk_text,
        keys,
        table: staged,
        future,
        who,
        imported,
    })
}

/// The refusal of a write changing the settings only a hand edit changes,
/// `hand` (S-2.11), one problem for each, pointing into the document as
/// sent (E-1.5); `None` when there are none.
fn hand_edited(hand: &[(String, Spot)]) -> Option<Refused> {
    if hand.is_empty() {
        return None;
    }
    let mut problems = Problems::default();
    for (name, at) in hand {
        let problem = Problem::at(at.clone(), format!("{HAND_EDIT}: {name}"));
        problems.add(problem.hinted(HAND_EDIT_HINT));
    }
    let names: Vec<&str> = hand.iter().map(|(name, _)| name.as_str()).collect();
    Some(Refused {
        message: format!("{HAND_EDIT}: {}", names.join(", ")),
        errors: problems.listed(Some(DOCUMENT)),
    })
}

/// Who staged what after a write by `caller` that turns the staged edit
/// `before` (its table and keys, and its text, whose record says who
/// staged it so far) into `after` (its table and keys): the paths it
/// changes take the caller (E-1.15). A record written before this build
/// keeps no one: its changes stay credited to no one until a write
/// changes them.
fn credited(
    path: &Path,
    ((before, keys), text): ((&Table, &[Raw]), Option<&str>),
    (after, future): (&Table, &[Raw]),
    caller: &By,
) -> Who {
    let earlier = text
        .and_then(|text| self::files::who_for(path, text).ok().flatten())
        .unwrap_or_else(Who::unknown);
    let before = self::review::marked(before, keys);
    let after = self::review::marked(after, future);
    earlier.after(&by::changed(&before, &after), caller)
}

/// S-2.9 step 1: the staged file `text` checked once more as a whole
/// against the file on disk now, `disk`: every check a load makes, as
/// staging makes them, and no `"***"` written as a key (S-2.7). (A file
/// edited by hand since staging is refused before this, so the settings
/// only a hand edit changes are as staging checked them.) The refusal,
/// `Rejected` with S-2.7's message, or the settings the staged file gives
/// (without saved keys, and with a stand-in key when it has none). The
/// apply sends no body, so the list's pointers are all `""` (E-1.5).
pub(crate) fn recheck(place: &Place<'_>, text: &str, disk: &Table) -> Result<Settings, Refusal> {
    let staged: Table = text.parse().unwrap_or_default();
    let (mut problems, settings) = checked(place, text, (disk, &staged), Problems::default());
    problems.extend(star_keys(&staged));
    if let (true, Some(settings)) = (problems.is_empty(), settings) {
        return Ok(settings);
    }
    let errors = problems.listed(None);
    let message = SettingsError::Invalid {
        path: place.settings_file.to_path_buf(),
        problems,
    };
    Err(Refusal::Rejected(Refused {
        message: message.to_string(),
        errors,
    }))
}

/// The text written at `[hf] cache_dir` in `table`.
fn cache_text(table: &Table) -> Option<&toml::Value> {
    table.get("hf")?.as_table()?.get("cache_dir")
}

/// Every problem of the staged file `text` (S-2.4), checked as a load
/// would check it, with the file on disk `disk` to compare models with
/// (S-11.16, S-11.21), S-2.17's checks when the edit changes the cache
/// (the table `staged`), S-2.20's overlaps, S-19.16's steps on disk for
/// the scan folders it adds (`scan_disk`), and `more` (the keys'). A
/// problem found twice is said once. Also the settings it gives, when it
/// could be read as settings.
fn checked(
    place: &Place<'_>,
    text: &str,
    (disk, staged): (&Table, &Table),
    more: Problems,
) -> (Problems, Option<Settings>) {
    let mut problems = Problems::default();
    if text.len() > READ_CAP {
        problems.push(
            "the settings file would be larger than 1 MiB, which the Gateway cannot read"
                .to_owned(),
        );
    }
    let dot_env = dot_env::read(&dot_env::beside(place.settings_file));
    let values = dot_env.values;
    let var = |name: &str| {
        (place.var)(name).or_else(|| {
            values
                .iter()
                .find(|(found, _)| found == name)
                .map(|(_, value)| value.clone())
        })
    };
    let mut on_disk = disk.clone();
    expand::expand(&mut on_disk, &var, &mut Problems::default());
    let cache = cache_text(staged).filter(|value| cache_text(disk) != Some(*value));
    let cache_problem = cache.map(|value| {
        value
            .as_str()
            .and_then(|text| self::problem(text, &place.places.home, place.var_os))
    });
    let parsed = parse_against(
        place.settings_file,
        text,
        &var,
        dot_env.problems,
        &mut unsaved_key,
        Some(&on_disk),
    );
    let settings = match parsed {
        Ok(settings) => Some(settings),
        Err(SettingsError::Invalid {
            problems: found, ..
        }) => {
            problems.extend(found);
            None
        }
        Err(other) => {
            problems.push(other.to_string());
            None
        }
    };
    // S-2.20, judged from the staged folders whatever else is wrong; after
    // a failed check of S-2.17 on the cache, its first problem is said.
    if !matches!(cache_problem, Some(Some(_))) {
        problems.extend(overlaps(place, staged, &var));
    }
    // S-19.16's steps on disk for the scan folders the edit adds.
    let mut resolved = staged.clone();
    expand::expand(&mut resolved, &var, &mut Problems::default());
    problems.extend(self::problems(place, &resolved, &on_disk));
    if let Some(found) = cache_problem {
        // S-2.17's own checks take the place of the start-up ones.
        problems.retain(|problem| !problem.message.starts_with("hf.cache_dir ("));
        if let Some(found) = found {
            problems.at(Spot::key(&["hf", "cache_dir"]), found);
        }
    }
    problems.extend(more);
    // Values quoted as written, never what a reference gave (S-2.12).
    let used = expand::used(&[staged, disk], &var);
    problems.rewrite(|message| expand::written_back(message, &used));
    problems.dedupe();
    (problems, settings)
}

use crate::settings::Folders;
use crate::settings::view::STARS;
/// S-2.20's problems of the folders the staged file `staged` places, its
/// references resolved through `var`, each at the folder setting involved.
pub(crate) fn overlaps(
    place: &Place<'_>,
    staged: &Table,
    var: &dyn Fn(&str) -> Option<String>,
) -> Vec<Problem> {
    let mut resolved = staged.clone();
    expand::expand(&mut resolved, var, &mut Problems::default());
    let section = |name: &str| resolved.get(name).and_then(toml::Value::as_table);
    let text = |name: &str, key: &str| {
        section(name)
            .and_then(|table| table.get(key))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    let scan_dirs = section("local").and_then(|local| local.get("scan_dirs"));
    let folders = Folders::checked(
        text("local", "cache_dir"),
        text("local", "model_storage_dir"),
        text("hf", "cache_dir"),
        scan_dirs,
        &mut Problems::default(),
    );
    let folder = place
        .settings_file
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let placed = folders.placed(&place.places.home, folder);
    place
        .places
        .clone()
        .with_folders(&placed)
        .overlapping(place.var_os)
        .into_iter()
        .map(|(key, problem)| {
            // The folder setting involved that the document gives: the
            // `[local]` one, else the cache (E-1.5).
            let written = |name: &str, key: &str| {
                staged
                    .get(name)
                    .and_then(toml::Value::as_table)
                    .is_some_and(|table| table.contains_key(key))
            };
            let at = if written("local", key) {
                Spot::key(&["local", key])
            } else if written("hf", "cache_dir") {
                Spot::key(&["hf", "cache_dir"])
            } else {
                Spot::whole()
            };
            Problem::at(at, problem)
        })
        .collect()
}

/// A problem for each key in the staged file `staged` written as `"***"`,
/// which stands for a key and is never one (S-2.7): it would otherwise be
/// sent to a provider as the key. The values of `headers` and `env` are
/// keys too (OVERNIGHT-DECISIONS.md 397).
pub(crate) fn star_keys(staged: &Table) -> Problems {
    let mut found = Problems::default();
    stars_in(staged, ("", &Spot::whole(), false), &mut found);
    found
}

/// [`star_keys`] for `table`, at `path` (named so in messages) and
/// `spot`; every value in it is a key when `all`.
fn stars_in(table: &Table, (path, spot, all): (&str, &Spot, bool), found: &mut Problems) {
    for (key, value) in table {
        let here = if path.is_empty() {
            key.clone()
        } else {
            format!("{path}.{key}")
        };
        let at = spot.clone().then(key);
        match value {
            toml::Value::String(text)
                if text == STARS && (all || matches!(key.as_str(), "api_key" | "token")) =>
            {
                found.at(at, format!(
                    "{here}: \"***\" stands for a key and is never written as one; send the key itself, or \"***\" only where a key is kept"
                ));
            }
            toml::Value::Table(inner) => {
                stars_in(inner, (&here, &at, config::holds_keys(key)), found);
            }
            toml::Value::Array(items) => {
                for (index, item) in items.iter().enumerate() {
                    if let Some(inner) = item.as_table() {
                        let named = config::label(
                            inner.get("id").and_then(toml::Value::as_str),
                            inner.get("name").and_then(toml::Value::as_str),
                            index,
                        );
                        let entry = format!("{here}.{named}");
                        stars_in(inner, (&entry, &at.clone().at(index), false), found);
                    }
                }
            }
            _ => {}
        }
    }
}

use self::review::Change;
use self::review::Review;
use crate::http::error::ApiError;
use crate::http::registry::operation::Parameter;
use crate::http::registry::operation::schema;
use crate::settings::revision;
use axum::http::request::Parts;
use schemars::JsonSchema;
use serde::Serialize;
/// `?dry_run=` on a staging write (E-1.4), for the OpenAPI document.
pub(crate) const QUERY: Parameter = Parameter {
    name: "dry_run",
    description: "true to make every check and answer the changes the review would then show, staging nothing; a dry run needs no revision, but one sent is checked.",
    required: false,
    schema: schema::<bool>,
    example: "true",
};

/// `?import=` on `PUT /admin/config` (E-1.21), for the OpenAPI document.
pub(crate) const IMPORT: Parameter = Parameter {
    name: "import",
    description: "true to stage an export (get_config's config, perhaps from another computer): a key sent as \"***\" with none here to keep is staged without one and listed in secrets_missing, and settings only a hand edit may change are kept as they are here and listed in kept_from_disk, instead of refusing the write.",
    required: false,
    schema: schema::<bool>,
    example: "true",
};

/// What a staging write asks for.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    /// Whether it is a dry run.
    pub(crate) dry_run: bool,
    /// Whether it is an import (E-1.21).
    pub(crate) import: bool,
    /// The revisions it names (E-1.2).
    pub(crate) revision: Option<Vec<String>>,
}

/// What the staging write `parts` asks for: a dry run or not, and the
/// revision, needed unless it is a dry run.
///
/// # Errors
///
/// 400 `malformed_request` when `?dry_run=` or `?import=` is not `true`
/// or `false`; the revision's own refusals (E-1.2).
pub(crate) fn asked(parts: &Parts) -> Result<Asked, ApiError> {
    let query = parts.uri.query().unwrap_or_default();
    let flag = |name: &str| match crate::auth::query_value(query, name).as_deref() {
        None | Some("false") => Ok(false),
        Some("true") => Ok(true),
        Some(_) => Err(ApiError::malformed(format!("{name} must be true or false"))),
    };
    let dry_run = flag("dry_run")?;
    let import = flag("import")?;
    // A dry run needs no revision, but one sent is checked (E-1.2).
    Ok(Asked {
        dry_run,
        import,
        revision: revision::asked(parts, !dry_run)?,
    })
}

/// What the review would show after a staging write (E-1.4).
#[derive(Debug)]
pub(crate) struct DryRun {
    /// Its rows.
    pub(crate) changes: Vec<Change>,
    /// Whether a change waits for the next start.
    pub(crate) restart_required: bool,
    /// What an import would leave out or keep (E-1.21).
    pub(crate) imported: self::Imported,
}

/// The answer to a dry run (E-1.4).
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct DryRunAnswer {
    /// Always true: nothing was staged.
    pub(crate) dry_run: bool,
    /// The settings' revision now, unchanged (E-1.1).
    pub(crate) revision: String,
    /// The rows the review would show after the write (E-1.15); keys only
    /// as "***" or null.
    pub(crate) changes: Vec<Change>,
    /// Whether a change would wait for the next start.
    pub(crate) restart_required: bool,
    /// For an import, what it would leave out or keep (E-1.21).
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub(crate) imported: Option<self::Imported>,
}

/// A dry run of staging `body` for `caller` (E-1.4): every check staging
/// makes, then the review's rows against what runs (`review`), nothing
/// written; or the refusal staging would give.
#[cfg(test)]
pub(crate) fn dry_run(
    place: &Place<'_>,
    body: &[u8],
    caller: &By,
    review: &Review<'_>,
) -> Result<DryRun, Refusal> {
    dry_run_as(place, body, (caller, false), review)
}

/// A dry run (E-1.4) of staging `body` for `caller`, as an import (E-1.21)
/// when `import`: every check, then the review's rows against what runs
/// (`review`), nothing written; or the refusal staging would give.
pub(crate) fn dry_run_as(
    place: &Place<'_>,
    body: &[u8],
    (caller, import): (&By, bool),
    review: &Review<'_>,
) -> Result<DryRun, Refusal> {
    let ready = try_stage(place, body, caller, import)?;
    let applied = place.store.raw().unwrap_or_default();
    let changes = review::rows_of(
        review,
        &applied,
        (&ready.table, &ready.future),
        Some(&ready.who),
    );
    let restart_required = changes.iter().any(Change::needs_restart);
    Ok(DryRun {
        changes,
        restart_required,
        imported: ready.imported,
    })
}

use crate::settings::folders as network;
use crate::settings::protected;
use std::path::Component;
/// The setting.
const HF_CACHE_SETTING: &str = "hf.cache_dir";

/// The problem with the staged cache folder `text`, if any, with `~` read
/// as `home` and the system's variables read through `var`.
pub(crate) fn problem(
    text: &str,
    home: &Path,
    var: &dyn Fn(&str) -> Option<OsString>,
) -> Option<String> {
    let text = text.trim();
    if text.is_empty() {
        return Some("Choose a cache folder.".to_owned());
    }
    if network::is_network_path(text) {
        return Some(
            "A network or device path can't be the Hugging Face cache: only folders on this computer's drives may be named (Windows would contact the computer it names).".to_owned(),
        );
    }
    let path = crate::settings::folders::expand(text, home);
    if !path.is_absolute() {
        return Some("The Hugging Face cache folder must be an absolute path.".to_owned());
    }
    if protected::is_private(&path) {
        return Some(protected::private_problem(HF_CACHE_SETTING, text));
    }
    let only_root = path
        .components()
        .all(|part| matches!(part, Component::Prefix(_) | Component::RootDir));
    if only_root {
        return Some("Choose a folder inside the filesystem or drive root.".to_owned());
    }
    if protected::system_folder(&path, var).is_some() {
        return Some("System folders cannot be used for model downloads.".to_owned());
    }
    if protected::credential_folder(&path) {
        return Some("Credential or config folders cannot be used for model downloads.".to_owned());
    }
    // From here the disk is looked at: never on a drive with no device now
    // (Windows would reconnect a network drive and sign in to it).
    if network::untouchable(&path) {
        return Some(
            "A network or device path can't be the Hugging Face cache: only folders on this computer's drives may be named (Windows would contact the computer it names).".to_owned(),
        );
    }
    if !path.parent().is_some_and(Path::is_dir) {
        return Some("The parent folder does not exist.".to_owned());
    }
    if path.exists() && !path.is_dir() {
        return Some("The selected cache location is not a folder.".to_owned());
    }
    None
}

use self::document::at;
use crate::settings::view::entries::SETTINGS;
use crate::settings::view::label;
/// What an import left out or kept (E-1.21).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
pub(crate) struct Imported {
    /// The key settings staged without a value: `"***"` with no key on
    /// this computer to keep.
    pub(crate) secrets_missing: Vec<String>,
    /// The settings only a hand edit changes that the import gave
    /// differently, left as they are on disk.
    pub(crate) kept_from_disk: Vec<String>,
}

/// Sets each setting only a hand edit changes in `sent` (the document
/// sent) to its value on disk (`disk`, as `GET /admin/config` shows it),
/// and each model's `env` to the same model's on disk (none for a model
/// not on disk); the names of those that differed, in order.
pub(crate) fn keep_from_disk(sent: &mut Map<String, Value>, disk: &Table) -> Vec<String> {
    let shown = config::object(disk, &|text| text.to_owned());
    let mut kept = Vec::new();
    for setting in SETTINGS.iter().filter(|setting| setting.hand_edit) {
        let on_disk = at(&shown, setting.name).cloned();
        if at(sent, setting.name) != on_disk.as_ref() {
            set_at(sent, setting.name, on_disk);
            kept.push(setting.name.to_owned());
        }
    }
    let models: Vec<(String, Option<Value>)> = shown
        .get("local_model")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|model| {
            let name = model.get("name")?.as_str()?.to_owned();
            Some((name, model.get("env").cloned()))
        })
        .collect();
    let Some(Value::Array(sent_models)) = sent.get_mut("local_model") else {
        return kept;
    };
    for (index, model) in sent_models.iter_mut().enumerate() {
        let Some(model) = model.as_object_mut() else {
            continue;
        };
        let name = model.get("name").and_then(Value::as_str);
        let on_disk = models
            .iter()
            .find(|(had, _)| Some(had.as_str()) == name)
            .and_then(|(_, env)| env.clone());
        let sent_env = model.get("env").filter(|env| !env.is_null());
        if sent_env != on_disk.as_ref() {
            let named = label(None, name, index);
            match on_disk {
                Some(env) => model.insert("env".to_owned(), env),
                None => model.remove("env"),
            };
            kept.push(format!("local_model.{named}.env"));
        }
    }
    kept
}

/// `sent` without the settings `kept` names (as [`keep_from_disk`] names
/// them): their values come from the file on disk, so a `${NAME}`
/// reference in one is the owner's own and is not checked against the
/// staged edit (decision 406 applies to the rest).
pub(crate) fn without(sent: &Map<String, Value>, kept: &[String]) -> Map<String, Value> {
    let mut left = sent.clone();
    for name in kept {
        let env = name
            .strip_prefix("local_model.")
            .and_then(|rest| rest.strip_suffix(".env"));
        let Some(model) = env else {
            set_at(&mut left, name, None);
            continue;
        };
        let Some(Value::Array(models)) = left.get_mut("local_model") else {
            continue;
        };
        for (index, entry) in models.iter_mut().enumerate() {
            let Some(entry) = entry.as_object_mut() else {
                continue;
            };
            if label(None, entry.get("name").and_then(Value::as_str), index) == model {
                entry.remove("env");
            }
        }
    }
    left
}

/// Sets `name` (`<section>.<key>`, with the section's own dots) in
/// `object` to `value`, or removes it for none.
fn set_at(object: &mut Map<String, Value>, name: &str, value: Option<Value>) {
    let mut parts: Vec<&str> = name.split('.').collect();
    let Some(key) = parts.pop() else {
        return;
    };
    let mut here = object;
    for part in parts {
        if value.is_none() && !here.contains_key(part) {
            return;
        }
        let next = here
            .entry(part.to_owned())
            .or_insert_with(|| Value::Object(Map::new()));
        if !next.is_object() {
            *next = Value::Object(Map::new());
        }
        let Some(next) = next.as_object_mut() else {
            return;
        };
        here = next;
    }
    match value {
        Some(value) => {
            here.insert(key.to_owned(), value);
        }
        None => {
            here.remove(key);
        }
    }
}

use crate::library::disk::scan::FolderSource;
use crate::library::disk::scan::checked_against;
use crate::settings::folders::accepted;
use crate::settings::folders::placed;
use crate::settings::protected::is_at_or_inside;
use crate::settings::protected::system_folders;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::sync::mpsc;
use std::time::Duration;
use std::time::Instant;
/// How long a staged edit waits for its new folders, in all.
pub(crate) const WAIT: Duration = Duration::from_secs(10);

/// The setting's name in messages.
const SETTING: &str = "local.scan_dirs";

/// S-19.16 step 10's message, also for a folder not answered in time.
const NOT_READABLE: &str = "Path is not readable";

/// What runs S-19.16's steps on disk for one folder: its text and where it
/// leads; the folder as resolved, or the refusal's message.
pub(crate) type Check = Arc<dyn Fn(&str, &Path) -> Result<PathBuf, String> + Send + Sync>;

/// The folders being looked at now, by any staged edit.
static LOOKING: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// The right to look at one folder; free again once dropped.
struct Claim(PathBuf);

impl Claim {
    /// The right to look at `folder`, unless a look at it runs already.
    fn take(folder: &Path) -> Option<Self> {
        let mut looking = LOOKING.lock().unwrap_or_else(PoisonError::into_inner);
        if looking.iter().any(|other| same(other, folder)) {
            return None;
        }
        looking.push(folder.to_path_buf());
        Some(Self(folder.to_path_buf()))
    }
}

impl Drop for Claim {
    fn drop(&mut self) {
        let mut looking = LOOKING.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = looking.iter().position(|other| *other == self.0) {
            looking.swap_remove(at);
        }
    }
}

/// Whether `one` and `other` are the same folder, from their text (letter
/// case ignored on Windows).
fn same(one: &Path, other: &Path) -> bool {
    is_at_or_inside(one, other) && is_at_or_inside(other, one)
}

/// The problems of S-19.16's steps on disk for the folders the staged file
/// `staged` adds or changes against the file on disk `disk` (both with
/// their references resolved), the system's variables read through the
/// place's `var_os`.
pub(crate) fn problems(place: &Place<'_>, staged: &Table, disk: &Table) -> Vec<Problem> {
    let systems = system_folders(place.var_os);
    let check: Check = Arc::new(move |text: &str, at: &Path| {
        checked_against(text, at, FolderSource::File, &systems)
    });
    let limit = place.deadline.map_or(WAIT, |deadline| {
        WAIT.min(deadline.saturating_duration_since(Instant::now()))
    });
    problems_with(place, staged, disk, limit, &check)
}

/// [`problems`], each folder looked at by `check`, all waited for at most
/// `limit`.
pub(crate) fn problems_with(
    place: &Place<'_>,
    staged: &Table,
    disk: &Table,
    limit: Duration,
    check: &Check,
) -> Vec<Problem> {
    let home = &place.places.home;
    let base = place
        .settings_file
        .parent()
        .unwrap_or_else(|| Path::new(""));
    let listed = |table: &Table| {
        accepted(
            table
                .get("local")
                .and_then(toml::Value::as_table)
                .and_then(|local| local.get("scan_dirs")),
        )
    };
    let saved: Vec<PathBuf> = listed(disk)
        .into_iter()
        .map(|(_, text, _)| placed(&text, home, base))
        .collect();
    let mut new: Vec<(usize, String, PathBuf)> = Vec::new();
    for (index, text, _) in listed(staged) {
        let at = placed(&text, home, base);
        let known = saved
            .iter()
            .chain(new.iter().map(|(_, _, earlier)| earlier));
        if !known.into_iter().any(|folder| same(folder, &at)) {
            new.push((index, text, at));
        }
    }
    if new.is_empty() {
        return Vec::new();
    }
    let answers = looked_at(&new, limit, check);
    new.into_iter()
        .zip(answers)
        .filter_map(|((index, text, _), answer)| {
            let message = match answer {
                Some(Ok(_)) => return None,
                Some(Err(message)) => message,
                None => {
                    tracing::warn!(
                        "the scan folder {text} did not answer in time; the staged edit is refused"
                    );
                    NOT_READABLE.to_owned()
                }
            };
            let at = Spot::setting(SETTING).at(index);
            Some(Problem::at(at, format!("{SETTING} ({text}): {message}")))
        })
        .collect()
}

/// Each folder of `new` looked at by `check` on a thread of its own, all
/// waited for at most `limit`: its answer, `None` when it gave none in time
/// (or a look at it from an earlier edit still runs).
fn looked_at(
    new: &[(usize, String, PathBuf)],
    limit: Duration,
    check: &Check,
) -> Vec<Option<Result<PathBuf, String>>> {
    let deadline = Instant::now() + limit;
    let (sender, received) = mpsc::channel();
    let mut answers: Vec<Option<Result<PathBuf, String>>> = vec![None; new.len()];
    let mut waiting = 0usize;
    for (slot, (_, text, at)) in new.iter().enumerate() {
        let Some(claim) = Claim::take(at) else {
            continue;
        };
        let (sender, check, text, at) =
            (sender.clone(), Arc::clone(check), text.clone(), at.clone());
        let started = std::thread::Builder::new()
            .name("scan-folder-check".to_owned())
            .spawn(move || {
                let _claim = claim;
                let _ = sender.send((slot, check(&text, &at)));
            });
        match started {
            Ok(_) => waiting += 1,
            Err(error) => tracing::warn!("a scan folder's check could not start: {error}"),
        }
    }
    drop(sender);
    while waiting > 0 {
        let left = deadline.saturating_duration_since(Instant::now());
        let Ok((slot, answer)) = received.recv_timeout(left) else {
            break;
        };
        if let Some(place) = answers.get_mut(slot) {
            *place = Some(answer);
        }
        waiting -= 1;
    }
    answers
}

#[cfg(test)]
mod hf_cache_tests {
    use std::fs;
    use std::path::Path;

    use super::problem;
    use crate::llama::scratch::Scratch;

    #[test]
    fn s2_17_the_checks_on_a_staged_cache_in_order() {
        let scratch = Scratch::new("stage-hf-cache");
        let home = scratch.path();
        let none = |_: &str| None;
        let check = |text: &str| problem(text, home, &none);
        assert_eq!(check("  ").as_deref(), Some("Choose a cache folder."));
        assert_eq!(
            check("relative/hub").as_deref(),
            Some("The Hugging Face cache folder must be an absolute path.")
        );
        let root = if cfg!(windows) { "C:\\" } else { "/" };
        assert_eq!(
            check(root).as_deref(),
            Some("Choose a folder inside the filesystem or drive root.")
        );
        let credential = home.join(".ssh").join("hub");
        assert_eq!(
            check(&credential.to_string_lossy()).as_deref(),
            Some("Credential or config folders cannot be used for model downloads.")
        );
        let lost = home.join("missing").join("hub");
        assert_eq!(
            check(&lost.to_string_lossy()).as_deref(),
            Some("The parent folder does not exist.")
        );
        let file = home.join("a-file");
        fs::write(&file, "x").unwrap();
        assert_eq!(
            check(&file.to_string_lossy()).as_deref(),
            Some("The selected cache location is not a folder.")
        );
        // A folder not there yet, in a folder that is, is accepted; `~` is
        // the home folder.
        assert_eq!(check(&home.join("hub").to_string_lossy()), None);
        assert_eq!(check("~/hub"), None);
        assert!(!Path::new(&home.join("hub")).exists());
        if cfg!(windows) {
            assert!(
                check(r"\\server\share\hub")
                    .unwrap()
                    .starts_with("A network or device path")
            );
            assert_eq!(
                problem(r"C:\Windows\hub", home, &none).as_deref(),
                Some("System folders cannot be used for model downloads.")
            );
        }
    }
}

#[cfg(test)]
#[path = "stage-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "stage/errors-tests.rs"]
mod errors_tests;

#[cfg(test)]
#[path = "stage/environment-tests.rs"]
mod environment_tests;

#[cfg(test)]
#[path = "stage-dry_run-tests.rs"]
mod dry_run_tests;

#[cfg(test)]
#[path = "stage-import-tests.rs"]
mod import_tests;

#[cfg(test)]
#[path = "stage-scan_disk-tests.rs"]
mod scan_disk_tests;
