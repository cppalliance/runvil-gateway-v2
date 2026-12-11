//! A Hugging Face model's `source` (S-18.2) and which files of the repo
//! make up its version (S-17.16).
//!
//! A download picks the model files of one quant; helper files are never a
//! model (S-15.29). The projector a download would bring is
//! [`projector`]; downloads fetch it from milestone 6.2 on.

use crate::download::label::is_quant;
use crate::download::list::RepoFile;
/// A `source` of the shape `org/repo:QUANT` (S-18.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HfSource {
    /// The repo's owner.
    pub(crate) org: String,
    /// The repo's own name.
    pub(crate) repo: String,
    /// The quant, such as `Q4_K_M`.
    pub(crate) quant: String,
}

impl HfSource {
    /// `org/repo`.
    pub(crate) fn repo_name(&self) -> String {
        format!("{}/{}", self.org, self.repo)
    }
}

/// Whether `part` is a non-empty part, not `.` or `..`, of only ASCII
/// letters, digits, `-`, `_` and `.` (S-18.2).
fn valid_part(part: &str) -> bool {
    !part.is_empty()
        && part != "."
        && part != ".."
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

/// Reads `text` as `org/repo:QUANT`, split at the last `:` (S-18.2), with
/// S-18.2's messages.
pub(crate) fn parse_source(text: &str) -> Result<HfSource, String> {
    let Some((repo, quant)) = text.rsplit_once(':') else {
        return Err(format!(
            "\"{text}\" should look like org/repo:QUANT (for example ggml-org/gemma-3-1b-it-GGUF:Q4_K_M)"
        ));
    };
    let parts: Vec<&str> = repo.split('/').collect();
    let [org, name] = parts.as_slice() else {
        return Err(format!(
            "\"{repo}\" is not a Hugging Face repo name (org/repo)"
        ));
    };
    if !valid_part(org) || !valid_part(name) {
        return Err(format!(
            "\"{repo}\" is not a Hugging Face repo name (org/repo)"
        ));
    }
    if !valid_part(quant) {
        return Err(format!(
            "\"{quant}\" is not a quant name (for example Q4_K_M)"
        ));
    }
    Ok(HfSource {
        org: (*org).to_owned(),
        repo: (*name).to_owned(),
        quant: quant.to_owned(),
    })
}

/// The file name: the path's last part.
fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether every `/`-separated part of `path` is safe to look for on the
/// computer: not empty, `.` or `..`, and without a `\` (nor, so it can
/// never name a second stream of a file on Windows, a `:`).
pub(crate) fn is_safe_path(path: &str) -> bool {
    path.split('/')
        .all(|part| !part.is_empty() && part != "." && part != ".." && !part.contains(['\\', ':']))
}

/// Whether `path` is a GGUF file with a safe path.
fn is_gguf(path: &str) -> bool {
    has_extension(file_name(path), "gguf") && is_safe_path(path)
}

/// Whether `path` is a projector (S-17.16): a GGUF file with `mmproj` in
/// its file name, any letter case.
pub(crate) fn is_projector(path: &str) -> bool {
    is_gguf(path) && file_name(path).to_ascii_lowercase().contains("mmproj")
}

/// Whether `path` is a helper file (S-15.29): a GGUF file whose name starts
/// `mtp-`, `dspark-`, `dflash-`, `eagle3-` or `lilicorr-`, that sits in a
/// folder named `mtp` or `dspark`, or whose name ends `-dspark-<quant>`
/// (optionally followed by `-NNNNN-of-NNNNN`) and `.gguf`; letter case
/// ignored.
pub(crate) fn is_helper(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let mut parts: Vec<&str> = lower.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let folder = parts.last().copied().unwrap_or_default();
    let starts = ["mtp-", "dspark-", "dflash-", "eagle3-", "lilicorr-"]
        .iter()
        .any(|start| name.starts_with(start));
    let stem = name.get(..name.len().saturating_sub(5)).unwrap_or_default();
    let stem = match first_part_number(stem) {
        Some(before) => before,
        None => stem,
    };
    let dspark = stem
        .rsplit_once("-dspark-")
        .is_some_and(|(_, quant)| is_quant(quant));
    starts || matches!(folder, "mtp" | "dspark") || dspark
}

/// `stem` without a `-NNNNN-of-NNNNN` ending, when it has one.
fn first_part_number(stem: &str) -> Option<&str> {
    let (rest, count) = stem.rsplit_once("-of-")?;
    let (before, number) = rest.rsplit_once('-')?;
    let digits = |text: &str| text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits(number) && digits(count)).then_some(before)
}

