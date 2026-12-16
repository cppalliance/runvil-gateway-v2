//! What `GET /v1/models` lists:
//! the ready models with a known context, each under its public name,
//! in the library's order (the `[[local_model]]` entries in the
//! file's order, then the other local models, S-9.7), with its entry's own
//! fields and what its file said (`super::fields`); then the online
//! models in `[[model]]` order; then the ready speech
//! models; then one entry per alias whose model is listed, a copy
//! of its model's with `alias_for`.
//! A Hugging Face repo's preferred quant is also listed under the
//! repo's plain name `org/repo`, right after its own entry.
//! No two entries share an `id`: only the model a request naming it
//! reaches keeps it ([`crate::library::names::Matcher`]), and an alias
//! wins over a file's public name. Nothing is read from disk.

use crate::library::hide::public_name;
use crate::library::names::Forms;
use crate::library::names::Matcher;
use crate::library::names::Reached;
use crate::library::names::repo_of;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::State;
use crate::llama::template_check::Thinking;
use crate::settings::Alias;
use crate::settings::online::OnlineModel;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Map;
use serde_json::Value;
use std::sync::PoisonError;
use std::sync::atomic::Ordering;
/// Above this many bytes the list leaves out the fields beyond the
/// contract's.
const EXTRAS_LIMIT: usize = 48 * 1024;

/// The most Workshop's discovery proof reads of the list.
const DISCOVERY_LIMIT: usize = 65_536;

/// One entry of the list, in S-9.2's order.
#[derive(JsonSchema)]
#[schemars(rename = "ModelListEntry")]
#[derive(Serialize)]
pub(in crate::llama) struct ListEntry<'a> {
    /// The model's name, or the public name of a model named by its
    /// file's location.
    id: &'a str,
    object: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    created: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    owned_by: Option<&'static str>,
    kind: &'static str,
    description: &'a str,
    context: u32,
    thinking: Thinking,
    images: bool,
    parallel_tool_calls: bool,
    /// The entry's `max_output`, a whole number from 1 up; left out (never
    /// `null`) when the entry does not set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u64", range(min = 1))]
    max_output: Option<u64>,
    /// The entry's `default_temperature`, a number; left out (never `null`)
    /// when the entry does not set it.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "f64")]
    default_temperature: Option<f64>,
    /// Its quant; left out when not known, or in a list over
    /// 48 KiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    quant: Option<&'a str>,
    /// The context length in its file's header; left out when not known,
    /// or in a list over 48 KiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    native_context: Option<u64>,
    /// For an alias's entry: the `id` of the model it names, as
    /// listed; left out of other entries, and in a list over 48 KiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    alias_for: Option<&'a str>,
}

/// An online model's entry: its `[[model]]` entry's fields, with
/// the capability fields it sets.
#[derive(JsonSchema)]
#[schemars(rename = "OnlineModelListEntry")]
#[derive(Serialize)]
pub(in crate::llama) struct OnlineEntry<'a> {
    id: &'a str,
    object: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    created: Option<u64>,
    /// The id of the endpoint that serves it.
    #[serde(skip_serializing_if = "Option::is_none")]
    owned_by: Option<&'a str>,
    kind: &'a str,
    description: &'a str,
    /// Left out when its entry sets none.
    #[serde(skip_serializing_if = "Option::is_none")]
    context: Option<u64>,
    thinking: &'a str,
    /// `max_output`, `default_temperature`, `images`,
    /// `parallel_tool_calls`, `effort_levels`, `default_effort`,
    /// `adaptive_thinking`, `voices` and `provider`, those set.
    #[serde(flatten)]
    capabilities: &'a Map<String, Value>,
    /// For an alias's entry: the online model it names; left out
    /// of other entries, and in a list over 48 KiB.
    #[serde(skip_serializing_if = "Option::is_none")]
    alias_for: Option<&'a str>,
}

/// A live-transcription model's entry: exactly these three
/// fields, with no `context`, so the Harness client skips it.
#[derive(JsonSchema)]
#[schemars(rename = "SpeechModelListEntry")]
#[derive(Serialize)]
pub(in crate::llama) struct SpeechEntry<'a> {
    id: &'a str,
    object: &'static str,
    /// Always `transcription`.
    kind: &'static str,
}

