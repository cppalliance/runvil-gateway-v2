//! The search route's query (S-17.13): each known field at most once and
//! within its set, turned into Hugging Face's own query; any other field
//! is ignored. Every problem is found before anything is sent.

use crate::auth::decode;
use crate::download::hub::encode_part;
use crate::http::error::ApiError;
/// The pipeline tags a search may name (S-17.13).
const PIPELINE_TAGS: &[&str] = &[
    "text-generation",
    "feature-extraction",
    "sentence-similarity",
    "text-classification",
    "automatic-speech-recognition",
    "text-to-image",
    "text-to-speech",
];

/// The fields the route reads, in the order Hugging Face gets them, each
/// with the name Hugging Face knows it by.
const FIELDS: &[(&str, &str)] = &[
    ("q", "search"),
    ("filter", "filter"),
    ("sort", "sort"),
    ("direction", "direction"),
    ("limit", "limit"),
    ("full", "full"),
    ("pipeline_tag", "pipeline_tag"),
];

/// Whether `value` is allowed for the field `name`; `q` takes any text.
fn allowed(name: &str, value: &str) -> bool {
    match name {
        "filter" => value == "gguf",
        "sort" => matches!(value, "downloads" | "trendingScore" | "lastModified"),
        "direction" => value == "-1",
        "full" => value == "true",
        "pipeline_tag" => PIPELINE_TAGS.contains(&value),
        _ => true,
    }
}

/// The 400 for a value of `name` outside its set (S-17.13).
fn unsupported(name: &str, value: &str) -> ApiError {
    match name {
        "limit" => ApiError::malformed("limit must be an integer from 1 through 100"),
        "pipeline_tag" => ApiError::malformed(format!("unsupported pipeline_tag \"{value}\"")),
        _ => ApiError::malformed(format!("unsupported {name} value \"{value}\"")),
    }
}

/// Whether `value` is written as a whole number from 1 to 100: digits
/// only, no sign, no leading zero (S-17.13).
fn whole_number_to_100(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 3
        && !value.starts_with('0')
        && value.bytes().all(|byte| byte.is_ascii_digit())
        && value.parse::<u8>().is_ok_and(|limit| limit <= 100)
}

/// Hugging Face's query for the route's `query` (without the `?`), or the
/// route's 400. A value that is not text once decoded is outside its set.
pub(super) fn hub_query(query: &str) -> Result<String, ApiError> {
    let mut given: Vec<(&str, String)> = Vec::new();
    for field in query.split('&').filter(|field| !field.is_empty()) {
        let (raw_name, raw_value) = field.split_once('=').unwrap_or((field, ""));
        let Some(name) = decode(raw_name) else {
            continue;
        };
        let Some(&(name, _)) = FIELDS.iter().find(|(known, _)| *known == name) else {
            continue;
        };
        if given.iter().any(|(seen, _)| *seen == name) {
            return Err(if name == "pipeline_tag" {
                ApiError::malformed("pipeline_tag must appear at most once")
            } else {
                ApiError::malformed(format!("duplicate query field {name}"))
            });
        }
        let value = decode(raw_value).ok_or_else(|| unsupported(name, raw_value))?;
        let good = if name == "limit" {
            whole_number_to_100(&value)
        } else {
            allowed(name, &value)
        };
        if !good {
            return Err(unsupported(name, &value));
        }
        given.push((name, value));
    }
    Ok(FIELDS
        .iter()
        .filter_map(|(name, hub_name)| {
            given
                .iter()
                .find(|(seen, _)| seen == name)
                .map(|(_, value)| format!("{hub_name}={}", encode_part(value)))
        })
        .collect::<Vec<_>>()
        .join("&"))
}

/// Whether `part` is a path-safe segment (S-17.14): not empty, made of
/// letters, digits, `-`, `_` and `.`, and not only dots.
fn path_safe(part: &str) -> bool {
    !part.is_empty()
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        && !part.bytes().all(|byte| byte == b'.')
}

/// `owner` and `name` for the model page and the model card (S-17.14), or
/// their 400.
pub(super) fn model_page(owner: &str, name: &str) -> Result<(), ApiError> {
    if path_safe(owner) && path_safe(name) {
        Ok(())
    } else {
        Err(ApiError::malformed(format!(
            "repo `{owner}/{name}` is not an owner/name pair of path-safe segments"
        )))
    }
}

