//! The library's order of every local model it knows (S-9.7), the aliases
//! in effect (S-9.12), and the one matcher of a model name in a request
//! (S-9.10 steps 1 to 5, with S-9.11's forms), used by chat, the model
//! list, the load, unload and load-progress routes and model details. It
//! matches against names the Gateway already holds and reads nothing from
//! disk (decision 505). Forgiving names (step 5, `super::forgiving`) are
//! tried only when the caller gives the library's keys: chat with the key
//! or the sign-in cookie, and the load routes.

use crate::download::label::preferred;
use crate::library::Known;
use crate::library::Library;
use crate::library::hide::is_location;
use crate::library::hide::public_name;
use crate::settings::Alias;
use std::sync::Arc;
use std::sync::PoisonError;
/// Which forms of name a route takes beside exact and public names
/// (S-9.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Forms {
    /// Aliases: the model-round routes, `GET /v1/models/{id}` and model
    /// details.
    Aliases,
    /// Location codes (S-3.11): the load, unload and load-progress routes.
    Codes,
    /// Neither: `POST /tokenize`, `POST /detokenize` and `GET /props`.
    Plain,
}

/// What a model name in a request reaches (S-9.10).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Reached {
    /// The local model of that name.
    Local(String),
    /// The online model of that name (section 16).
    Online(String),
    /// An alias whose `model` matches nothing: that `model`.
    Dangling(String),
    /// A forgiving name's quant that is not on the computer (S-9.13).
    QuantMissing(Missing),
    /// Nothing (S-9.15).
    Nothing,
}

/// What a name is matched against, all held in memory.
pub(crate) struct Matcher<'a> {
    /// Every local model's name, in the library's order.
    pub(crate) local: &'a [String],
    /// Every online model's name.
    pub(crate) online: &'a [String],
    /// The aliases in effect.
    pub(crate) aliases: &'a [Alias],
    /// Whether a local model's server is running and ready.
    pub(crate) loaded: &'a dyn Fn(&str) -> bool,
    /// A location's location code (S-3.11).
    pub(crate) code: &'a dyn Fn(&str) -> Option<String>,
    /// The library's keys for forgiving names (S-9.13), only where the
    /// route and the caller's credentials take them (S-9.11); `None`
    /// otherwise.
    pub(crate) forgiving: Option<&'a [Keyed]>,
}

impl Matcher<'_> {
    /// What `given` reaches on a route taking `forms` (S-9.10): (1) an
    /// exact name, online models first, letter case counting; (2) with
    /// [`Forms::Codes`], a location code; (3) with [`Forms::Aliases`], an
    /// alias, its `model` then looked up by steps 1 and 4 only; (4) the
    /// public name of models named by their location, exact text, the
    /// loaded one first, else the first in the library's order, then a
    /// repo's plain name (S-9.22); (5) when
    /// [`Self::forgiving`] is given, a forgiving name (S-9.13).
    pub(crate) fn reach(&self, given: &str, forms: Forms) -> Reached {
        if let Some(reached) = self.exact(given) {
            return reached;
        }
        if forms == Forms::Codes
            && let Some(name) = self
                .local
                .iter()
                .find(|name| is_location(name) && (self.code)(name).as_deref() == Some(given))
        {
            return Reached::Local(name.clone());
        }
        if forms == Forms::Aliases
            && let Some(alias) = self.alias(given)
        {
            return self
                .exact(&alias.model)
                .or_else(|| self.public(&alias.model))
                .unwrap_or_else(|| Reached::Dangling(alias.model.clone()));
        }
        if let Some(reached) = self.public(given) {
            return reached;
        }
        match self.forgiving.map(|keyed| forgive(keyed, given)) {
            Some(Forgiven::Model(name)) => Reached::Local(name),
            Some(Forgiven::QuantMissing(missing)) => Reached::QuantMissing(missing),
            Some(Forgiven::Nothing) | None => Reached::Nothing,
        }
    }

    /// The alias `given` names (S-9.10 step 3): surrounding spaces removed
    /// and letter case ignored.
    pub(crate) fn alias(&self, given: &str) -> Option<&Alias> {
        named_alias(self.aliases, given)
    }

    /// Step 1: the model named exactly `given`, an online one first.
    fn exact(&self, given: &str) -> Option<Reached> {
        if self.online.iter().any(|name| name == given) {
            return Some(Reached::Online(given.to_owned()));
        }
        self.local
            .iter()
            .any(|name| name == given)
            .then(|| Reached::Local(given.to_owned()))
    }

    /// Step 4: of the models named by their location whose public name is
    /// `given`, the loaded one, else the first; else, for a repo's plain
    /// name `org/repo`, the preferred quant of the models named
    /// `org/repo:QUANT` (S-9.14, S-9.22), loaded or not.
    fn public(&self, given: &str) -> Option<Reached> {
        let mut named = self
            .local
            .iter()
            .filter(|name| has_public_name(name, given));
        let Some(first) = named.clone().next() else {
            return self.bare(given);
        };
        let chosen = named.find(|name| (self.loaded)(name)).unwrap_or(first);
        Some(Reached::Local(chosen.clone()))
    }

    /// The preferred quant of the repo `given` names by its plain name
    /// (S-9.22), exact text.
    fn bare(&self, given: &str) -> Option<Reached> {
        let members: Vec<(&String, &str)> = self
            .local
            .iter()
            .filter_map(|name| match repo_of(name) {
                Some((repo, quant)) if repo == given => Some((name, quant)),
                _ => None,
            })
            .collect();
        let labels: Vec<&str> = members.iter().map(|(_, quant)| *quant).collect();
        let (name, _) = members.get(preferred(&labels)?)?;
        Some(Reached::Local((*name).clone()))
    }
}

