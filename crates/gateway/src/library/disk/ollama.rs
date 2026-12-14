//! S-19.11: Ollama's models, only ever read.
//!
//! In each Ollama folder that has a `manifests` folder, every file under
//! `manifests` (any depth, entries in name order; a folder reached through
//! a link or junction is never entered, nor the Gateway's own link folder)
//! is read as the manifest of `<host>/<namespace...>/<repo>/<tag>`, at least
//! three parts ([`repo_of`]); at most [`ENTRIES`] entries are looked at in
//! each folder under `manifests`, each folder on its own. A manifest is
//! skipped when it is not a JSON object (a byte-order mark allowed), its
//! `config` is there but not an object, a config file that exists is not a JSON object, `layers` is not
//! a list, a layer's `mediaType` is not one of Ollama's ten
//! (`application/vnd.ollama.image.` and `model`, `projector`, ...), a model
//! or projector layer's file is missing, or there is no model layer. A
//! layer's file is `<folder>/blobs/<algorithm>-<value>` for its digest
//! `<algorithm>:<value>`, the name only letters, digits, `.`, `_`, `+`, `-`.
//!
//! Each tag is a model named `ollama/<repo>:<tag>`, its file the model
//! layer's blob and its projector the projector layer's blob, both read
//! where they are; its `quant` is the config file's `file_type`. A manifest
//! is read again when the tag's load starts ([`read`], S-19.46). A manifest
//! or config file longer than [`JSON_BYTES`] reads as not JSON
//! (OVERNIGHT-DECISIONS.md, proposed). Every link on the way to a manifest,
//! a config file or a blob is judged by its target's text before it is
//! followed (`super::links`). Nothing here writes, renames or locks
//! anything.

use crate::library::disk::followable;
use crate::library::disk::is_real_folder;
use crate::library::disk::json_object;
use crate::library::disk::read_judged;
use gateway_platform::PathPolicy;
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
/// The most bytes of a manifest or a config file read.
pub(crate) const JSON_BYTES: u64 = 4 * 1024 * 1024;

/// The most entries looked at in each folder under an Ollama folder's
/// `manifests`, each folder on its own (OVERNIGHT-DECISIONS.md 346, the
/// owner's answer to 261).
pub(crate) const ENTRIES: usize = 2_000;

/// Ollama's own registry.
const REGISTRY: &str = "registry.ollama.ai";

/// The start of every layer's media type.
const MEDIA_TYPE: &str = "application/vnd.ollama.image.";

/// The ten layer kinds S-19.11 allows.
const LAYER_KINDS: &[&str] = &[
    "model",
    "projector",
    "license",
    "template",
    "params",
    "system",
    "messages",
    "prompt",
    "draft",
    "embed",
];

/// One Ollama tag: where its manifest is, and its name's parts.
#[derive(Debug, Clone, PartialEq, Eq)]
#[expect(
    clippy::struct_field_names,
    reason = "`tag` is Ollama's own word for the part after `:`"
)]
pub(crate) struct Tag {
    /// The Ollama folder it was found in.
    pub(crate) folder: PathBuf,
    /// Its manifest.
    pub(crate) manifest: PathBuf,
    /// Its repo (`tiny`, `acme/tiny`, `hf.co/org/repo`).
    pub(crate) repo: String,
    /// Its tag (`latest`).
    pub(crate) tag: String,
}

impl Tag {
    /// Its name, `ollama/<repo>:<tag>` (S-9.8).
    pub(crate) fn name(&self) -> String {
        format!("ollama/{}:{}", self.repo, self.tag)
    }
}

/// What a manifest names now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Files {
    /// The model layer's blob.
    pub(crate) model: PathBuf,
    /// The projector layer's blob.
    pub(crate) projector: Option<PathBuf>,
    /// The config file's `file_type`.
    pub(crate) quant: Option<String>,
}

/// One tag found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct OllamaModel {
    pub(crate) tag: Tag,
    pub(crate) files: Files,
    /// The model's and the projector's sizes added up.
    pub(crate) size: u64,
}

/// The repo and tag of the manifest at `parts` below `manifests`
/// (`<host>/<namespace...>/<repo>/<tag>`, at least three parts): for
/// Ollama's registry with the namespace `library`, the rest; for Ollama's
/// registry otherwise, the namespace and name; for another host, the host
/// too.
pub(crate) fn repo_of(parts: &[String]) -> Option<(String, String)> {
    let (tag, named) = parts.split_last()?;
    let (host, rest) = named.split_first()?;
    if rest.is_empty() {
        return None;
    }
    let repo = if host.eq_ignore_ascii_case(REGISTRY) {
        match rest.split_first() {
            Some((namespace, after)) if namespace == "library" && !after.is_empty() => {
                after.join("/")
            }
            _ => rest.join("/"),
        }
    } else {
        named.join("/")
    };
    Some((repo, tag.clone()))
}