/// Whether `part` is a valid part of a repo name (S-17.17): 1 to 96
/// characters of letters, digits, `.`, `_` and `-`, starting and ending
/// with a letter, digit or `_`, without `--` or `..`, and not ending
/// `.git`.
pub(crate) fn repo_part(part: &str) -> bool {
    let edge =
        |byte: Option<&u8>| byte.is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_');
    (1..=96).contains(&part.len())
        && part
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
        && edge(part.as_bytes().first())
        && edge(part.as_bytes().last())
        && !part.contains("--")
        && !part.contains("..")
        && !part.to_ascii_lowercase().ends_with(".git")
}

/// `owner` and `name` for the version list (S-17.17), or its 400.
pub(super) fn version_list(owner: &str, name: &str) -> Result<(), ApiError> {
    if repo_part(owner) && repo_part(name) {
        Ok(())
    } else {
        Err(ApiError::malformed(format!(
            "Invalid repo: '{owner}/{name}'"
        )))
    }
}

use crate::download::fetch::part_path;
use crate::download::label::file_label;
use crate::download::label::preferred;
use crate::download::label::valid_version;
use crate::download::list::RepoFile;
use crate::download::pick::holds_lower_quant;
use crate::download::pick::is_model_file;
use crate::download::pick::is_projector;
use crate::download::pick::pick_among;
use crate::download::pick::projector;
use crate::download::record::Copies;
use crate::download::record::inside;
use crate::library::found::marked;
use schemars::JsonSchema;
use serde::Serialize;
use std::collections::HashMap;
use std::collections::HashSet;
use std::fs;
use std::path::Path;
/// The most model files a list may have: a safety net far above any real
/// repo (the largest have a few hundred).
pub(super) const MAX_MODEL_FILES: usize = 10_000;

/// One row of the version list (S-17.17), in its order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "the fields are the route's JSON fields (S-17.17)"
)]
#[schemars(rename = "ModelVersion")]
pub(crate) struct Row {
    file: String,
    quant: String,
    size_bytes: u64,
    download_bytes: u64,
    downloaded: bool,
    partly_downloaded: bool,
    remaining_bytes: Option<u64>,
    unfinished_transport: Option<&'static str>,
    resumable: bool,
    has_update: bool,
    missing_helper_file: Option<String>,
    missing_helper_bytes: u64,
}

/// The version list (S-17.17).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "ModelVersions")]
pub(crate) struct VersionList {
    repo: String,
    versions: Vec<Row>,
    vision: bool,
    default_version: Option<String>,
    from_disk: bool,
}

/// The file list of `repo` within the safety net, or why it is not (for
/// S-17.17's `Could not list the versions of <repo>: <reason>`).
pub(super) fn within_bounds(repo: &str, files: &[RepoFile]) -> Result<(), String> {
    let model_files = files
        .iter()
        .filter(|file| is_model_file(&file.path))
        .count();
    if model_files > MAX_MODEL_FILES {
        Err(format!(
            "the file list of {repo} has {model_files} GGUF model files, more than the {MAX_MODEL_FILES} the Gateway reads"
        ))
    } else {
        Ok(())
    }
}

/// The versions in `files`, in listing order: each label (letter case
/// ignored) once, named by its first file's label, with its files
/// (S-17.16).
pub(crate) fn grouped(files: &[RepoFile]) -> Vec<(String, Vec<RepoFile>)> {
    let models: Vec<(&RepoFile, String)> = files
        .iter()
        .filter(|file| is_model_file(&file.path))
        .map(|file| (file, file.path.to_ascii_lowercase()))
        .collect();
    let by_path: HashMap<&str, &RepoFile> = files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .rev()
        .collect();
    let mut seen = HashSet::new();
    let mut versions = Vec::new();
    for (file, _) in &models {
        let label = file_label(&file.path);
        if !valid_version(&label) || !seen.insert(label.to_lowercase()) {
            continue;
        }
        let lower = label.to_ascii_lowercase();
        let candidates: Vec<&RepoFile> = models
            .iter()
            .filter(|(_, path)| holds_lower_quant(path, &lower))
            .map(|(file, _)| *file)
            .collect();
        if let Some(Ok(picked)) = pick_among(&candidates, |path| by_path.get(path).copied()) {
            versions.push((label, picked));
        }
    }
    versions
}

