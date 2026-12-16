//! The fake Hugging Face's routes.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Request, State};
use axum::http::header;
use axum::response::Response;
use serde_json::{Value, json};

use super::{COMMIT, CONFIG_FILE, FileOptions, HfConfig, REPOS_DIR};
use crate::http::{Received, Transfer, WebArgs, answer, percent_decode, rule_answer, transfer};
use crate::rule::RuleCounts;
use crate::sha256_hex;

/// What the routes share.
#[derive(Debug)]
struct Shared {
    root: PathBuf,
    port: u16,
    /// The file host's port (downloads redirected there).
    file_port: u16,
    rules: RuleCounts,
    /// How many downloads of each file were dropped so far.
    drops: Mutex<HashMap<String, u32>>,
}

/// The routers for the fake started with `args`: Hugging Face itself, and
/// the file host that serves `/files/<org>/<repo>/<path>` when downloads are
/// redirected.
pub(super) fn app(args: WebArgs) -> (Router, Router) {
    let shared = Arc::new(Shared {
        root: args.root,
        port: args.port,
        file_port: args.file_port,
        rules: RuleCounts::default(),
        drops: Mutex::new(HashMap::new()),
    });
    (
        Router::new()
            .fallback(route)
            .with_state(Arc::clone(&shared)),
        Router::new().fallback(file_route).with_state(shared),
    )
}

/// Hugging Face's error answer.
fn hf_error(status: u16, code: Option<&str>, message: &str) -> Response {
    let mut headers = vec![
        ("content-type", "application/json; charset=utf-8"),
        ("x-error-message", message),
    ];
    if let Some(code) = code {
        headers.push(("x-error-code", code));
    }
    answer(status, &headers, json!({"error": message}).to_string())
}

/// A path part (after `%XX` escapes are decoded) that could leave the root
/// folder.
fn unsafe_part(part: &str) -> bool {
    part.is_empty() || part == "." || part == ".." || part.contains(['/', '\\', ':'])
}

/// Records the request on `port`, reads the settings and applies the rules;
/// the answer when one of those decides it.
fn prepare(shared: &Shared, received: &Received, port: u16) -> Result<HfConfig, Box<Response>> {
    received.record(&shared.root, port, None);
    let config: HfConfig = crate::read_json_or_default(&shared.root.join(CONFIG_FILE))
        .map_err(|error| Box::new(answer(500, &[], format!("fake-hf: {error}"))))?;
    match shared
        .rules
        .pick(&config.rules, &received.method, &received.path)
    {
        Some(rule) => Err(Box::new(rule_answer(&rule))),
        None => Ok(config),
    }
}

/// The request's path parts, with `%XX` escapes decoded.
fn path_parts(received: &Received) -> Vec<String> {
    received
        .path
        .trim_start_matches('/')
        .split('/')
        .map(percent_decode)
        .collect()
}

