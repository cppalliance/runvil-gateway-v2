//! The local model a load, unload or load-progress route names (S-9.10,
//! S-9.11): its exact name, a location code, the public name of
//! models named by their location, the loaded one first, or a forgiving
//! name; and what loading
//! it takes. A `[[local_model]]` entry loads as written; a model found on
//! disk (a download, a file put into the models folder, a version in the
//! Hugging Face cache) loads from its file where it was found, with its
//! projector, never fetching anything, with an entry made for it
//! whose `source` is that file: 32,768 tokens, or its own maximum when that
//! is smaller, and its conversation memory at 8 bits (PLAN-MVP2.md, the
//! owner's answer to question 1, over S-11.4's 8,192). An Ollama tag loads
//! through links to its blobs (S-19.12, [`Source::Ollama`]).

use crate as facts;
use crate::ConfiguredModel;
use crate::FOUND_CONTEXT;
use crate::Known;
use crate::Library;
use crate::RuntimeState;
use crate::disk::ollama::Tag;
use crate::hide::is_location;
use crate::names::Forms;
use crate::names::Missing;
use crate::names::Reached;
use gateway_platform::Outcome;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
/// How long a load waits for its model file's header, which gives its
/// own maximum context.
pub(super) const HEADER_WAIT: Duration = Duration::from_secs(60);

pub(crate) const FOUND_MEMORY_FORMAT: &str = "q8_0";

/// Where a resolved model's files come from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// A file on this computer.
    File,
    /// A Hugging Face model, `org/repo:QUANT`.
    Hub(String),
    /// An `https` link with a `sha256` pin.
    Link,
    /// An Ollama tag loaded through links.
    Ollama(Box<Tag>),
}

/// Resolved local model target for load, unload, and validate routes.
#[derive(Debug, Clone)]
pub struct Target {
    /// Model name.
    pub name: String,
    /// Configured or synthesized model entry.
    pub model: ConfiguredModel,
    /// Whether this target comes from a `[[local_model]]` config entry (`true`)
    /// rather than a discovered disk model (`false`).
    pub from_config: bool,
    /// Where its files come from.
    pub source: Source,
    /// First model `.gguf` file, when present on disk.
    pub file: Option<PathBuf>,
    /// Multimodal projector `.gguf`, when present on disk.
    pub projector: Option<PathBuf>,
    /// Native context limit when below 32,768 tokens for a discovered model.
    pub own_limit: Option<u32>,
    /// `QUANT` of `org/repo:QUANT` when downloaded or cached.
    pub quant: Option<String>,
}

impl Target {
    /// Whether loading must first download or pin-verify files.
    #[must_use]
    pub fn needs_download(&self) -> bool {
        self.file.is_none() || self.source == Source::Link
    }
}

/// Outcome of resolving a model name on load/unload/progress routes.
#[derive(Debug)]
pub enum Named {
    /// Resolved model target.
    Model(Box<Target>),
    /// No model matched.
    NotFound,
    /// Forgiving name matched a repo/group whose requested quant is missing.
    QuantMissing(Missing),
    /// No name was given and the Gateway knows zero or multiple models.
    NotOne,
}

pub(crate) fn found_context(native: Option<u64>) -> u64 {
    native
        .filter(|native| *native > 0)
        .map_or(FOUND_CONTEXT, |native| native.min(FOUND_CONTEXT))
}

pub(super) fn downloaded_entry(
    name: &str,
    file: Option<&Path>,
    native: Option<u64>,
) -> ConfiguredModel {
    let context = found_context(native);
    ConfiguredModel {
        name: name.to_owned(),
        source: file.map_or_else(
            || name.to_owned(),
            |file| file.to_string_lossy().into_owned(),
        ),
        context: u32::try_from(context).ok(),
        cache_type_k: Some(FOUND_MEMORY_FORMAT.to_owned()),
        cache_type_v: Some(FOUND_MEMORY_FORMAT.to_owned()),
        ..ConfiguredModel::default()
    }
}

/// Discovered disk model metadata used when staging a new `[[local_model]]`
/// entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OnDisk {
    /// Default `source` for a newly staged entry (`org/repo:QUANT` or file path;
    /// `None` for Ollama tags or incomplete models).
    pub source: Option<String>,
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

impl<R: RuntimeState> Library<R> {
    /// Looks up a discovered disk model named `name`.
    ///
    /// # Errors
    /// Returns [`crate::LibraryError::Task`] if the disk scan fails or times out.
    pub async fn on_disk(
        self: Arc<Self>,
        name: &str,
    ) -> Result<Option<OnDisk>, crate::LibraryError> {
        let library = Arc::clone(&self);
        let scan = move || library.updated();
        on_disk_in(self.scans.run((), self.wait, scan).await, name)
            .map_err(crate::LibraryError::task)
    }

    /// Formats `name` for callers (`loc:` code when `paths` is `false`, `S-3.9`).
    #[must_use]
    pub fn shown(&self, name: &str, paths: bool) -> String {
        if !paths && is_location(name) {
            self.codes.code(name).unwrap_or_default()
        } else {
            name.to_owned()
        }
    }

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

    /// Resolves `given` (or the sole known model when `None`) into a [`Named`]
    /// load target.
    ///
    /// # Errors
    /// Returns [`crate::LibraryError::Task`] if the disk scan or header read fails.
    pub async fn target(
        self: Arc<Self>,
        given: Option<&str>,
    ) -> Result<Named, crate::LibraryError> {
        let deadline = Instant::now() + self.wait;
        let mut known = self
            .current(deadline)
            .await
            .map_err(crate::LibraryError::task)?;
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
        let status = self.runtime.model_status(&known.name, entry);
        if status.is_removed || (known.added_by == "config" && entry.is_none()) {
            return Ok(Named::NotFound);
        }
        let entry = entry.filter(|_| known.added_by == "config");
        let from_config = entry.is_some();
        let mut own_limit = None;
        let (model, source) = if let Some(entry) = entry {
            let source = match &known.repo {
                Some(repo) => Source::Hub(repo.clone()),
                None if gateway_hf::is_link(&entry.source) => Source::Link,
                None => Source::File,
            };
            (entry.clone(), source)
        } else {
            let header = self
                .first_header(&known, Instant::now() + HEADER_WAIT)
                .await
                .map_err(crate::LibraryError::task)?;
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
            from_config,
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
