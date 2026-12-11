//! The local model a load, unload or load-progress route names (S-9.10,
//! S-9.11): its exact name, a location code (S-3.11), the public name of
//! models named by their location, the loaded one first, or a forgiving
//! name (S-9.13; these routes always need the key or the cookie); and what loading
//! it takes. A `[[local_model]]` entry loads as written; a model found on
//! disk (a download, a file put into the models folder, a version in the
//! Hugging Face cache) loads from its file where it was found, with its
//! projector, never fetching anything (S-19.4), with an entry made for it
//! whose `source` is that file: 32,768 tokens, or its own maximum when that
//! is smaller, and its conversation memory at 8 bits (PLAN-MVP2.md, the
//! owner's answer to question 1, over S-11.4's 8,192). An Ollama tag loads
//! through links to its blobs (S-19.12, [`Source::Ollama`]).

use crate::library as facts;
use crate::library::FOUND_CONTEXT;
use crate::library::Known;
use crate::library::Library;
use crate::library::disk::ollama::Tag;
use crate::library::hide::is_location;
use crate::library::names::Forms;
use crate::library::names::Missing;
use crate::library::names::Reached;
use crate::library::shared::Outcome;
use crate::settings::FIRST_RUN_MEMORY_FORMAT;
use crate::settings::LocalModel;
use crate::settings::Written;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// How long a load waits for its model file's header, which gives its
/// own maximum context.
pub(super) const HEADER_WAIT: Duration = Duration::from_secs(60);

/// Where a model's files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Source {
    /// A file on this computer (S-1.7).
    File,
    /// A Hugging Face model, `org/repo:QUANT`, downloaded when its files
    /// are missing (S-18).
    Hub(String),
    /// An `https` link with a `sha256` pin (S-18.37): its copy in the models
    /// folder, checked against the pin at each load and downloaded when
    /// missing or no longer matching.
    Link,
    /// An Ollama tag, loaded through links (S-19.12), its manifest read
    /// again when its load starts (S-19.46).
    Ollama(Box<Tag>),
}

/// A local model a route names, and what loading it takes.
#[derive(Debug, Clone)]
pub(crate) struct Target {
    /// Its name (S-9.8).
    pub(crate) name: String,
    /// The entry it loads with.
    pub(crate) model: LocalModel,
    /// Where its files come from.
    pub(crate) source: Source,
    /// Its first model file, when every file is on the computer.
    pub(crate) file: Option<PathBuf>,
    /// Its projector (S-9.16), when on the computer.
    pub(crate) projector: Option<PathBuf>,
    /// For a version loaded with an entry made for it: its own context
    /// limit when below 32,768 tokens, for S-11.4's note (D-122).
    pub(crate) own_limit: Option<u32>,
    /// The `QUANT` of the `org/repo:QUANT` it was downloaded or cached
    /// as, for the model list (S-9.16); none for a file put by hand.
    pub(crate) quant: Option<String>,
}

impl Target {
    /// Whether loading it first fetches its files (S-18): they are not on
    /// the computer, or a link's copy is checked against its pin (S-18.37).
    pub(crate) fn needs_download(&self) -> bool {
        self.file.is_none() || self.source == Source::Link
    }
}

/// What a route's name finds.
#[derive(Debug)]
pub(crate) enum Named {
    /// The model.
    Model(Box<Target>),
    /// No model has that name.
    NotFound,
    /// A forgiving name's quant that is not on the computer (S-9.13).
    QuantMissing(Missing),
    /// No name was given, and the Gateway knows other than one model.
    NotOne,
}

/// The context a model found on disk loads with (S-11.4): 32,768 tokens,
/// or its own maximum `native` from its header when that is smaller; a
/// header that cannot be read, or gives no maximum, means 32,768 (the
/// owner's answer, OVERNIGHT-DECISIONS.md 162).
pub(crate) fn found_context(native: Option<u64>) -> u64 {
    native
        .filter(|native| *native > 0)
        .map_or(FOUND_CONTEXT, |native| native.min(FOUND_CONTEXT))
}

/// The entry a model found on disk named `name` loads with (S-19.4): its
/// `source` is its file `file` (its name when it has none on disk), its
/// header giving `native` tokens at most. Its other keys are left out, so
/// the model list shows the defaults (S-9.2: `chat`, `""`).
pub(super) fn downloaded_entry(name: &str, file: Option<&Path>, native: Option<u64>) -> LocalModel {
    let context = found_context(native);
    let eight_bits = || Some(Written::Text(FIRST_RUN_MEMORY_FORMAT.to_owned()));
    LocalModel {
        name: name.to_owned(),
        source: file.map_or_else(
            || name.to_owned(),
            |file| file.to_string_lossy().into_owned(),
        ),
        context: u32::try_from(context).ok(),
        cache_type_k: eight_bits(),
        cache_type_v: eight_bits(),
        ..LocalModel::default()
    }
}

/// A model found on disk, as a new `[[local_model]]` entry made for it
/// takes it (E-1.8, S-2.7).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OnDisk {
    /// The `source` its entry gets when none is sent: `org/repo:QUANT`
    /// for a model from Hugging Face, else its first file's path; none
    /// for an Ollama tag (its blobs are no source a settings file can
    /// name), nor for a model whose files are not all on disk.
    pub(crate) source: Option<String>,
}