/// Every request to Hugging Face itself: recorded first, then answered.
async fn route(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let received = Received::read(request).await;
    let config = match prepare(&shared, &received, shared.port) {
        Ok(config) => config,
        Err(answer) => return *answer,
    };
    let refused = received
        .header(header::AUTHORIZATION)
        .and_then(|value| value.strip_prefix("Bearer "))
        .is_some_and(|token| config.refused_tokens.iter().any(|known| known == token));
    if refused {
        return hf_error(401, None, "Invalid credentials in Authorization header");
    }
    let parts = path_parts(&received);
    let mut parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    // A release file is served as the repo's file of that path.
    if let [org, repo, "releases", "download", tag, name] = parts.as_slice() {
        parts = vec![
            org, repo, "resolve", "main", "releases", "download", tag, name,
        ];
    }
    let read = matches!(received.method.as_str(), "GET" | "HEAD");
    if let [org, repo, "resolve", _, rest @ ..] = parts.as_slice()
        && received.method == "GET"
    {
        let key = format!("{org}/{repo}/{}", rest.join("/"));
        if let Some(gate) = config
            .files
            .get(&key)
            .and_then(|options| options.wait_for.as_deref())
        {
            wait_for_gate(&shared.root, gate).await;
        }
    }
    match parts.as_slice() {
        ["api", "models", org, repo, "tree", revision, rest @ ..] if read => {
            let rest: Vec<&str> = rest.iter().copied().filter(|p| !p.is_empty()).collect();
            let lookup = Lookup::new(
                &shared,
                &config,
                Some(&received),
                org,
                repo,
                revision,
                &rest,
            );
            lookup.map_or_else(
                |refusal| *refusal,
                |lookup| tree(&shared, &config, &received, &lookup),
            )
        }
        [org, repo, "resolve", revision, rest @ ..] if read && !rest.is_empty() => {
            let lookup = Lookup::new(&shared, &config, Some(&received), org, repo, revision, rest);
            lookup.map_or_else(
                |refusal| *refusal,
                |lookup| resolve(&shared, &config, &received, &lookup, false),
            )
        }
        [org, repo, "raw", revision, rest @ ..] if read && !rest.is_empty() => {
            // A model card is public, as a gated repo's page is.
            let lookup = Lookup::new(&shared, &config, None, org, repo, revision, rest);
            lookup.map_or_else(|refusal| *refusal, |lookup| raw(&lookup))
        }
        ["api", "whoami-v2"] if received.method == "GET" => {
            if let Some(gate) = config.whoami_wait_for.as_deref() {
                wait_for_gate(&shared.root, gate).await;
            }
            super::pages::whoami(&config, &received)
        }
        ["api", "models"] if read => super::pages::search(&shared.root, &config, &received),
        ["api", "models", org, repo] if read => {
            if let Some(gate) = config.page_wait_for.as_deref() {
                wait_for_gate(&shared.root, gate).await;
            }
            // A gated repo's page is public; only its files are gated.
            let lookup = Lookup::new(&shared, &config, None, org, repo, "main", &[]);
            lookup.map_or_else(
                |refusal| *refusal,
                |lookup| {
                    super::pages::model_page(&config, &received, &lookup.repo, &lookup.repo_dir)
                },
            )
        }
        // Everything else, publishers' pictures (`/api/avatars/<owner>`)
        // included, is not found.
        _ => hf_error(404, None, "Not Found"),
    }
}

