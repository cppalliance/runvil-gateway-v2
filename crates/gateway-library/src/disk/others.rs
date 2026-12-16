//! Other apps' folders, only ever read: LM Studio's (`super::lmstudio`,
//! S-19.10), Ollama's ([`super::ollama`], S-19.11) and Hermes'
//! (`super::hermes`, S-19.13), in that order, and their library rows.
//!
//! S-19.1: a folder whose text names another computer or a device,
//! or that is, or leads into, another app's private folder,
//! is skipped before any file call; every link on the way to it
//! is judged by its target's text first ([`followable`]). Each app's list
//! of folders keeps the folders that exist, once each by the path the disk
//! gives, spelled as listed ([`existing`]). The Gateway's own folder of
//! links to Ollama's files is never walked.

use self as hermes;
use self as lmstudio;
use crate::Known;
use crate::disk::FolderModel;
use crate::disk::followable;
use crate::disk::ollama;
use crate::disk::ollama::OllamaModel;
use crate::file_title;
use gateway_platform::PathPolicy;
use std::collections::HashSet;
use std::path::Path;
use std::path::PathBuf;
/// Other apps' folders, as the home folder and the environment place them.
#[derive(Debug, Clone, Default)]
pub struct OtherApps {
    /// LM Studio's settings file, `~/.lmstudio/settings.json`.
    pub lm_studio_settings: Option<PathBuf>,
    /// LM Studio's two usual models folders.
    pub lm_studio: Vec<PathBuf>,
    /// Ollama's folders.
    pub ollama: Vec<PathBuf>,
    /// Hermes' two models folders.
    pub hermes: Vec<PathBuf>,
    /// The Gateway's own folder of links to Ollama's files.
    pub links: PathBuf,
}

/// The folders of `folders` that exist and may be read, once each by the
/// path the disk gives, spelled as listed; never the Gateway's own link
/// folder `links`.
pub(crate) fn existing(folders: &[PathBuf], links: &Path) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    folders
        .iter()
        .filter(|folder| followable(folder) && !PathPolicy::never_walked(folder, links))
        .filter(|folder| {
            std::fs::canonicalize(folder)
                .ok()
                .filter(|real| real.is_dir() && !PathPolicy::never_walked(real, links))
                .is_some_and(|real| seen.insert(real))
        })
        .cloned()
        .collect()
}

/// A model found in a folder of LM Studio's (`added_by` `lmstudio`) or
/// Hermes' (`hermes`), as the library knows it.
pub(super) fn by_path(model: &FolderModel, added_by: &'static str) -> Known {
    let name = model.file.to_string_lossy().into_owned();
    let title = if added_by == "hermes" {
        hermes::title(&name)
    } else {
        file_title(&name)
    };
    Known {
        title,
        name,
        author: "local file".to_owned(),
        quant: "GGUF".to_owned(),
        repo: None,
        source_quant: None,
        files: Some(model.all_files()),
        size: model.size,
        location: Some("path"),
        removable: false,
        added_by,
        vision: model.projector.is_some(),
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

/// An Ollama tag as the library knows it.
pub(super) fn tag(model: &OllamaModel) -> Known {
    let files = &model.files;
    Known {
        name: model.tag.name(),
        title: format!("{}:{}", model.tag.repo, model.tag.tag),
        author: "ollama".to_owned(),
        quant: files.quant.clone().unwrap_or_else(|| "GGUF".to_owned()),
        repo: None,
        source_quant: None,
        files: Some(
            std::iter::once(&files.model)
                .chain(&files.projector)
                .cloned()
                .collect(),
        ),
        size: model.size,
        location: Some("path"),
        removable: false,
        added_by: "ollama",
        vision: files.projector.is_some(),
        ollama: Some(model.tag.clone()),
        link_folder: None,
        scan_folder: None,
    }
}

/// Every model in other apps' folders `apps`, in S-19.1's order, before
/// S-19.3 and S-19.5.
pub(super) fn found(apps: &OtherApps) -> Vec<Known> {
    let links = apps.links.as_path();
    let mut lm_studio: Vec<PathBuf> = apps
        .lm_studio_settings
        .iter()
        .filter_map(|settings| lmstudio::downloads_folder(settings))
        .collect();
    lm_studio.extend(apps.lm_studio.iter().cloned());
    let mut found: Vec<Known> = existing(&lm_studio, links)
        .iter()
        .flat_map(|folder| lmstudio::models(folder, links))
        .map(|model| by_path(&model, "lmstudio"))
        .collect();
    found.extend(
        existing(&apps.ollama, links)
            .iter()
            .flat_map(|folder| ollama::tags(folder, links))
            .map(|model| tag(&model)),
    );
    found.extend(
        existing(&apps.hermes, links)
            .iter()
            .flat_map(|folder| hermes::hermes_models(folder))
            .map(|model| by_path(&model, "hermes")),
    );
    found
}

use crate::disk::entries;
use crate::disk::files;
use gateway_hf::is_model_file;
/// The most entries looked at in each Hermes folder (OVERNIGHT-DECISIONS.md
/// 346, the owner's answer to 261).
pub(crate) const HERMES_ENTRIES: usize = 2_000;

/// The model in the Hermes folder `folder`, in name order.
pub(crate) fn hermes_models(folder: &Path) -> Vec<FolderModel> {
    let mut budget = HERMES_ENTRIES;
    let names = files(&entries(folder, &mut budget));
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |meta| meta.len());
    names
        .iter()
        .filter(|name| is_model_file(name))
        .filter_map(|name| {
            let parts = match split(name) {
                None => Vec::new(),
                Some((prefix, 1, total)) => (2..=total)
                    .map(|wanted| {
                        names
                            .iter()
                            .find(|other| split(other) == Some((prefix, wanted, total)))
                            .cloned()
                    })
                    .collect::<Option<Vec<String>>>()?,
                Some(_) => return None,
            };
            let file = folder.join(name);
            let parts: Vec<_> = parts.iter().map(|part| folder.join(part)).collect();
            let size = std::iter::once(&file)
                .chain(&parts)
                .fold(0u64, |sum, path| sum.saturating_add(size(path)));
            Some(FolderModel {
                file,
                parts,
                projector: None,
                size,
            })
        })
        .collect()
}

/// A split file name `<prefix>-NNNNN-of-NNNNN.gguf` (five digits each;
/// `-of-` and `.gguf` in any letter case): its prefix, part number and
/// count. A count of 0 is no split.
fn split(name: &str) -> Option<(&str, u32, u32)> {
    let digits = |text: &str| text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit());
    let ending_at = name.len().checked_sub(5)?;
    let stem = name.get(..ending_at)?;
    if !name.get(ending_at..)?.eq_ignore_ascii_case(".gguf") {
        return None;
    }
    // Checked slices: a name may hold letters of several bytes.
    let at = |from_end: usize| stem.len().checked_sub(from_end);
    let count = stem.get(at(5)?..)?;
    let of = stem.get(at(9)?..at(5)?)?;
    let part = stem.get(at(14)?..at(9)?)?;
    let prefix = stem.get(..at(14)?)?.strip_suffix('-')?;
    let valid = of.eq_ignore_ascii_case("-of-") && digits(part) && digits(count);
    let total: u32 = count.parse().ok().filter(|total| valid && *total > 0)?;
    Some((prefix, part.parse().ok()?, total))
}

