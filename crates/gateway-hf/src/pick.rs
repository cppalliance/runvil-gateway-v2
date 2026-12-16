//! Validated `org/repo:QUANT` source parsing and GGUF / vision projector
//! selection.

use crate::error::HfError;
use crate::label::{has_quant, is_quant};
use crate::list::RepoFile;

/// Validated Hugging Face source identifier (`org/repo:QUANT`). Fields are
/// private to preserve segment and quantization characters invariants.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct HfSource {
    org: String,
    repo: String,
    quant: String,
}

impl HfSource {
    /// Repository owner segment (`org`).
    #[must_use]
    pub fn org(&self) -> &str {
        &self.org
    }

    /// Repository name segment (`repo`).
    #[must_use]
    pub fn repo(&self) -> &str {
        &self.repo
    }

    /// Quantization specifier (`QUANT`).
    #[must_use]
    pub fn quant(&self) -> &str {
        &self.quant
    }

    /// `<org>/<repo>`.
    #[must_use]
    pub fn repo_name(&self) -> String {
        format!("{}/{}", self.org, self.repo)
    }
}

fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// Parses and validates `text` as `org/repo:QUANT`, split at the last `:`.
///
/// # Errors
/// Returns [`HfError::InvalidInput`] with the contract validation message.
pub fn parse_source(text: &str) -> Result<HfSource, HfError> {
    let invalid = |message: String| HfError::InvalidInput { message };
    let Some((repo, quant)) = text.rsplit_once(':') else {
        return Err(invalid(format!(
            "\"{text}\" should look like org/repo:QUANT (for example ggml-org/gemma-3-1b-it-GGUF:Q4_K_M)"
        )));
    };
    let parts: Vec<&str> = repo.split('/').collect();
    let [org, name] = parts.as_slice() else {
        return Err(invalid(format!(
            "\"{repo}\" is not a Hugging Face repo name (org/repo)"
        )));
    };
    if !valid_part(org) || !valid_part(name) {
        return Err(invalid(format!(
            "\"{repo}\" is not a Hugging Face repo name (org/repo)"
        )));
    }
    if !valid_part(quant) {
        return Err(invalid(format!(
            "\"{quant}\" is not a quant name (for example Q4_K_M)"
        )));
    }
    Ok(HfSource {
        org: (*org).to_owned(),
        repo: (*name).to_owned(),
        quant: quant.to_owned(),
    })
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether every `/`-separated segment of `path` is safe on local filesystems
/// (non-empty, not `.` or `..`, and free of `\` and Windows ADS `:`).
#[must_use]
pub fn is_safe_path(path: &str) -> bool {
    path.split('/')
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':']))
}

fn is_gguf(path: &str) -> bool {
    has_extension(file_name(path), "gguf") && is_safe_path(path)
}

/// Whether `path` is a vision projector GGUF (`mmproj` in filename).
#[must_use]
pub fn is_projector(path: &str) -> bool {
    is_gguf(path) && file_name(path).to_ascii_lowercase().contains("mmproj")
}

/// Whether `path` is a speculative-decoding helper GGUF (`mtp-`, `dspark-`,
/// `dflash-`, `eagle3-`, `lilicorr-`, `mtp/` or `dspark/` folder, or
/// `-dspark-<quant>` suffix).
#[must_use]
pub(crate) fn is_helper(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let folder = parts.last().copied().unwrap_or_default();
    let starts = ["mtp-", "dspark-", "dflash-", "eagle3-", "lilicorr-"]
        .iter()
        .any(|start| name.starts_with(start));
    let stem = name.get(..name.len().saturating_sub(5)).unwrap_or_default();
    let stem = first_part_number(stem).unwrap_or(stem);
    let dspark = stem
        .rsplit_once("-dspark-")
        .is_some_and(|(_, quant)| is_quant(quant));
    starts || matches!(folder, "mtp" | "dspark") || dspark
}

fn first_part_number(stem: &str) -> Option<&str> {
    let (rest, count) = stem.rsplit_once("-of-")?;
    let (before, number) = rest.rsplit_once('-')?;
    let digits = |text: &str| text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits(number) && digits(count)).then_some(before)
}

/// Whether `path` is a quantization calibration (`imatrix`) file rather than a
/// runnable model.
#[must_use]
pub fn is_calibration(path: &str) -> bool {
    let name = file_name(path).to_ascii_lowercase();
    if name.ends_with(".imatrix") {
        return true;
    }
    let stem = name.strip_suffix(".gguf").unwrap_or(&name);
    let separators = ['-', '_', '.'];
    let at_start = stem
        .strip_prefix("imatrix")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(separators));
    let before_end = stem
        .strip_suffix("imatrix")
        .and_then(|before| before.strip_suffix(separators));
    at_start || before_end.is_some_and(|before| !has_quant(before))
}

