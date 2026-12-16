//! Paginated Hugging Face repository file listing (`GET /api/models/<org>/<repo>/tree/main?recursive=true`)
//! bounded by per-page byte, total-entry, and page-count caps.

use crate::error::HfError;
use crate::hub::{Body, Hub, encode_part, read_at_most};
use reqwest::header::{HeaderMap, LINK};
use serde::Deserialize;

/// Maximum pages followed across `Link: <...>; rel="next"` headers so a
/// circular pagination loop cannot run forever.
const MAX_PAGES: usize = 10_000;

/// Maximum bytes read from a single listing page.
pub(crate) const MAX_PAGE_BYTES: usize = 16 * 1024 * 1024;

/// Maximum entries (files and directories combined) accepted across all pages.
pub(crate) const MAX_ENTRIES: usize = 100_000;

/// One file entry returned by Hugging Face's repository tree listing.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RepoFile {
    /// Forward-slash-delimited path inside the repository.
    pub path: String,
    /// Size in bytes (`lfs.size` when stored in Git LFS, otherwise `size`).
    pub size: u64,
    /// Published SHA-256 hex digest (`lfs.oid`), when stored in Git LFS.
    pub sha256: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Entry {
    #[serde(rename = "type")]
    kind: String,
    path: String,
    #[serde(default)]
    size: u64,
    #[serde(default)]
    lfs: Option<Lfs>,
}

#[derive(Debug, Deserialize)]
struct Lfs {
    oid: String,
    size: u64,
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// Lists all files in `org/repo` on Hugging Face.
///
/// # Errors
/// Returns [`HfError::ListRefused`] on a non-2xx HTTP status or
/// [`HfError::ListNoAnswer`] on transport, size-cap, or JSON parse failures.
pub async fn list(hub: &Hub, org: &str, repo: &str) -> Result<Vec<RepoFile>, HfError> {
    let name = format!("{org}/{repo}");
    let mut url = format!(
        "{}/api/models/{}/{}/tree/main?recursive=true",
        hub.base(),
        encode_part(org),
        encode_part(repo)
    );
    let no_answer = |reason: String| HfError::ListNoAnswer {
        repo: name.clone(),
        reason,
    };
    let unreadable =
        |why: &str| no_answer(format!("the file list of {name} is not readable ({why})"));
    let mut files = Vec::new();
    let mut entries_seen = 0;
    for _ in 0..MAX_PAGES {
        let response = hub.get(&url, None).await.map_err(no_answer)?;
        let status = response.status();
        if !status.is_success() {
            return Err(HfError::ListRefused {
                repo: name,
                status: status.as_u16(),
                advice: hub.advice(),
                error_code: header_text(response.headers(), "x-error-code"),
                error_message: header_text(response.headers(), "x-error-message"),
            });
        }
        let next = response
            .headers()
            .get_all(LINK)
            .iter()
            .filter_map(|value| value.to_str().ok())
            .find_map(next_link);
        let read = read_at_most(response, MAX_PAGE_BYTES)
            .await
            .map_err(no_answer)?;
        let Body::Whole(body) = read else {
            return Err(unreadable(&format!(
                "a page is larger than {MAX_PAGE_BYTES} bytes"
            )));
        };
        let entries: Vec<Entry> =
            serde_json::from_slice(&body).map_err(|error| unreadable(&error.to_string()))?;
        entries_seen += entries.len();
        if entries_seen > MAX_ENTRIES {
            return Err(unreadable(&format!(
                "it has more than {MAX_ENTRIES} entries"
            )));
        }
        files.extend(entries.into_iter().filter_map(to_repo_file));
        match next {
            Some(next) => url = next,
            None => return Ok(files),
        }
    }
    Err(no_answer("the file list never ended".to_owned()))
}

fn to_repo_file(entry: Entry) -> Option<RepoFile> {
    (entry.kind == "file").then_some(match entry.lfs {
        Some(lfs) => RepoFile {
            path: entry.path,
            size: lfs.size,
            sha256: Some(lfs.oid),
        },
        None => RepoFile {
            path: entry.path,
            size: entry.size,
            sha256: None,
        },
    })
}

pub(crate) fn next_link(header: &str) -> Option<String> {
    header.split(',').find_map(|part| {
        let (address, params) = part.split_once(';')?;
        let is_next = params.split(';').any(|param| {
            let param = param.trim().replace(' ', "");
            param.eq_ignore_ascii_case("rel=\"next\"") || param.eq_ignore_ascii_case("rel=next")
        });
        let address = address.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| address.to_owned())
    })
}

#[cfg(test)]
#[path = "list-tests.rs"]
mod tests;