/// What a scan of the disk that ended as `scanned` finds of the model
/// found on disk named exactly `name` ([`Library::on_disk`]): a scan that
/// failed or did not end in time is a failure, never an older list.
pub(super) fn on_disk_in(
    scanned: Outcome<Vec<Known>>,
    name: &str,
) -> Result<Option<OnDisk>, String> {
    let known = match scanned {
        Outcome::Done(list) => list,
        Outcome::Failed(reason) => return Err(reason),
        Outcome::TimedOut => return Err("the models folder did not answer in time".to_owned()),
    };
    Ok(known
        .into_iter()
        .find(|model| model.added_by != "config" && model.name == name)
        .map(|model| OnDisk {
            source: if model.ollama.is_some() {
                None
            } else {
                model.repo.or_else(|| {
                    let files = model.files?;
                    Some(files.first()?.to_string_lossy().into_owned())
                })
            },
        }))
}

impl Library {
    /// The model found on disk (no `[[local_model]]` entry in effect) whose
    /// name is exactly `name`, as a new entry made for it takes it (E-1.8,
    /// decision 417): never by a location code, a public name or another
    /// letter case. The disk is read first, waited for at most the
    /// library's wait; why, when it cannot be read or not in time.
    pub(crate) async fn on_disk(self: Arc<Self>, name: &str) -> Result<Option<OnDisk>, String> {
        // Unlike a listing, an older list or the settings' models alone are
        // never taken: a found model missed would be staged without its
        // three defaults (14.5 review).
        let library = Arc::clone(&self);
        let scan = move || library.updated();
        on_disk_in(self.scans.run((), self.wait, scan).await, name)
    }

    /// `name` as a caller is shown it: a location is given to programs
    /// holding the key as its location code (S-3.9); `paths` says the
    /// caller may see paths (the sign-in cookie).
    pub(crate) fn shown(&self, name: &str, paths: bool) -> String {
        if !paths && is_location(name) {
            self.codes.code(name).unwrap_or_default()
        } else {
            name.to_owned()
        }
    }

    /// Whether `name`'s running model server runs with settings other than
    /// those its `[[local_model]]` entry gives now (S-10.7, S-9.7); `added_by`
    /// is the library's. A model found on disk has no entry an apply changes.
    pub(crate) fn reload_required(&self, name: &str, added_by: &str) -> bool {
        if added_by != "config" {
            return false;
        }
        let entries = self.local_models();
        let entry = entries.iter().find(|model| model.name == name);
        self.models.reload_required(name, entry)
    }

    /// The model `given` names in `known` on a route taking `forms`, with
    /// forgiving names when `forgiving` (S-9.10, S-9.11,
    /// [`super::names::Matcher`]); none; or "quant missing" (S-9.13).
    pub(super) fn named(
        &self,
        known: Vec<Known>,
        given: &str,
        forms: Forms,
        forgiving: bool,
    ) -> Result<Option<Known>, Missing> {
        match self.matched(&known, given, forms, forgiving) {
            Reached::Local(name) => Ok(known.into_iter().find(|model| model.name == name)),
            Reached::QuantMissing(missing) => Err(missing),
            Reached::Online(_) | Reached::Dangling(_) | Reached::Nothing => Ok(None),
        }
    }

    /// The local model `given` names on the load routes, or with no name
    /// the only one the Gateway knows; or why the disk could not be read.
    /// The disk is waited for at most the library's wait in all.
    pub(crate) async fn target(self: Arc<Self>, given: Option<&str>) -> Result<Named, String> {
        let deadline = Instant::now() + self.wait;
        let mut known = self.current(deadline).await?;
        let found = match given {
            Some(given) => match self.named(known, given, Forms::Codes, true) {
                Ok(found) => found,
                Err(missing) => return Ok(Named::QuantMissing(missing)),
            },
            None if known.len() == 1 => known.pop(),
            None => return Ok(Named::NotOne),
        };
        let Some(known) = found else {
            return Ok(Named::NotFound);
        };
        let entries = self.local_models();
        let entry = entries.iter().find(|model| model.name == known.name);
        // An entry an apply removed is never loaded under its old name, not
        // even from a list read before the apply (S-10.27).
        if self.models.is_removed(&known.name) || (known.added_by == "config" && entry.is_none()) {
            return Ok(Named::NotFound);
        }
        let entry = entry.filter(|_| known.added_by == "config");
        let mut own_limit = None;
        let (model, source) = if let Some(entry) = entry {
            let source = match &known.repo {
                Some(repo) => Source::Hub(repo.clone()),
                None if crate::download::link::is_link(&entry.source) => Source::Link,
                None => Source::File,
            };
            (entry.clone(), source)
        } else {
            // Loads are slow anyway: the header gets longer than the list.
            let header = self
                .first_header(&known, Instant::now() + HEADER_WAIT)
                .await?;
            let native = facts::native_context(header.as_ref());
            own_limit = native
                .filter(|native| (1..FOUND_CONTEXT).contains(native))
                .and_then(|native| u32::try_from(native).ok());
            let file = known.files.as_ref().and_then(|files| files.first());
            let entry = downloaded_entry(&known.name, file.map(PathBuf::as_path), native);
            let source = known
                .ollama
                .clone()
                .map_or(Source::File, |tag| Source::Ollama(Box::new(tag)));
            (entry, source)
        };
        let quant = known.source_quant;
        let files = known.files.unwrap_or_default();
        let projector = known.vision.then(|| files.last().cloned()).flatten();
        Ok(Named::Model(Box::new(Target {
            name: known.name,
            model,
            source,
            file: files.first().cloned(),
            projector,
            own_limit,
            quant,
        })))
    }
}

#[cfg(test)]
#[path = "target-tests.rs"]
mod tests;