/// One entry of the list: a local model's, an online model's or a
/// live-transcription model's.
#[derive(JsonSchema)]
#[schemars(rename = "AnyModelListEntry")]
#[derive(Serialize)]
#[serde(untagged)]
pub(in crate::llama) enum AnyListEntry<'a> {
    /// A local model.
    Local(ListEntry<'a>),
    /// An online model.
    Online(OnlineEntry<'a>),
    /// A live-transcription model.
    Speech(SpeechEntry<'a>),
}

/// The model list.
#[derive(JsonSchema)]
#[schemars(rename = "ModelList")]
#[derive(Serialize)]
pub(crate) struct List<'a> {
    object: &'static str,
    data: Vec<AnyListEntry<'a>>,
}

/// A listed local model: its `id`, its context and its listing.
pub(super) type Shown = (String, u32, Listing);

/// A listed local entry: the model's own name and what is shown. Its `id`
/// is the model's public name, or, for a repo's plain-name entry,
/// `org/repo`.
pub(super) type ListedRow = (String, Shown);

/// The model entry an alias's entry copies.
enum Of {
    /// A local model's, under its own name, with its context and listing.
    Local(Shown),
    /// The online model at this place in the online models.
    Online(usize),
}

/// An alias's entry: the alias's name, the listed `id` of its
/// model, and the entry it copies.
pub(super) struct Aliased {
    pub(super) name: String,
    alias_for: String,
    of: Of,
}

impl Models {
    /// The ready models with their listings and known contexts, each with
    /// its name, in the library's order `order` (a model it does not hold
    /// yet after those, in the order the states know it).
    pub(super) fn ready_in(&self, order: &[String]) -> Vec<Shown> {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut ready: Vec<Shown> = entries
            .iter()
            .filter(|entry| entry.state == State::Ready)
            .filter_map(|entry| {
                let listing = entry.listing.clone()?;
                Some((entry.name.clone(), listing.context?, listing))
            })
            .collect();
        drop(entries);
        ready.sort_by_key(|(name, _, _)| place(order, name));
        ready
    }

    /// What the list holds: each ready model under its
    /// public name, in order, one entry per `id`: only the model a request
    /// naming that `id` reaches, not by an alias, keeps it ([`Matcher`],
    /// S-9.10), so a file's public name another model has as its own name,
    /// or an alias has, is left out, and of several files with one public
    /// name the first stays; then the aliases in `aliases` whose model is
    /// listed, in their order.
    pub(super) fn shown(
        &self,
        order: &[String],
        online: &[OnlineModel],
        aliases: &[Alias],
    ) -> (Vec<ListedRow>, Vec<Aliased>) {
        let ready = self.ready_in(order);
        let (local, online_names) = self.names_in(order, online, &ready);
        let loaded = |name: &str| self.is_ready(name);
        let no_code = |_: &str| None;
        let matcher = Matcher::new(&local, &online_names, aliases, &loaded, &no_code);
        let mut shown: Vec<ListedRow> = Vec::new();
        let reaches = |id: &str, name: &str, shown: &[ListedRow]| {
            matcher.alias(id).is_none()
                && matcher.reach(id, Forms::Aliases) == Reached::Local(name.to_owned())
                && !shown.iter().any(|(_, (other, _, _))| other == id)
        };
        for (name, context, listing) in &ready {
            let id = public_name(name);
            if reaches(&id, name, &shown) {
                shown.push((name.clone(), (id, *context, listing.clone())));
            }
            // A repo's plain name, right after its preferred quant (S-9.22,
            // decision 510), with that quant in `quant`.
            if let Some((repo, quant)) = repo_of(name)
                && reaches(repo, name, &shown)
            {
                let mut listing = listing.clone();
                listing.file.quant = Some(quant.to_owned());
                shown.push((name.clone(), (repo.to_owned(), *context, listing)));
            }
        }
        let mut copies: Vec<Aliased> = Vec::new();
        for alias in aliases {
            let of = match matcher.reach(&alias.name, Forms::Aliases) {
                Reached::Local(name) => ready
                    .iter()
                    .find(|(ready, _, _)| *ready == name)
                    .map(|entry| (public_name(&name), Of::Local(entry.clone()))),
                Reached::Online(name) => online
                    .iter()
                    .position(|model| model.name == name)
                    .map(|at| (name, Of::Online(at))),
                Reached::Dangling(_) | Reached::Nothing | Reached::QuantMissing(_) => None,
            };
            let taken = shown.iter().any(|(_, (id, _, _))| *id == alias.name)
                || online_names.contains(&alias.name)
                || copies.iter().any(|other| other.name == alias.name);
            if let Some((alias_for, of)) = of.filter(|_| !taken) {
                copies.push(Aliased {
                    name: alias.name.clone(),
                    alias_for,
                    of,
                });
            }
        }
        (shown, copies)
    }

    /// Every local model a request could name, the ready ones the library
    /// does not hold included (a removed entry still answering is listed
    /// until it stops, S-10.27), and the online models' names.
    pub(super) fn names_in(
        &self,
        order: &[String],
        online: &[OnlineModel],
        ready: &[Shown],
    ) -> (Vec<String>, Vec<String>) {
        let mut local = self.known_in(order);
        for (name, _, _) in ready {
            if !local.contains(name) {
                local.push(name.clone());
            }
        }
        let online_names = online.iter().map(|model| model.name.clone()).collect();
        (local, online_names)
    }

    /// What `GET /v1/models` lists now, as `/admin/status` needs it,
    /// with the library's order `order`, the online models
    /// `online`, the aliases `aliases` and the ready speech models
    /// `speech`: the `id`s of the local models' own entries (not a repo's
    /// plain-name entry, S-9.22, nor an alias's) and of the speech models,
    /// in its order (`models`); and the kind of each model it lists
    /// (`endpoints`).
    pub(crate) fn listed_now(
        &self,
        order: &[String],
        online: &[OnlineModel],
        aliases: &[Alias],
        speech: &[String],
    ) -> (Vec<String>, Vec<String>) {
        let (rows, copies) = self.shown(order, online, aliases);
        let speech = speech_shown(speech, &rows, online, &copies);
        let kinds = (rows.iter())
            .map(|(_, (_, _, listing))| listing.fields.kind.name().to_owned())
            .chain(online.iter().map(|model| model.kind.clone()))
            .chain(speech.iter().map(|_| "transcription".to_owned()))
            .collect();
        let ids = (rows.into_iter())
            .filter(|(name, (id, _, _))| *id == public_name(name))
            .map(|(_, (id, _, _))| id)
            .chain(speech.into_iter().cloned())
            .collect();
        (ids, kinds)
    }

    /// Every local model a request could name: the
    /// library's order `order`, then the other models the states know.
    pub(crate) fn known_in(&self, order: &[String]) -> Vec<String> {
        let mut known = order.to_vec();
        for name in self.names() {
            if !known.contains(&name) {
                known.push(name);
            }
        }
        known
    }

    /// Whether `name`'s model server is running and ready.
    pub(crate) fn is_ready(&self, name: &str) -> bool {
        self.find(name)
            .is_some_and(|found| found.state == State::Ready)
    }

    /// The body of `GET /v1/models` with no online models and the states'
    /// own order, for unit tests.
    #[cfg(test)]
    pub(crate) fn list_body(&self) -> Vec<u8> {
        self.list_with(&[], &self.names(), &[], &[])
            .unwrap_or_default()
    }

    /// The body of `GET /v1/models`: the local
    /// models in the library's order `order`, then the online models
    /// `online`, then the ready speech models `speech` whose `id` no other
    /// entry has; the extra fields left out when it would be
    /// over 48 KiB, and a warning, once per start, when it is still over
    /// 64 KiB; or why it could not be built.
    pub(crate) fn list_with(
        &self,
        online: &[OnlineModel],
        order: &[String],
        aliases: &[Alias],
        speech: &[String],
    ) -> Result<Vec<u8>, String> {
        let (listed, copies) = self.shown(order, online, aliases);
        let speech = speech_shown(speech, &listed, online, &copies);
        let body = |extras: bool| {
            let local = listed.iter().map(|(_, (id, context, listing))| {
                self.local_entry(id, (*context, listing), extras, None)
            });
            let online_entries = online
                .iter()
                .map(|model| self.online_entry(&model.name, model, extras, None));
            let aliases = copies.iter().filter_map(|alias| {
                let alias_for = Some(alias.alias_for.as_str());
                Some(match &alias.of {
                    Of::Local((_, context, listing)) => {
                        self.local_entry(&alias.name, (*context, listing), extras, alias_for)
                    }
                    Of::Online(at) => {
                        self.online_entry(&alias.name, online.get(*at)?, extras, alias_for)
                    }
                })
            });
            let speech = speech.iter().map(|id| {
                AnyListEntry::Speech(SpeechEntry {
                    id: id.as_str(),
                    object: "model",
                    kind: "transcription",
                })
            });
            let data = local
                .chain(online_entries)
                .chain(speech)
                .chain(aliases)
                .collect();
            serde_json::to_vec(&List {
                object: "list",
                data,
            })
            .map_err(|error| error.to_string())
        };
        let full = body(true)?;
        if full.len() <= EXTRAS_LIMIT {
            return Ok(full);
        }
        let small = body(false)?;
        if small.len() > DISCOVERY_LIMIT {
            self.warn_once(small.len());
        }
        Ok(small)
    }

    /// A local model's entry under `id`, with its context and
    /// listing; `extras` keeps the fields beyond the contract's,
    /// `alias_for` among them.
    fn local_entry<'a>(
        &self,
        id: &'a str,
        (context, listing): (u32, &'a Listing),
        extras: bool,
        alias_for: Option<&'a str>,
    ) -> AnyListEntry<'a> {
        let fields = &listing.fields;
        AnyListEntry::Local(ListEntry {
            id,
            object: "model",
            created: extras.then_some(self.0.created),
            owned_by: extras.then_some("runvil-gateway"),
            kind: fields.kind.name(),
            description: &fields.description,
            context,
            thinking: listing.thinking,
            images: false,
            parallel_tool_calls: fields.parallel_tool_calls(),
            max_output: fields.max_output,
            default_temperature: fields.default_temperature,
            quant: listing.file.quant.as_deref().filter(|_| extras),
            native_context: listing.file.native_context.filter(|_| extras),
            alias_for: alias_for.filter(|_| extras),
        })
    }

    /// An online model's entry under `id`, as [`Self::local_entry`].
    fn online_entry<'a>(
        &self,
        id: &'a str,
        model: &'a OnlineModel,
        extras: bool,
        alias_for: Option<&'a str>,
    ) -> AnyListEntry<'a> {
        AnyListEntry::Online(OnlineEntry {
            id,
            object: "model",
            created: extras.then_some(self.0.created),
            owned_by: extras.then_some(model.endpoint.as_str()),
            kind: &model.kind,
            description: &model.description,
            context: model.context,
            thinking: &model.thinking,
            capabilities: &model.capabilities,
            alias_for: alias_for.filter(|_| extras),
        })
    }

    /// Warns that the list is `size` bytes, over what the discovery proof
    /// reads, unless that was already done since start; whether it
    /// warned now.
    pub(crate) fn warn_once(&self, size: usize) -> bool {
        if self.0.warned.swap(true, Ordering::Relaxed) {
            return false;
        }
        tracing::warn!(
            "the model list is {size} bytes; Workshop's discovery reads at most {DISCOVERY_LIMIT} bytes of it, so remove some online models or aliases"
        );
        true
    }
}