/// Waits until the file `gate` exists in `root` (a test opens it), at most
/// a minute.
async fn wait_for_gate(root: &std::path::Path, gate: &str) {
    let started = std::time::Instant::now();
    while !root.join(gate).exists() && started.elapsed() < std::time::Duration::from_secs(60) {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

/// Every request to the file host: recorded first, then answered. It has no
/// gate, as Hugging Face's file servers take signed addresses instead.
async fn file_route(State(shared): State<Arc<Shared>>, request: Request) -> Response {
    let received = Received::read(request).await;
    let config = match prepare(&shared, &received, shared.file_port) {
        Ok(config) => config,
        Err(answer) => return *answer,
    };
    let parts = path_parts(&received);
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let read = matches!(received.method.as_str(), "GET" | "HEAD");
    match parts.as_slice() {
        ["files", org, repo, rest @ ..] if read && !rest.is_empty() => {
            let lookup = Lookup::new(&shared, &config, None, org, repo, "main", rest);
            lookup.map_or_else(
                |refusal| *refusal,
                |lookup| resolve(&shared, &config, &received, &lookup, true),
            )
        }
        _ => hf_error(404, None, "Not Found"),
    }
}

/// A repo and a path in it, checked.
#[derive(Debug)]
struct Lookup {
    /// `org/repo`.
    repo: String,
    /// The path in the repo, with `/`; empty for the repo itself.
    path: String,
    /// Where that is on disk.
    place: PathBuf,
    /// The repo's folder.
    repo_dir: PathBuf,
}

impl Lookup {
    /// Checks the names, the gate (when `gated_by` gives the request) and
    /// the revision, in Hugging Face's order.
    fn new(
        shared: &Shared,
        config: &HfConfig,
        gated_by: Option<&Received>,
        org: &str,
        repo: &str,
        revision: &str,
        rest: &[&str],
    ) -> Result<Self, Box<Response>> {
        if [org, repo].iter().chain(rest).any(|part| unsafe_part(part)) {
            return Err(Box::new(hf_error(400, None, "Invalid path")));
        }
        let name = format!("{org}/{repo}");
        let repo_dir = shared.root.join(REPOS_DIR).join(org).join(repo);
        if !repo_dir.is_dir() {
            // Hugging Face answers a missing repo as it answers a private
            // one: 401.
            let status = if config.missing_repo_404 { 404 } else { 401 };
            return Err(Box::new(hf_error(
                status,
                Some("RepoNotFound"),
                "Repository not found",
            )));
        }
        if let (Some(token), Some(received)) = (config.gated.get(&name), gated_by) {
            let expected = format!("Bearer {token}");
            match received.header(header::AUTHORIZATION) {
                Some(sent) if sent == expected => {}
                Some(_) => {
                    let message = format!(
                        "Access to model {name} is restricted and you are not in the authorized list."
                    );
                    return Err(Box::new(hf_error(403, Some("GatedRepo"), &message)));
                }
                None => {
                    let message = format!(
                        "Access to model {name} is restricted. You must have access to it and be authenticated to access it."
                    );
                    return Err(Box::new(hf_error(401, Some("GatedRepo"), &message)));
                }
            }
        }
        if revision != "main" {
            let message = format!("Invalid rev id: {revision}");
            return Err(Box::new(hf_error(404, Some("RevisionNotFound"), &message)));
        }
        let place = rest
            .iter()
            .fold(repo_dir.clone(), |folder, part| folder.join(part));
        Ok(Self {
            repo: name,
            path: rest.join("/"),
            place,
            repo_dir,
        })
    }
}

/// A file's bytes and listed details.
pub(super) struct Listed {
    pub(super) bytes: Bytes,
    /// The SHA-256 listed (none when listed without `lfs`).
    pub(super) sha256: Option<String>,
    /// A stand-in for the git object id.
    pub(super) oid: String,
}

pub(super) fn listed(path: &Path, options: &FileOptions) -> Option<Listed> {
    let bytes = Bytes::from(std::fs::read(path).ok()?);
    let real = sha256_hex(&bytes);
    let oid = sha256_hex(real.as_bytes())[..40].to_owned();
    let sha256 = (!options.no_lfs).then(|| options.sha256.clone().unwrap_or(real));
    Some(Listed { bytes, sha256, oid })
}

/// Every file and folder under `dir`, with paths relative to `base` (with
/// `/`), going down into folders when `recursive`; sorted by path.
pub(super) fn entries(
    base: &Path,
    dir: &Path,
    recursive: bool,
    found: &mut Vec<(String, PathBuf)>,
) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        let Ok(relative) = path.strip_prefix(base) else {
            continue;
        };
        let relative: Vec<String> = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect();
        found.push((relative.join("/"), path.clone()));
        if recursive && path.is_dir() {
            entries(base, &path, recursive, found);
        }
    }
    found.sort();
}

fn tree(shared: &Shared, config: &HfConfig, received: &Received, lookup: &Lookup) -> Response {
    if !lookup.place.is_dir() {
        let message = format!("{} does not exist on \"main\"", lookup.path);
        return hf_error(404, Some("EntryNotFound"), &message);
    }
    let recursive = matches!(received.query_value("recursive"), Some("true" | "1"));
    let mut found = Vec::new();
    entries(&lookup.repo_dir, &lookup.place, recursive, &mut found);
    let all: Vec<Value> = found
        .iter()
        .filter_map(|(path, place)| {
            if place.is_dir() {
                return Some(json!({"type": "directory", "oid": COMMIT, "size": 0, "path": path}));
            }
            let options = config
                .files
                .get(&format!("{}/{path}", lookup.repo))
                .cloned()
                .unwrap_or_default();
            let file = listed(place, &options)?;
            let size = file.bytes.len();
            let mut entry = json!({"type": "file", "oid": file.oid, "size": size, "path": path});
            if let Some(sha256) = file.sha256 {
                entry["lfs"] = json!({"oid": sha256, "size": size, "pointerSize": 134});
            }
            Some(entry)
        })
        .collect();
    let start = received
        .query_value("cursor")
        .and_then(|cursor| cursor.parse::<usize>().ok())
        .unwrap_or(0)
        .min(all.len());
    let end = config
        .page_size
        .map_or(all.len(), |size| (start + size.max(1)).min(all.len()));
    let body = Value::Array(all[start..end].to_vec()).to_string();
    let mut headers = vec![("content-type", "application/json; charset=utf-8".to_owned())];
    if end < all.len() {
        let mut query: Vec<&str> = received
            .query
            .split('&')
            .filter(|pair| !pair.is_empty() && !pair.starts_with("cursor="))
            .collect();
        let cursor = format!("cursor={end}");
        query.push(&cursor);
        let next = format!(
            "<http://127.0.0.1:{}{}?{}>; rel=\"next\"",
            shared.port,
            received.path,
            query.join("&")
        );
        headers.push(("link", next));
    }
    let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
    answer(200, &headers, body)
}

