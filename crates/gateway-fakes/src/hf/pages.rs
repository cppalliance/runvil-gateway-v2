//! The fake Hugging Face's search and model pages.

use std::path::{Path, PathBuf};

use axum::response::Response;
use serde_json::{Map, Value, json};

use super::server::{entries, listed};
use super::{COMMIT, HfConfig, REPOS_DIR};
use crate::http::{Received, answer, percent_decode};
use crate::sha256_hex;

/// When a repo's details give no date.
const DEFAULT_DATE: &str = "2026-01-01T00:00:00.000Z";

/// Every repo under `root`, as `org/repo`, with its folder; sorted.
fn repos(root: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    let Ok(orgs) = std::fs::read_dir(root.join(REPOS_DIR)) else {
        return found;
    };
    for org in orgs.flatten().filter(|entry| entry.path().is_dir()) {
        let Ok(repos) = std::fs::read_dir(org.path()) else {
            continue;
        };
        for repo in repos.flatten().filter(|entry| entry.path().is_dir()) {
            let name = format!(
                "{}/{}",
                org.file_name().to_string_lossy(),
                repo.file_name().to_string_lossy()
            );
            found.push((name, repo.path()));
        }
    }
    found.sort();
    found
}

/// The files of the repo in `repo_dir`, as `(path, place)`, sorted.
fn files(repo_dir: &Path) -> Vec<(String, PathBuf)> {
    let mut found = Vec::new();
    entries(repo_dir, repo_dir, true, &mut found);
    found.retain(|(_, place)| place.is_file());
    found
}

/// The details search results and model pages share.
fn details(config: &HfConfig, name: &str, files: &[(String, PathBuf)]) -> Map<String, Value> {
    let model = config.models.get(name).cloned().unwrap_or_default();
    let gguf = files
        .iter()
        .any(|(path, _)| path.to_ascii_lowercase().ends_with(".gguf"));
    let mut tags = model.tags.clone();
    if gguf {
        tags.insert(0, "gguf".to_owned());
    }
    let gated = match model.gated {
        Some(gated) => json!(gated),
        None if config.gated.contains_key(name) => json!("manual"),
        None => json!(false),
    };
    let date = model.last_modified.as_deref().unwrap_or(DEFAULT_DATE);
    let author = name.split('/').next().unwrap_or_default();
    let value = json!({
        "_id": sha256_hex(name.as_bytes())[..24],
        "id": name,
        "modelId": name,
        "author": author,
        "likes": model.likes,
        "downloads": model.downloads,
        "trendingScore": model.trending_score,
        "lastModified": date,
        "createdAt": date,
        "private": model.private,
        "gated": gated,
        "pipeline_tag": model.pipeline_tag,
        "library_name": if gguf { json!("gguf") } else { Value::Null },
        "tags": tags,
    });
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// A JSON answer.
fn json_answer(status: u16, value: &Value) -> Response {
    answer(
        status,
        &[("content-type", "application/json; charset=utf-8")],
        value.to_string(),
    )
}

/// `GET /api/models?…`: the search.
pub(super) fn search(root: &Path, config: &HfConfig, received: &Received) -> Response {
    let field = |name: &str| received.query_value(name).map(percent_decode);
    let wanted = field("search").unwrap_or_default().to_lowercase();
    let gguf_only = field("filter").as_deref() == Some("gguf");
    let pipeline = field("pipeline_tag");
    let full = field("full").as_deref() == Some("true");
    let mut results: Vec<Map<String, Value>> = repos(root)
        .into_iter()
        .filter(|(name, _)| name.to_lowercase().contains(&wanted))
        .filter_map(|(name, repo_dir)| {
            let files = files(&repo_dir);
            let mut result = details(config, &name, &files);
            let tagged = result["tags"]
                .as_array()
                .is_some_and(|tags| tags.contains(&json!("gguf")));
            if (gguf_only && !tagged)
                || pipeline
                    .as_ref()
                    .is_some_and(|tag| result["pipeline_tag"] != json!(tag))
            {
                return None;
            }
            if full {
                let siblings: Vec<Value> = files
                    .iter()
                    .map(|(path, _)| json!({"rfilename": path}))
                    .collect();
                result.insert("siblings".to_owned(), Value::Array(siblings));
            }
            Some(result)
        })
        .collect();
    if let Some(sort) = field("sort") {
        results.sort_by(|a, b| {
            let (a, b) = (&a[sort.as_str()], &b[sort.as_str()]);
            match (a.as_i64(), b.as_i64()) {
                (Some(a), Some(b)) => b.cmp(&a),
                _ => b.as_str().cmp(&a.as_str()),
            }
        });
    }
    if let Some(limit) = field("limit").and_then(|limit| limit.parse::<usize>().ok()) {
        results.truncate(limit);
    }
    json_answer(
        200,
        &Value::Array(results.into_iter().map(Value::Object).collect()),
    )
}

/// `GET /api/models/<org>/<repo>[?blobs=true]`: the model page of the repo
/// `name` in `repo_dir`.
pub(super) fn model_page(
    config: &HfConfig,
    received: &Received,
    name: &str,
    repo_dir: &Path,
) -> Response {
    let blobs = received.query_value("blobs") == Some("true");
    let files = files(repo_dir);
    let mut page = details(config, name, &files);
    let mut used = 0;
    let siblings: Vec<Value> = files
        .iter()
        .filter_map(|(path, place)| {
            let options = config
                .files
                .get(&format!("{name}/{path}"))
                .cloned()
                .unwrap_or_default();
            let file = listed(place, &options)?;
            let size = file.bytes.len();
            used += size;
            let mut sibling = json!({"rfilename": path});
            if blobs {
                sibling["blobId"] = json!(file.oid);
                sibling["size"] = json!(size);
                if let Some(sha256) = file.sha256 {
                    sibling["lfs"] = json!({"sha256": sha256, "size": size, "pointerSize": 134});
                }
            }
            Some(sibling)
        })
        .collect();
    page.insert("sha".to_owned(), json!(COMMIT));
    page.insert("disabled".to_owned(), json!(false));
    page.insert("usedStorage".to_owned(), json!(used));
    page.insert("siblings".to_owned(), Value::Array(siblings));
    json_answer(200, &Value::Object(page))
}

/// `GET /api/whoami-v2`, the token check: 200 for a token in
/// [`HfConfig::tokens`], else 401 as Hugging Face answers a bad one.
pub(super) fn whoami(config: &HfConfig, received: &Received) -> Response {
    let sent = received
        .header(axum::http::header::AUTHORIZATION)
        .and_then(|value| value.strip_prefix("Bearer "));
    if sent.is_some_and(|token| config.tokens.iter().any(|known| known == token)) {
        return json_answer(200, &json!({"type": "user", "name": "fake-user"}));
    }
    let message = "Invalid credentials in Authorization header";
    answer(
        401,
        &[
            ("content-type", "application/json; charset=utf-8"),
            ("x-error-message", message),
        ],
        json!({"error": message}).to_string(),
    )
}