/// The ready speech models of `speech` the list shows: each once,
/// and none whose `id` a local, online or alias entry already has (S-9.4,
/// C-5.2).
fn speech_shown<'s>(
    speech: &'s [String],
    rows: &[ListedRow],
    online: &[OnlineModel],
    copies: &[Aliased],
) -> Vec<&'s String> {
    let mut shown: Vec<&String> = Vec::new();
    for id in speech {
        let taken = rows.iter().any(|(_, (other, _, _))| other == id)
            || online.iter().any(|model| model.name == *id)
            || copies.iter().any(|copy| copy.name == *id)
            || shown.contains(&id);
        if !taken {
            shown.push(id);
        }
    }
    shown
}

/// `name`'s place in the library's order `order`; past every place when
/// it holds none.
fn place(order: &[String], name: &str) -> usize {
    order
        .iter()
        .position(|known| known == name)
        .unwrap_or(usize::MAX)
}

use crate::settings::LocalModel;
/// What a local model is for: the entry's `kind`, else `chat`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ModelKind {
    /// A chat model.
    #[default]
    Chat,
    /// An embedding model.
    Embedding,
    /// A classifier (section 15).
    Classifier,
}

impl ModelKind {
    /// The kind `written` names (already checked, S-9.2); `chat` when left
    /// out.
    pub(crate) fn of(written: Option<&str>) -> Self {
        match written {
            Some("embedding") => Self::Embedding,
            Some("classifier") => Self::Classifier,
            _ => Self::Chat,
        }
    }