/// The name a refusal of `reached`, asked for as `given`, names (S-9.10,
/// S-9.15): an alias's `model` by its public name, so no path is shown
/// (S-3.10); else the name as given.
pub(crate) fn missing(given: &str, reached: &Reached) -> String {
    match reached {
        Reached::Dangling(model) => public_name(model),
        _ => given.to_owned(),
    }
}

impl Library {
    /// The names of every local model the library knows, in its order: the
    /// `[[local_model]]` entries in effect, in the file's order, then the
    /// models found on disk in the last list read (none before the first
    /// look). Nothing is read from disk.
    pub(crate) fn order(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .local_models()
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        for known in last.iter().flatten() {
            if known.added_by != "config" && !names.contains(&known.name) {
                names.push(known.name.clone());
            }
        }
        names
    }

    /// The `[[alias]]` entries in effect (S-9.12).
    pub(crate) fn aliases(&self) -> Arc<Vec<Alias>> {
        Arc::clone(&self.aliases.read().unwrap_or_else(PoisonError::into_inner))
    }

    /// Takes `aliases` into effect: at start-up and at each apply (S-2.26).
    pub(crate) fn set_aliases(&self, aliases: Vec<Alias>) {
        *self.aliases.write().unwrap_or_else(PoisonError::into_inner) = Arc::new(aliases);
    }

    /// The `model` of the alias `given` names (S-9.10 step 3), if any.
    pub(crate) fn alias_model(&self, given: &str) -> Option<String> {
        named_alias(&self.aliases(), given).map(|alias| alias.model.clone())
    }

    /// What `given` reaches among `known` (in the library's order) on a
    /// route taking `forms`, without online models; with `forgiving`, also
    /// as a forgiving name among `known` (S-9.13).
    pub(super) fn matched(
        &self,
        known: &[Known],
        given: &str,
        forms: Forms,
        forgiving: bool,
    ) -> Reached {
        let names: Vec<String> = known.iter().map(|model| model.name.clone()).collect();
        let keyed = forgiving.then(|| self::keyed(known, &self.local_models(), &self.models_dir));
        let aliases = self.aliases();
        let loaded = |name: &str| self.is_loaded(name);
        let code = |name: &str| self.codes.code(name);
        let matcher = Matcher {
            local: &names,
            online: &[],
            aliases: &aliases,
            loaded: &loaded,
            code: &code,
            forgiving: keyed.as_deref(),
        };
        matcher.reach(given, forms)
    }
}

/// The alias of `aliases` that `given` names: surrounding spaces removed
/// and letter case ignored (S-9.10 step 3).
fn named_alias<'a>(aliases: &'a [Alias], given: &str) -> Option<&'a Alias> {
    let wanted = given.trim();
    aliases
        .iter()
        .find(|alias| alias.name.eq_ignore_ascii_case(wanted))
}

/// The repo `org/repo` and quant of a Hugging Face repo's model, one named
/// `org/repo:QUANT` (S-9.8, S-9.22): each part of the repo letters, digits,
/// `-`, `_` and `.`, and not `.` or `..` (S-9.18's shape), a quant after
/// the last `:`; never a location, nor an Ollama tag (`ollama/...`).
pub(crate) fn repo_of(name: &str) -> Option<(&str, &str)> {
    if is_location(name) {
        return None;
    }
    let (repo, quant) = name.rsplit_once(':')?;
    let (org, model) = repo.split_once('/')?;
    (shaped_part(org) && shaped_part(model) && org != "ollama" && !quant.trim().is_empty())
        .then_some((repo, quant))
}