/// A file as text (`/raw/`), as Hugging Face sends a model card: 200 with
/// `text/plain; charset=utf-8`, or 404 with `EntryNotFound` when the repo
/// has no such file.
fn raw(lookup: &Lookup) -> Response {
    match std::fs::read(&lookup.place) {
        Ok(bytes) if lookup.place.is_file() => answer(
            200,
            &[
                ("content-type", "text/plain; charset=utf-8"),
                ("x-repo-commit", COMMIT),
            ],
            bytes,
        ),
        _ => hf_error(404, Some("EntryNotFound"), "Entry not found"),
    }
}

/// A file download. On Hugging Face itself with `redirect_downloads` set, a
/// 302 to the file host with the file's details; otherwise the bytes.
fn resolve(
    shared: &Shared,
    config: &HfConfig,
    received: &Received,
    lookup: &Lookup,
    on_file_host: bool,
) -> Response {
    let key = format!("{}/{}", lookup.repo, lookup.path);
    let options = config.files.get(&key).cloned().unwrap_or_default();
    let Some(file) = lookup
        .place
        .is_file()
        .then(|| listed(&lookup.place, &options))
        .flatten()
    else {
        return hf_error(404, Some("EntryNotFound"), "Entry not found");
    };
    let size = file.bytes.len().to_string();
    let mut headers = vec![("x-repo-commit", COMMIT.to_owned())];
    match &file.sha256 {
        Some(sha256) => {
            headers.push(("etag", format!("\"{sha256}\"")));
            headers.push(("x-linked-etag", format!("\"{sha256}\"")));
            headers.push(("x-linked-size", size));
        }
        None => headers.push(("etag", format!("\"{}\"", file.oid))),
    }
    if config.redirect_downloads && !on_file_host {
        let location = format!(
            "http://127.0.0.1:{}/files/{}/{}",
            shared.file_port, lookup.repo, lookup.path
        );
        headers.push(("location", location));
        let headers: Vec<(&str, &str)> = headers.iter().map(|(n, v)| (*n, v.as_str())).collect();
        return answer(302, &headers, "");
    }
    let head = received.method == "HEAD";
    let drop_after = options.drop_after.filter(|_| {
        if head {
            return false;
        }
        let mut drops = shared.drops.lock().unwrap_or_else(PoisonError::into_inner);
        let done = drops.entry(key.clone()).or_insert(0);
        let applies = options.drop_times.is_none_or(|times| *done < times);
        if applies {
            *done += 1;
        }
        applies
    });
    transfer(&Transfer {
        data: file.bytes,
        headers,
        range: received.header(header::RANGE),
        ignore_range: options.ignore_range,
        head,
        drop_after,
        bytes_per_second: options.bytes_per_second.or(config.bytes_per_second),
    })
}

#[cfg(test)]
mod tests {
    use super::unsafe_part;

    #[test]
    fn parts_that_could_leave_the_root_are_refused() {
        for part in ["", ".", "..", "a\\b", "../x", "C:"] {
            assert!(unsafe_part(part), "{part:?}");
        }
        assert!(!unsafe_part("Qwen3-4B-Q4_K_M.gguf"));
    }
}