/// The repo `repo`'s version list from its file list `files` and the
/// copies in its folder of the models folder.
pub(crate) fn versions(repo: &str, files: &[RepoFile], copies: &Copies) -> VersionList {
    let grouped = grouped(files);
    let projectors: Vec<&RepoFile> = files
        .iter()
        .filter(|file| is_projector(&file.path))
        .collect();
    let chosen = projector(files);
    let top: Vec<&(String, Vec<RepoFile>)> = grouped
        .iter()
        .filter(|(_, files)| files.first().is_some_and(|file| !file.path.contains('/')))
        .collect();
    let candidates: Vec<&str> = if top.is_empty() {
        grouped.iter().map(|(label, _)| label.as_str()).collect()
    } else {
        top.iter().map(|(label, _)| label.as_str()).collect()
    };
    let default_version = preferred(&candidates).map(|at| candidates[at].to_owned());
    let mut rows: Vec<Row> = grouped
        .iter()
        .map(|(label, version)| {
            row(
                copies,
                Version {
                    label,
                    files: version,
                    projectors: &projectors,
                    chosen,
                },
            )
        })
        .collect();
    rows.sort_by_key(|row| std::cmp::Reverse(row.size_bytes));
    VersionList {
        repo: repo.to_owned(),
        versions: rows,
        vision: !projectors.is_empty(),
        default_version,
        from_disk: false,
    }
}

/// One version and the repo's projectors.
#[derive(Debug, Clone, Copy)]
struct Version<'a> {
    label: &'a str,
    files: &'a [RepoFile],
    projectors: &'a [&'a RepoFile],
    chosen: Option<&'a RepoFile>,
}

/// The length of `file`'s unfinished `.part` file in the models folder.
fn part_length(repo_dir: &Path, file: &RepoFile) -> Option<u64> {
    fs::metadata(part_path(&inside(repo_dir, &file.path)))
        .ok()
        .filter(fs::Metadata::is_file)
        .map(|meta| meta.len())
}

/// Whether `file` has an unfinished `.xet.part` file in the models folder.
fn has_xet_part(repo_dir: &Path, file: &RepoFile) -> bool {
    let mut name = inside(repo_dir, &file.path).into_os_string();
    name.push(".xet.part");
    Path::new(&name).is_file()
}

/// Whether the copy at `file`'s path is that file as listed (S-17.21): its
/// identity is the listed SHA-256, or it is known only by its size and has
/// the listed size.
fn up_to_date(copies: &Copies, file: &RepoFile, listed: &str) -> bool {
    let Some(size) = copies.size(&file.path) else {
        return false;
    };
    match copies.identity(&file.path, size) {
        Some(known) => known.eq_ignore_ascii_case(listed),
        None => size == file.size,
    }
}