/// Whether `part` is a part of S-9.18's repo shape: letters, digits, `-`,
/// `_` and `.`, and not empty, `.` or `..`.
pub(crate) fn shaped_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// Whether `name` is a location whose public name is `given`.
fn has_public_name(name: &str, given: &str) -> bool {
    is_location(name) && public_name(name) == given
}

use crate::download::label::file_label;
use crate::download::label::looks_like_quant;
use crate::library as known;
use crate::library::file_title;
use crate::settings::LocalModel;
use std::path::Path;
/// A library model's keys (S-9.13) and label (S-9.14); keys are compared
/// text ([`compared`]).
#[derive(Debug, Clone)]
pub(crate) struct Keyed {
    /// Its own name, as written.
    name: String,
    /// Its own keys: its name, its file's full path, its file's name
    /// without `.gguf`.
    own: Vec<String>,
    /// Its repo, `org/repo`.
    repo: Option<String>,
    /// The folder of the models folder holding its file: its full path and
    /// its keys.
    folder: Option<(String, Vec<String>)>,
    /// Its label, as written.
    label: String,
}

/// "Quant missing" (S-9.13): the name before the last `:`, trimmed, the
/// quant as given, trimmed, and the group's labels in the library's order,
/// without repeats.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Missing {
    pub(crate) model: String,
    pub(crate) quant: String,
    pub(crate) available: Vec<String>,
}

impl Missing {
    /// Its 404's message (S-9.13).
    pub(crate) fn message(&self) -> String {
        format!(
            "The model '{}' is downloaded, but the quant '{}' is not. Available quants: {}.",
            self.model,
            self.quant,
            self.available.join(", ")
        )
    }
}

/// What a forgiving name reaches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Forgiven {
    /// The local model of that name.
    Model(String),
    /// A group's quant that is not on the computer.
    QuantMissing(Missing),
    /// Nothing.
    Nothing,
}

/// `text` as keys are compared: trimmed, `\` read as `/`, in lower case.
fn compared(text: &str) -> String {
    text.trim().replace('\\', "/").to_lowercase()
}

/// The repo of a file inside a Hugging Face cache folder,
/// `.../models--<org>--<repo>/snapshots/...` (`--` read as `/`), compared.
fn cache_repo(file: &str) -> Option<String> {
    let file = compared(file);
    let parts: Vec<&str> = file.split('/').collect();
    parts.windows(2).find_map(|pair| match pair {
        [first, "snapshots"] => first
            .strip_prefix("models--")
            .map(|rest| rest.replace("--", "/")),
        _ => None,
    })
}

/// The folder holding `file` when it is inside the models folder
/// `models_dir` (compared) but not directly in it: its full path and keys.
fn folder(file: &str, models_dir: &str) -> Option<(String, Vec<String>)> {
    let file = compared(file);
    let (folder, _) = file.rsplit_once('/')?;
    folder.strip_prefix(models_dir)?.strip_prefix('/')?;
    let (parent, name) = folder.rsplit_once('/')?;
    let mut keys = vec![folder.to_owned(), name.to_owned()];
    if parent != models_dir {
        let parent_name = parent.rsplit('/').next().unwrap_or(parent);
        keys.push(format!("{parent_name}/{name}"));
    }
    Some((folder.to_owned(), keys))
}

impl Keyed {
    /// `known`'s keys and label; `source` is its entry's, for a
    /// `[[local_model]]`; `models_dir` is the models folder, compared.
    fn new(known: &Known, source: Option<&str>, models_dir: &str) -> Self {
        let path_shaped =
            |source: &&str| is_location(source) || source.to_ascii_lowercase().ends_with(".gguf");
        let file = known
            .files
            .as_ref()
            .and_then(|files| files.first())
            .map(|file| file.to_string_lossy().into_owned())
            .or_else(|| source.filter(path_shaped).map(str::to_owned));
        let mut own = vec![compared(&known.name)];
        if let Some(file) = &file {
            own.push(compared(file));
            own.push(compared(&file_title(file)));
        }
        let repo = known
            .repo
            .as_deref()
            .map(|repo| compared(repo.rsplit_once(':').map_or(repo, |(repo, _)| repo)))
            .or_else(|| file.as_deref().and_then(cache_repo));
        let folder = file
            .as_deref()
            .filter(|_| known.added_by != "config")
            .and_then(|file| folder(file, models_dir));
        let label = known.source_quant.clone().unwrap_or_else(|| {
            let named = file.as_deref().or(source).unwrap_or(&known.name);
            file_label(&named.replace('\\', "/"))
        });
        Self {
            name: known.name.clone(),
            own,
            repo,
            folder,
            label,
        }
    }

    /// Whether `wanted` is one of its repo's keys.
    fn repo_key(&self, wanted: &str) -> bool {
        self.repo.as_deref().is_some_and(|repo| {
            repo == wanted
                || repo
                    .rsplit_once('/')
                    .is_some_and(|(_, name)| name == wanted)
        })
    }
}