/// Whether `path` is a calibration file (S-17.16): its file name without
/// `.gguf` has a part `imatrix` (parts separated by `-`, `_` or `.`, any
/// letter case) at its start, or at its end unless a quant comes before
/// it; or the name ends `.imatrix`.
pub(crate) fn is_calibration(path: &str) -> bool {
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
    at_start || before_end.is_some_and(|before| !crate::download::label::has_quant(before))
}

/// Whether `path` is a model file (S-17.16): a GGUF file with a safe path
/// that is neither a projector (`mmproj` in its file name), a helper file
/// (S-15.29) nor a calibration file ([`is_calibration`]).
pub(crate) fn is_model_file(path: &str) -> bool {
    is_gguf(path) && !is_projector(path) && !is_helper(path) && !is_calibration(path)
}

/// The projector a download brings (S-17.16): the first projector whose
/// file name in lower case holds `-f16.`, else `-bf16.`, else `-f32.`,
/// else the first listed.
pub(crate) fn projector(files: &[RepoFile]) -> Option<&RepoFile> {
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

/// Whether the file name `name` ends `.<extension>`, letter case ignored.
fn has_extension(name: &str, extension: &str) -> bool {
    std::path::Path::new(name)
        .extension()
        .is_some_and(|found| found.eq_ignore_ascii_case(extension))
}

/// Whether `path` holds `quant` as a whole word, letter case ignored: the
/// character before is the start or one of `-_./`, the one after the end
/// or one of `-./` (S-17.16).
fn holds_quant(path: &str, quant: &str) -> bool {
    holds_lower_quant(&path.to_ascii_lowercase(), &quant.to_ascii_lowercase())
}

/// [`holds_quant`] for a path and a quant already in lower case.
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

/// `<prefix>` and `<NNNNN>` when `name` is `<prefix>-00001-of-<NNNNN>.gguf`
/// (five digits, `.gguf` in any letter case).
fn first_part(name: &str) -> Option<(&str, &str)> {
    let stem = name.get(..name.len().checked_sub(5)?)?;
    if !name[stem.len()..].eq_ignore_ascii_case(".gguf") {
        return None;
    }
    let (rest, count) = stem.rsplit_once("-of-")?;
    let prefix = rest.strip_suffix("-00001")?;
    (count.len() == 5 && count.bytes().all(|byte| byte.is_ascii_digit())).then_some((prefix, count))
}

/// The files of `source`'s version in `files`, model files first in order
/// (every part of a split version), as S-17.16 picks them.
pub(crate) fn version_files(files: &[RepoFile], quant: &str) -> Result<Vec<RepoFile>, String> {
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
    Err(format!(
        "no GGUF file for quant \"{quant}\". Files in the repo: {listed}"
    ))
}

/// The version among its `candidates` (the model files holding its quant,
/// in listing order), with `listed` finding a listed file by its path
/// (S-17.16): every part of the first split candidate, else the shortest
/// path. `None` when there is no candidate.
pub(crate) fn pick_among<'a>(
    candidates: &[&'a RepoFile],
    listed: impl Fn(&str) -> Option<&'a RepoFile>,
) -> Option<Result<Vec<RepoFile>, String>> {
    if let Some((file, (prefix, count))) = candidates
        .iter()
        .find_map(|file| first_part(file_name(&file.path)).map(|split| (file, split)))
    {
        let folder = file
            .path
            .strip_suffix(file_name(&file.path))
            .unwrap_or_default();
        let Ok(total) = count.parse::<u32>() else {
            return Some(Err(format!("bad part count in {}", file.path)));
        };
        let extension = file.path.get(file.path.len() - 5..).unwrap_or(".gguf");
        return Some(
            (1..=total)
                .map(|n| {
                    let path = format!("{folder}{prefix}-{n:05}-of-{count}{extension}");
                    listed(&path)
                        .cloned()
                        .ok_or_else(|| format!("split model is missing shard {path}"))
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