/// Whether `path` is a primary GGUF model file (safe path, `.gguf` extension,
/// and not a projector, helper, or calibration file).
#[must_use]
pub fn is_model_file(path: &str) -> bool {
    is_gguf(path) && !is_projector(path) && !is_helper(path) && !is_calibration(path)
}

/// Selects the vision projector file (`-f16.`, else `-bf16.`, else `-f32.`,
/// else the first projector listed).
#[must_use]
pub fn projector(files: &[RepoFile]) -> Option<&RepoFile> {
    let projectors: Vec<&RepoFile> = files
        .iter()
        .filter(|file| is_projector(&file.path))
        .collect();
    ["-f16.", "-bf16.", "-f32."]
        .iter()
        .find_map(|mark| {
            projectors
                .iter()
                .find(|file| file_name(&file.path).to_ascii_lowercase().contains(mark))
        })
        .or_else(|| projectors.first())
        .copied()
}

fn has_extension(name: &str, extension: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

fn holds_quant(path: &str, quant: &str) -> bool {
    holds_lower_quant(&path.to_ascii_lowercase(), &quant.to_ascii_lowercase())
}

pub(crate) fn holds_lower_quant(path: &str, quant: &str) -> bool {
    if quant.is_empty() {
        return false;
    }
    let bytes = path.as_bytes();
    path.match_indices(quant).any(|(at, _)| {
        let before = at.checked_sub(1).and_then(|i| bytes.get(i));
        let after = bytes.get(at + quant.len());
        before.is_none_or(|byte| b"-_./".contains(byte))
            && after.is_none_or(|byte| b"-./".contains(byte))
    })
}

fn first_part(name: &str) -> Option<(&str, &str)> {
    let stem = name.get(..name.len().checked_sub(5)?)?;
    if !name[stem.len()..].eq_ignore_ascii_case(".gguf") {
        return None;
    }
    let (rest, count) = stem.rsplit_once("-of-")?;
    let prefix = rest.strip_suffix("-00001")?;
    (count.len() == 5 && count.bytes().all(|byte| byte.is_ascii_digit())).then_some((prefix, count))
}

/// Picks the ordered model files (all shards of a split model, else shortest
/// matching path) for `quant` from `files`.
///
/// # Errors
/// Returns [`HfError::VersionPick`] if no GGUF matches `quant` or a split shard
/// is missing.
pub fn version_files(files: &[RepoFile], quant: &str) -> Result<Vec<RepoFile>, HfError> {
    let candidates: Vec<&RepoFile> = files
        .iter()
        .filter(|file| is_model_file(&file.path) && holds_quant(&file.path, quant))
        .collect();
    let listed = |path: &str| files.iter().find(|listed| listed.path == path);
    if let Some(picked) = pick_among(&candidates, listed) {
        return picked;
    }
    let mut model_files: Vec<&str> = files
        .iter()
        .filter(|file| is_model_file(&file.path))
        .map(|file| file.path.as_str())
        .collect();
    model_files.sort_unstable();
    let listed = if model_files.is_empty() {
        "none".to_owned()
    } else {
        model_files.join(", ")
    };
    Err(HfError::VersionPick {
        message: format!("no GGUF file for quant \"{quant}\". Files in the repo: {listed}"),
    })
}

pub(crate) fn pick_among<'a>(
    candidates: &[&'a RepoFile],
    listed: impl Fn(&str) -> Option<&'a RepoFile>,
) -> Option<Result<Vec<RepoFile>, HfError>> {
    if let Some((file, (prefix, count))) = candidates
        .iter()
        .find_map(|file| first_part(file_name(&file.path)).map(|split| (file, split)))
    {
        let folder = file
            .path
            .strip_suffix(file_name(&file.path))
            .unwrap_or_default();
        let Ok(total) = count.parse::<u32>() else {
            return Some(Err(HfError::VersionPick {
                message: format!("bad part count in {}", file.path),
            }));
        };
        let extension = file.path.get(file.path.len() - 5..).unwrap_or(".gguf");
        return Some(
            (1..=total)
                .map(|n| {
                    let path = format!("{folder}{prefix}-{n:05}-of-{count}{extension}");
                    listed(&path).cloned().ok_or_else(|| HfError::VersionPick {
                        message: format!("split model is missing shard {path}"),
                    })
                })
                .collect(),
        );
    }
    candidates
        .iter()
        .min_by(|a, b| {
            a.path
                .len()
                .cmp(&b.path.len())
                .then_with(|| a.path.cmp(&b.path))
        })
        .map(|file| Ok(vec![(*file).clone()]))
}

#[cfg(test)]
#[path = "pick-tests.rs"]
mod tests;