/// The row of `version` (S-17.17, S-17.19 to S-17.21).
fn row(copies: &Copies, version: Version<'_>) -> Row {
    let repo_dir = copies.repo_dir();
    let files = version.files;
    let size_bytes: u64 = files.iter().map(|file| file.size).sum();
    let chosen_size = version.chosen.map_or(0, |file| file.size);
    let any_projector_counted = version.projectors.iter().any(|file| copies.counted(file));
    // S-17.19: a projector "on the computer", whatever its size.
    let any_projector_present = version
        .projectors
        .iter()
        .any(|file| copies.size(&file.path).is_some());
    let all_counted = files.iter().all(|file| copies.counted(file))
        && (version.projectors.is_empty() || any_projector_counted);
    let present: Option<Vec<u64>> = files.iter().map(|file| copies.size(&file.path)).collect();
    let near_enough = present.is_some_and(|sizes| {
        u128::from(sizes.iter().sum::<u64>()) * 100 >= u128::from(size_bytes) * 99
    }) && (version.projectors.is_empty() || any_projector_present);
    let mark = marked(repo_dir, version.label);
    let downloaded = !mark && (all_counted || near_enough);
    let part = files
        .iter()
        .any(|file| part_length(repo_dir, file).is_some());
    let xet = files.iter().any(|file| has_xet_part(repo_dir, file));
    let partly =
        !downloaded && (files.iter().any(|file| copies.counted(file)) || part || xet || mark);
    let left = |file: &RepoFile| {
        if copies.counted(file) {
            0
        } else {
            file.size
                .saturating_sub(part_length(repo_dir, file).unwrap_or(0))
        }
    };
    let remaining_bytes = partly.then(|| {
        let projector = match version.chosen {
            Some(_) if any_projector_present => 0,
            Some(file) => left(file),
            None => 0,
        };
        files.iter().map(left).sum::<u64>() + projector
    });
    let unfinished_transport = match (partly, part, xet) {
        (true, true, _) => Some("http"),
        (true, false, true) => Some("xet"),
        _ => None,
    };
    let has_update = downloaded
        && files.iter().chain(version.chosen).any(|file| {
            file.sha256
                .as_deref()
                .is_some_and(|listed| !up_to_date(copies, file, listed))
        });
    Row {
        file: files
            .first()
            .map_or_else(String::new, |file| file.path.clone()),
        quant: version.label.to_owned(),
        size_bytes,
        download_bytes: size_bytes + chosen_size,
        downloaded,
        partly_downloaded: partly,
        remaining_bytes,
        unfinished_transport,
        resumable: unfinished_transport == Some("http"),
        has_update,
        missing_helper_file: None,
        missing_helper_bytes: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::hub_query;

    fn refused(query: &str) -> String {
        hub_query(query).unwrap_err().object()["message"]
            .as_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn s17_13_known_fields_become_hugging_face_s_query() {
        assert_eq!(hub_query("").unwrap(), "");
        assert_eq!(
            hub_query(
                "pipeline_tag=text-generation&full=true&limit=100&direction=-1&sort=trendingScore&filter=gguf&q=qwen+3%2Fb&other=1&other=2"
            )
            .unwrap(),
            "search=qwen%203%2Fb&filter=gguf&sort=trendingScore&direction=-1&limit=100&full=true&pipeline_tag=text-generation"
        );
        assert_eq!(hub_query("limit=1&q=").unwrap(), "search=&limit=1");
    }

    #[test]
    fn s17_13_bad_fields_are_refused() {
        assert_eq!(refused("q=a&q=b"), "duplicate query field q");
        assert_eq!(refused("limit=5&limit=5"), "duplicate query field limit");
        assert_eq!(
            refused("pipeline_tag=text-generation&pipeline_tag=text-to-image"),
            "pipeline_tag must appear at most once"
        );
        assert_eq!(refused("filter=onnx"), "unsupported filter value \"onnx\"");
        assert_eq!(refused("sort=likes"), "unsupported sort value \"likes\"");
        assert_eq!(refused("direction=1"), "unsupported direction value \"1\"");
        assert_eq!(refused("full=false"), "unsupported full value \"false\"");
        assert_eq!(refused("pipeline_tag=x"), "unsupported pipeline_tag \"x\"");
        for limit in [
            "0", "101", "x", "", "1.5", "-1", "300", "+5", "005", "05", "%205", "1e2",
        ] {
            assert_eq!(
                refused(&format!("limit={limit}")),
                "limit must be an integer from 1 through 100",
                "{limit}"
            );
        }
        assert_eq!(refused("q=%FF"), "unsupported q value \"%FF\"");
    }
}

#[cfg(test)]
mod names_tests {
    use super::{model_page, version_list};

    #[test]
    fn s17_14_a_model_page_takes_path_safe_segments() {
        for (owner, name) in [("Qwen", "Qwen3-4B-GGUF"), ("a.b", "c_d"), ("x", ".a")] {
            assert!(model_page(owner, name).is_ok(), "{owner}/{name}");
        }
        for (owner, name) in [
            ("", "x"),
            ("x", ".."),
            ("...", "x"),
            ("a%2Fb", "x"),
            ("x", "a%5Cb"),
            ("x", "a%2e%2e"),
            ("a b", "x"),
            ("ü", "x"),
        ] {
            assert!(model_page(owner, name).is_err(), "{owner}/{name}");
        }
    }

    #[test]
    fn s17_17_a_version_list_takes_a_valid_repo_name() {
        for (owner, name) in [("Qwen", "Qwen3-4B-GGUF"), ("_a", "b_"), ("a.b", "c-d")] {
            assert!(version_list(owner, name).is_ok(), "{owner}/{name}");
        }
        let long = "a".repeat(97);
        for (owner, name) in [
            ("", "x"),
            ("x", long.as_str()),
            ("-a", "x"),
            ("a", "x."),
            ("a--b", "x"),
            ("a", "x..y"),
            ("a", "x.git"),
            ("a", "x.GIT"),
            ("a%2Fb", "x"),
            ("..", "x"),
        ] {
            assert!(version_list(owner, name).is_err(), "{owner}/{name}");
        }
    }
}

#[cfg(test)]
#[path = "search-versions-tests.rs"]
mod versions_tests;