    /// Its name in the list.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Chat => "chat",
            Self::Embedding => "embedding",
            Self::Classifier => "classifier",
        }
    }

    /// Whether models of this kind never think (S-6.21: embedding and
    /// rerank models).
    pub(crate) fn never_thinks(self) -> bool {
        matches!(self, Self::Embedding | Self::Classifier)
    }
}

pub(crate) use gateway_library::FileFacts;

/// A local model's list fields from its entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Fields {
    /// `kind`.
    pub(crate) kind: ModelKind,
    /// `description`; `""` when the entry sets none.
    pub(crate) description: String,
    /// The entry's own `parallel_tool_calls`; `None` when it sets none.
    /// Listed as [`Fields::parallel_tool_calls`] says; a chat with tools
    /// sends it when the caller does not say.
    pub(crate) parallel_tool_calls: Option<bool>,
    /// `max_output`, listed only when set.
    pub(crate) max_output: Option<u64>,
    /// `default_temperature`, listed only when set.
    pub(crate) default_temperature: Option<f64>,
}

impl Fields {
    /// The list fields `model`'s entry gives; without a `kind` key, an
    /// `embedding` model by its file is listed as one.
    pub(crate) fn of(model: &LocalModel, embedding: bool) -> Self {
        let kind = match model.kind.as_deref() {
            None if embedding => ModelKind::Embedding,
            written => ModelKind::of(written),
        };
        Self {
            kind,
            description: model.description.clone().unwrap_or_default(),
            parallel_tool_calls: model.parallel_tool_calls,
            max_output: model.max_output,
            default_temperature: model.default_temperature,
        }
    }