/// The blob file of the layer digest `digest` (`<algorithm>:<value>`) in
/// `folder`, when its name is allowed.
fn blob(folder: &Path, digest: Option<&Value>) -> Option<PathBuf> {
    let (algorithm, value) = digest?.as_str()?.split_once(':')?;
    let name = format!("{algorithm}-{value}");
    let allowed =
        |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'+' | b'-');
    (!algorithm.is_empty() && !value.is_empty() && name.bytes().all(allowed))
        .then(|| folder.join("blobs").join(name))
}

/// Whether `path` is a file, every link on the way judged first.
fn is_file(path: &Path) -> bool {
    followable(path) && fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// A manifest S-19.11 skips.
struct Skipped;

/// The config's `file_type`, `None` without one; [`Skipped`] when the
/// manifest is skipped for its config.
fn config_quant(folder: &Path, config: Option<&Value>) -> Result<Option<String>, Skipped> {
    let Some(config) = config else {
        return Ok(None);
    };
    let config = config.as_object().ok_or(Skipped)?;
    let Some(file) = blob(folder, config.get("digest")).filter(|file| is_file(file)) else {
        return Ok(None);
    };
    let object = read_judged(&file, JSON_BYTES)
        .and_then(|bytes| json_object(&bytes))
        .ok_or(Skipped)?;
    Ok(object
        .get("file_type")
        .and_then(Value::as_str)
        .filter(|quant| !quant.is_empty())
        .map(str::to_owned))
}

/// What the manifest of `tag` names now, or `None` when S-19.11 skips it.
pub(crate) fn read(tag: &Tag) -> Option<Files> {
    let manifest = read_judged(&tag.manifest, JSON_BYTES).and_then(|bytes| json_object(&bytes))?;
    let quant = config_quant(&tag.folder, manifest.get("config")).ok()?;
    let mut model = None;
    let mut projector = None;
    for layer in manifest.get("layers")?.as_array()? {
        let kind = layer
            .get("mediaType")
            .and_then(Value::as_str)
            .and_then(|media| media.strip_prefix(MEDIA_TYPE))
            .filter(|kind| LAYER_KINDS.contains(kind))?;
        if !matches!(kind, "model" | "projector") {
            continue;
        }
        let file = blob(&tag.folder, layer.get("digest")).filter(|file| is_file(file))?;
        let slot = if kind == "model" {
            &mut model
        } else {
            &mut projector
        };
        slot.get_or_insert(file);
    }
    Some(Files {
        model: model?,
        projector,
        quant,
    })
}

/// The size of the file at `path`, 0 when unknown.
fn size(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// The entries of `folder` in name order (names that are not Unicode left
/// out), at most [`ENTRIES`] of them looked at, each with whether it is a
/// folder to enter: a folder itself, not a link to one, and not the
/// Gateway's own link folder `links`. A file link counts as a file when it
/// may be followed; other links are left out.
fn entries(folder: &Path, links: &Path) -> Vec<(String, bool)> {
    let Ok(read) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = read
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    names.truncate(ENTRIES);
    names
        .into_iter()
        .filter_map(|name| {
            let place = folder.join(&name);
            let meta = fs::symlink_metadata(&place).ok()?;
            if meta.file_type().is_symlink() {
                is_file(&place).then_some((name, false))
            } else if meta.is_dir() {
                (!PathPolicy::never_walked(&place, links)).then_some((name, true))
            } else {
                Some((name, false))
            }
        })
        .collect()
}

/// Every tag in the Ollama folder `folder`, in S-19.11's order, never
/// entering the Gateway's own link folder `links`.
pub(crate) fn tags(folder: &Path, links: &Path) -> Vec<OllamaModel> {
    let manifests = folder.join("manifests");
    if !is_real_folder(&manifests) || PathPolicy::never_walked(&manifests, links) {
        return Vec::new();
    }
    let mut found = Vec::new();
    // Depth first, in name order, without recursion.
    let mut pending: Vec<(Vec<String>, bool)> = vec![(Vec::new(), true)];
    while let Some((parts, is_folder)) = pending.pop() {
        let place = parts
            .iter()
            .fold(manifests.clone(), |place, part| place.join(part));
        if is_folder {
            for (name, inner) in entries(&place, links).into_iter().rev() {
                let mut inside = parts.clone();
                inside.push(name);
                pending.push((inside, inner));
            }
            continue;
        }
        let Some((repo, tag)) = repo_of(&parts) else {
            continue;
        };
        let tag = Tag {
            folder: folder.to_path_buf(),
            manifest: place,
            repo,
            tag,
        };
        if let Some(files) = read(&tag) {
            let size = std::iter::once(&files.model)
                .chain(&files.projector)
                .fold(0u64, |sum, path| sum.saturating_add(size(path)));
            found.push(OllamaModel { tag, files, size });
        }
    }
    found
}

#[cfg(test)]
#[path = "ollama-tests.rs"]
pub(crate) mod tests;