/// The title of the Hermes model file named `name`: without `.gguf` and
/// without a split suffix.
pub(crate) fn title(name: &str) -> String {
    let without = crate::file_title(name);
    match split(&format!("{without}.gguf")) {
        Some((prefix, ..)) => prefix.to_owned(),
        None => without,
    }
}

use crate::disk::Kind;
use crate::disk::json_object;
use crate::disk::models as picked;
use crate::disk::read_judged;
/// The most entries looked at in each folder of an LM Studio folder, each
/// folder on its own.
pub(crate) const ENTRIES: usize = 2_000;

/// The most bytes of LM Studio's settings file read.
const SETTINGS_BYTES: u64 = 4 * 1024 * 1024;

/// The `downloadsFolder` that LM Studio's settings file `settings` names,
/// when it is text (and, in test builds, the test safeguard passes it).
pub(crate) fn downloads_folder(settings: &Path) -> Option<PathBuf> {
    let object = read_judged(settings, SETTINGS_BYTES).and_then(|bytes| json_object(&bytes))?;
    let folder = PathBuf::from(object.get("downloadsFolder")?.as_str()?);
    // A relative folder is never read from the working folder.
    (folder.is_absolute()
        && gateway_platform::safeguard_allows_path("LM Studio downloads folder", &folder))
    .then_some(folder)
}

/// The models in the LM Studio folder `folder`, in S-19.10's order, never
/// entering the Gateway's own link folder `links`.
pub(crate) fn models(folder: &Path, links: &Path) -> Vec<FolderModel> {
    let mut found = Vec::new();
    walk(folder, links, 0, &mut found);
    found
}

/// The models in `folder`, `depth` folders below an LM Studio folder, and
/// in its folders down to two below, into `found`; at most [`ENTRIES`]
/// entries looked at in each folder.
fn walk(folder: &Path, links: &Path, depth: usize, found: &mut Vec<FolderModel>) {
    let mut budget = ENTRIES;
    let listed = entries(folder, &mut budget);
    found.extend(picked(folder, &files(&listed), usize::MAX));
    if depth >= 2 {
        return;
    }
    for (name, kind) in &listed {
        let inner = folder.join(name);
        if *kind == Kind::Folder && !PathPolicy::never_walked(&inner, links) {
            walk(&inner, links, depth + 1, found);
        }
    }
}

#[cfg(test)]
#[path = "others-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "others-hermes-tests.rs"]
mod hermes_tests;

#[cfg(test)]
#[path = "others-lmstudio-tests.rs"]
mod lmstudio_tests;