    /// `parallel_tool_calls` in the list: the entry's key;
    /// when not set, `true` for a `chat` model and `false` for an
    /// `embedding` or `classifier` model, which makes no tool calls.
    pub(crate) fn parallel_tool_calls(&self) -> bool {
        self.parallel_tool_calls
            .unwrap_or(self.kind == ModelKind::Chat)
    }
}

/// `GET /models`'s answer.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "RouterModelList")]
pub(crate) struct RouterList {
    /// Always `list`.
    object: &'static str,
    /// Every local model the Gateway knows, loaded or not.
    data: Vec<RouterModel>,
}

/// One local model of `GET /models`.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "RouterModel")]
pub(in crate::llama) struct RouterModel {
    /// The model's public name.
    id: String,
    /// Always `model`.
    object: &'static str,
    /// Its state.
    status: RouterStatus,
}

/// A model's state as llama-server's router gives it.
#[derive(Debug, Serialize, JsonSchema)]
#[schemars(rename = "RouterModelStatus")]
pub(in crate::llama) struct RouterStatus {
    /// `loaded` (ready), `loading` (loading or downloading), `failed` or
    /// `unloaded`.
    value: &'static str,
}

/// The router's word for `state`; a model with no state yet is
/// `unloaded`.
fn router_value(state: Option<State>) -> &'static str {
    match state {
        Some(State::Ready) => "loaded",
        Some(State::Loading | State::Downloading) => "loading",
        Some(State::Failed) => "failed",
        Some(State::Unloaded) | None => "unloaded",
    }
}

impl Models {
    /// `GET /models`'s answer: every local model a request could
    /// name, in the library's order `order` then the others the states
    /// know, each by its public name with its state. Each name is listed
    /// once, for the model it reaches, as `GET /v1/models` lists them:
    /// an exact name first, then
    /// of several files with one public name the loaded one, else the
    /// first.
    pub(in crate::llama) fn router_list(&self, order: &[String]) -> RouterList {
        let local = self.known_in(order);
        let loaded = |name: &str| self.is_ready(name);
        let no_code = |_: &str| None;
        let matcher = Matcher::new(&local, &[], &[], &loaded, &no_code);
        let mut data: Vec<RouterModel> = Vec::new();
        for name in &local {
            let id = public_name(name);
            let reached = matcher.reach(&id, Forms::Plain) == Reached::Local(name.clone());
            if !reached || data.iter().any(|row| row.id == id) {
                continue;
            }
            data.push(RouterModel {
                id,
                object: "model",
                status: RouterStatus {
                    value: router_value(self.state(name).map(|(state, _)| state)),
                },
            });
        }
        RouterList {
            object: "list",
            data,
        }
    }

    /// `/health`'s `models`, each its public name and its state:
    /// the `[[local_model]]` entries `entries`, in the file's order, then
    /// every other local model whose state is not `unloaded`.
    pub(crate) fn health_models(&self, entries: &[String]) -> Vec<(String, &'static str)> {
        let state = |name: &str| self.state(name).map_or(State::Unloaded, |(state, _)| state);
        let configured = entries.iter().map(|name| (name.clone(), state(name)));
        let others = self
            .names()
            .into_iter()
            .filter(|name| !entries.contains(name))
            .map(|name| {
                let state = state(&name);
                (name, state)
            })
            .filter(|(_, state)| *state != State::Unloaded);
        configured
            .chain(others)
            .map(|(name, state)| (public_name(&name), state.name()))
            .collect()
    }
}