/// The keys of the models `known`, in the library's order; `entries` give
/// the `[[local_model]]` entries' sources, `models_dir` the models folder.
pub(super) fn keyed<'a>(
    known: impl IntoIterator<Item = &'a Known>,
    entries: &[LocalModel],
    models_dir: &Path,
) -> Vec<Keyed> {
    let models_dir = compared(&models_dir.to_string_lossy());
    let models_dir = models_dir.trim_end_matches('/');
    known
        .into_iter()
        .map(|known| {
            let source = entries
                .iter()
                .find(|entry| known.added_by == "config" && entry.name == known.name)
                .map(|entry| entry.source.as_str());
            Keyed::new(known, source, models_dir)
        })
        .collect()
}

/// The models `wanted` (compared) finds, by place in `keyed`: a model whose
/// name equals it; else the first model or group, in the library's order,
/// with that key.
fn find(keyed: &[Keyed], wanted: &str) -> Option<Vec<usize>> {
    if wanted.is_empty() {
        return None;
    }
    if let Some(at) = keyed.iter().position(|model| model.own[0] == wanted) {
        return Some(vec![at]);
    }
    let members =
        |same: &dyn Fn(&Keyed) -> bool| (0..keyed.len()).filter(|at| same(&keyed[*at])).collect();
    keyed.iter().enumerate().find_map(|(at, model)| {
        if model.own.iter().any(|key| key == wanted) {
            Some(vec![at])
        } else if model.repo_key(wanted) {
            Some(members(&|other| other.repo == model.repo))
        } else if let Some((place, keys)) = &model.folder
            && keys.iter().any(|key| key == wanted)
        {
            Some(members(&|other| {
                other
                    .folder
                    .as_ref()
                    .is_some_and(|(other, _)| other == place)
            }))
        } else {
            None
        }
    })
}

/// The preferred member of `members` (S-9.14).
fn preferred_of(keyed: &[Keyed], members: &[usize]) -> Forgiven {
    let labels: Vec<&str> = members.iter().map(|at| keyed[*at].label.as_str()).collect();
    preferred(&labels).map_or(Forgiven::Nothing, |at| {
        Forgiven::Model(keyed[members[at]].name.clone())
    })
}

/// What `given` reaches as a forgiving name among `keyed` (S-9.13): the
/// whole name; else, for a name with a `:`, the part before the last `:`
/// with the quant after it, "quant missing" when that looks like a quant
/// (S-9.14) and no member has it, else (a tag such as `:latest`) the
/// preferred member.
pub(crate) fn forgive(keyed: &[Keyed], given: &str) -> Forgiven {
    let given = given.trim();
    if let Some(members) = find(keyed, &compared(given)) {
        return preferred_of(keyed, &members);
    }
    let Some((before, after)) = given.rsplit_once(':') else {
        return Forgiven::Nothing;
    };
    let Some(members) = find(keyed, &compared(before)) else {
        return Forgiven::Nothing;
    };
    let quant = after.trim();
    if let Some(at) = members
        .iter()
        .find(|at| keyed[**at].label.eq_ignore_ascii_case(quant))
    {
        return Forgiven::Model(keyed[*at].name.clone());
    }
    if looks_like_quant(quant) {
        let mut available: Vec<String> = Vec::new();
        for at in &members {
            if !available.contains(&keyed[*at].label) {
                available.push(keyed[*at].label.clone());
            }
        }
        return Forgiven::QuantMissing(Missing {
            model: before.trim().to_owned(),
            quant: quant.to_owned(),
            available,
        });
    }
    preferred_of(keyed, &members)
}

impl Library {
    /// The keys of every local model the library knows, in its order, from
    /// memory: the `[[local_model]]` entries in effect (as the last list
    /// read found them, else not looked for on disk), then the models found
    /// on disk in the last list read.
    pub(crate) fn keyed(&self) -> Vec<Keyed> {
        let entries = self.local_models();
        let last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        let listed = last.iter().flatten();
        let mut known: Vec<Known> = entries
            .iter()
            .map(|entry| {
                listed
                    .clone()
                    .find(|known| known.added_by == "config" && known.name == entry.name)
                    .cloned()
                    .unwrap_or_else(|| known::entry(&self.models_dir, None, entry, false))
            })
            .collect();
        for found in listed {
            if found.added_by != "config" && !known.iter().any(|other| other.name == found.name) {
                known.push(found.clone());
            }
        }
        drop(last);
        keyed(&known, &entries, &self.models_dir)
    }
}

#[cfg(test)]
#[path = "names-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "names-forgiving-tests.rs"]
mod forgiving_tests;
