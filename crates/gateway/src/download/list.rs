//! A repo's file list from Hugging Face (S-17.3), without downloading any
//! file.
//!
//! `GET <base>/api/models/<org>/<repo>/tree/main?recursive=true`, each path
//! part percent-encoded on its own; while an answer's `Link` header has a
//! part marked `rel="next"`, that address is fetched next. Only entries of
//! type `file` are kept: one with `lfs` gives its size and SHA-256 as
//! `lfs.size` and `lfs.oid`, any other its `size` and no checksum. The MVP
//! lists from Hugging Face only; ModelScope (S-17.1) is stage 2.
//!
//! Hugging Face's answers are outside input: each page is read up to
//! [`MAX_PAGE_BYTES`], and a list stops at [`MAX_ENTRIES`] entries or
//! `MAX_PAGES` pages, so a hostile answer can never fill the memory.

use crate::download::hub::Body;
use crate::download::hub::Hub;
use crate::download::hub::encode_part;
use crate::download::hub::read_at_most;
use reqwest::StatusCode;
use reqwest::header::HeaderMap;
use reqwest::header::LINK;
use serde::Deserialize;
/// The most pages one list follows, so a `Link` loop cannot run forever.
const MAX_PAGES: usize = 10_000;

/// The most bytes one page of the list may have.
pub(crate) const MAX_PAGE_BYTES: usize = 16 * 1024 * 1024;

/// The most entries one list may have, files and folders together.
pub(crate) const MAX_ENTRIES: usize = 100_000;

/// Why a file list could not be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ListError {
    /// Hugging Face answered with a status that is not success.
    Refused {
        /// Its status.
        status: StatusCode,
        /// Its `X-Error-Code`, when it sent one.
        error_code: Option<String>,
        /// Its `X-Error-Message`, when it sent one.
        error_message: Option<String>,
    },
    /// No usable answer, with S-17.3's text (`contacting Hugging Face:
    /// <reason>`).
    NoAnswer(String),
}

impl ListError {
    /// S-17.3's text for `repo`, a refusal ending with `advice`.
    pub(crate) fn text(&self, repo: &str, advice: Advice) -> String {
        match self {
            Self::Refused { status, .. } => status_text(repo, *status, advice),
            Self::NoAnswer(text) => text.clone(),
        }
    }
}

/// One file of a repo, as the file list gives it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct RepoFile {
    /// Its path in the repo, with `/`.
    pub(crate) path: String,
    /// Its size in bytes.
    pub(crate) size: u64,
    /// Its SHA-256 as listed, when listed.
    pub(crate) sha256: Option<String>,
}

/// One entry of the list as Hugging Face writes it.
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

/// An entry's `lfs` part.
#[derive(Debug, Deserialize)]
struct Lfs {
    oid: String,
    size: u64,
}

/// Which advice ends a refusal of access (S-17.3, S-18.4).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Advice {
    /// S-17.3's: save a token in Settings or set `HF_TOKEN`.
    #[default]
    Settings,
    /// S-18.4's, for a download made with a caller's own token (S-18.13):
    /// send one in the `X-Runvil-HF-Token` header.
    Header,
}

/// S-17.3's refusal text for `repo` answered `status`, ending with
/// `advice`.
pub(crate) fn refused(repo: &str, status: u16, advice: Advice) -> String {
    let advice = match advice {
        Advice::Settings => "save a Hugging Face token in Settings or set HF_TOKEN",
        Advice::Header => "send a Hugging Face access token in the X-Runvil-HF-Token header",
    };
    format!(
        "Hugging Face refused access to {repo} ({status}). If it is gated or private, accept its license on huggingface.co and {advice}."
    )
}

/// S-17.3's text for `repo` answered `status`: a refusal (ending with
/// `advice`), not found, or another status.
pub(crate) fn status_text(repo: &str, status: StatusCode, advice: Advice) -> String {
    match status.as_u16() {
        code @ (401 | 403) => refused(repo, code, advice),
        404 => format!("{repo} was not found on Hugging Face (404)"),
        code => format!("Hugging Face answered {code} for {repo}"),
    }
}

/// S-17.3's text when Hugging Face did not answer.
pub(crate) fn no_answer(reason: &str) -> String {
    format!("contacting Hugging Face: {reason}")
}

/// A header's value as text, when it is.
fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

/// The file list of the repo `org/repo`.
pub(crate) async fn list(hub: &Hub, org: &str, repo: &str) -> Result<Vec<RepoFile>, ListError> {
    let name = format!("{org}/{repo}");
    let mut url = format!(
        "{}/api/models/{}/{}/tree/main?recursive=true",
        hub.base(),
        encode_part(org),
        encode_part(repo)
    );
    let unreadable = |why: &str| {
        ListError::NoAnswer(no_answer(&format!(
            "the file list of {name} is not readable ({why})"
        )))
    };
    let mut files = Vec::new();
    let mut entries_seen = 0;
    for _ in 0..MAX_PAGES {
        let response = hub
            .get(&url, None)
            .await
            .map_err(|reason| ListError::NoAnswer(no_answer(&reason)))?;
        let status = response.status();
        if !status.is_success() {
            return Err(ListError::Refused {
                status,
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
            .map_err(|reason| ListError::NoAnswer(no_answer(&reason)))?;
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
        files.extend(entries.into_iter().filter_map(file));
        match next {
            Some(next) => url = next,
            None => return Ok(files),
        }
    }
    Err(ListError::NoAnswer(no_answer("the file list never ended")))
}

/// The entry as a file, when it is one.
fn file(entry: Entry) -> Option<RepoFile> {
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

/// The address of the `Link` header part marked `rel="next"`, if any.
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