use crate::llama::models::Entry;
/// One model's entry as the Gateway holds it, before names and paths are
/// hidden from the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Row {
    /// Its state.
    pub(crate) state: State,
    /// Its last failure.
    pub(crate) error: Option<String>,
    /// Its model server runs and it is `ready`.
    pub(crate) loaded: bool,
    /// Its model server's process id, once started.
    pub(crate) pid: Option<u32>,
    /// Requests in progress on it.
    pub(crate) in_progress: usize,
    /// Whole seconds since it was last used.
    pub(crate) idle_seconds: u64,
    /// How many times its model server was started again after dying.
    pub(crate) restarts: u32,
    /// `bytes_loaded`.
    pub(crate) bytes_loaded: u64,
    /// `bytes_total`.
    pub(crate) bytes_total: u64,
    /// Its request slots: its `parallel` when it was loaded with one, else
    /// 1; `None` until its first load.
    pub(crate) slots: Option<u32>,
    /// The slots in use: the requests in progress, at most the slots,
    /// until the waiting lines exist.
    pub(crate) running: Option<usize>,
    /// The requests waiting in its line: none until the lines exist.
    pub(crate) waiting: Option<usize>,
    /// The context its model server runs with, while ready.
    pub(crate) context: Option<u32>,
    /// The load report's warning.
    pub(crate) memory_warning: Option<String>,
    /// Why it runs on the processor.
    pub(crate) cpu_fallback: Option<&'static str>,
}

/// `entry`'s row; its `context`, `memory_warning` and `cpu_fallback` are
/// filled in by [`Models::status_row`].
fn row_of(entry: &Entry) -> Row {
    let (bytes_loaded, bytes_total) = match entry.state {
        State::Downloading => entry.download.unwrap_or((0, 0)),
        _ => entry.bytes,
    };
    let slots = entry
        .launched
        .as_ref()
        .map(crate::llama::models::Launched::slots);
    Row {
        state: entry.state,
        error: entry.error.clone(),
        loaded: entry.state == State::Ready && entry.upstream.is_some(),
        pid: entry.server.as_ref().map(|server| server.pid()),
        in_progress: entry.in_progress,
        idle_seconds: entry.last_used.elapsed().as_secs(),
        restarts: entry.restarts,
        bytes_loaded,
        bytes_total,
        slots,
        running: slots.map(|slots| {
            entry
                .in_progress
                .min(usize::try_from(slots).unwrap_or(usize::MAX))
        }),
        waiting: slots.map(|_| 0),
        context: None,
        memory_warning: None,
        cpu_fallback: None,
    }
}

impl Models {
    /// `name`'s row; a name the states do not know reads as a model never
    /// loaded.
    pub(crate) fn status_row(&self, name: &str) -> Row {
        let row = self.read(|entries| {
            let entry = entries.iter().find(|entry| entry.name == name)?;
            Some(row_of(entry))
        });
        let mut row = row.unwrap_or_else(|| row_of(&Entry::new(name.to_owned())));
        row.context = self.context(name);
        row.memory_warning = self.memory_warning(name);
        row.cpu_fallback = self
            .cpu_fallback(name)
            .map(crate::llama::fallback::Reason::name);
        row
    }

    /// The known models not `unloaded` and not among `entries`, in the
    /// states' order: the models `local_models` lists after the
    /// `[[local_model]]` entries.
    pub(crate) fn not_unloaded_beside(&self, entries: &[String]) -> Vec<String> {
        self.read(|all| {
            all.iter()
                .filter(|entry| {
                    !entry.removed
                        && entry.state != State::Unloaded
                        && !entries.contains(&entry.name)
                })
                .map(|entry| entry.name.clone())
                .collect()
        })
    }

    /// How many model servers are running now (`local_children`,
    /// S-10.24): started and not exited.
    pub(crate) fn live_servers(&self) -> usize {
        let entries = self
            .0
            .entries
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        entries
            .iter()
            .filter_map(|entry| entry.server.as_ref())
            .filter(|server| server.exited().is_none())
            .count()
    }

    /// The Gateway's start time in Unix seconds.
    pub(crate) fn started_at(&self) -> u64 {
        self.0.created
    }
}

#[cfg(test)]
#[path = "list-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "list-fields-tests.rs"]
mod fields_tests;

#[cfg(test)]
#[path = "list-router-tests.rs"]
mod router_tests;

#[cfg(test)]
#[path = "list-status-tests.rs"]
mod status_tests;
