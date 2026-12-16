//! The fake Hugging Face (`fake-hf`), reached by the Gateway through
//! `[hf] base_url`.
//!
//! Started by a test with `--root <folder> [--port <port>]`. It serves the
//! files under `<folder>/repos/<org>/<repo>/` (made by the test, for example
//! with [`add_file`]) at:
//!
//! - `GET /api/models/<org>/<repo>/tree/main[/<folder>]?recursive=true`: the
//!   file list, as Hugging Face gives it: `{"type", "oid", "size", "path"}`
//!   for each file and folder, with `"lfs": {"oid": <sha256>, "size",
//!   "pointerSize"}` on files, so each file's size and SHA-256 are listed.
//!   With `page_size` set, it is split into pages joined by a `Link` header
//!   part marked `rel="next"`.
//! - `GET` and `HEAD /<org>/<repo>/resolve/main/<path>`: the file, with
//!   `Content-Length`, `Accept-Ranges: bytes`, `ETag`, `X-Linked-Size`,
//!   `X-Linked-Etag` and `X-Repo-Commit`, and no `X-Xet-Hash` (so the
//!   Gateway uses plain HTTP, S-18.9). `Range: bytes=<n>-` gets 206 with
//!   `Content-Range`.
//! - `GET` and `HEAD /<org>/<repo>/releases/download/<tag>/<name>`: the
//!   repo's file `releases/download/<tag>/<name>`, served as above (a
//!   release file, such as the speech runtime's zip, S-23.4).
//! - `GET /api/models?search=&filter=&sort=&direction=&limit=&full=&pipeline_tag=`:
//!   the search: every repo whose `<org>/<repo>` holds `search`
//!   (letter case ignored), with the tag `gguf` for `filter=gguf` and the
//!   pipeline tag asked for, sorted by `downloads`, `trendingScore` or
//!   `lastModified` (largest first) and cut at `limit`; each result is
//!   `{"_id", "id", "modelId", "author", "likes", "downloads",
//!   "trendingScore", "lastModified", "createdAt", "private", "gated",
//!   "pipeline_tag", "library_name", "tags"}`, plus `siblings` (each
//!   `{"rfilename"}`) with `full=true`.
//! - `GET /api/models/<org>/<repo>[?blobs=true]`: the model page:
//!   the same fields with `sha`, `disabled`, `usedStorage` and `siblings`;
//!   with `blobs=true` each sibling also has `blobId`, `size` and, unless
//!   listed without a checksum, `lfs` (`{"sha256", "size",
//!   "pointerSize"}`); held while [`HfConfig::page_wait_for`] says so.
//! - `GET /<org>/<repo>/raw/main/<path>`: the file as text (the model
//!   card, S-17.14, is `README.md`): 200 with `text/plain; charset=utf-8`,
//!   or 404 with `X-Error-Code: EntryNotFound` when the repo has no such
//!   file. Cards are public, so gated repos answer too.
//! - `GET /api/avatars/<owner>`: 404, so the page falls back to its own
//!   mark.
//! - `GET /api/whoami-v2`: the token check: 200 with
//!   `{"type": "user", "name": "fake-user"}` for `Authorization: Bearer
//!   <token>` naming one of [`HfConfig::tokens`], else 401 with
//!   `{"error": "Invalid credentials in Authorization header"}`; held while
//!   [`HfConfig::whoami_wait_for`] says so.
//! - Any request to Hugging Face itself naming one of
//!   [`HfConfig::refused_tokens`] in `Authorization`: 401, `Invalid
//!   credentials in Authorization header` (an expired or revoked token).
//!
//! The search and model pages take each repo's details from
//! [`HfConfig::models`]; a repo with a `.gguf` file has the tag `gguf`.
//!
//! A missing repo is 401 with `X-Error-Code: RepoNotFound`, as Hugging Face
//! answers a missing or private repo, a missing
//! file 404 with `EntryNotFound`, another revision than `main` 404 with
//! `RevisionNotFound`. With `redirect_downloads`, downloads answer 302 (with
//! the same file headers) to a file host on a second port of `127.0.0.1`,
//! which serves `/files/<org>/<repo>/<path>` with the same ranges, drops and
//! pacing, as Hugging Face sends large files to its file servers. The settings file `<folder>/fake-hf.json`
//! ([`HfConfig`]), read at every request so a test may change it at any
//! time, chooses the behaviours: a wrong listed checksum, files without a
//! listed checksum, a connection dropped part-way (to test resuming), a range
//! ignored, a slow transfer, gated repos (401 without the right token, 403
//! with another), and [`Rule`]s for any other status. Every request is
//! recorded in `<folder>/requests.jsonl` before it is answered.

mod pages;
mod server;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use serde::{Deserialize, Serialize};

use crate::FakeError;
use crate::rule::Rule;

/// The settings file's name, in the root folder.
pub const CONFIG_FILE: &str = "fake-hf.json";
/// The folder of repos, in the root folder.
pub const REPOS_DIR: &str = "repos";
/// The commit every answer names in `X-Repo-Commit`.
pub const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The fake Hugging Face's settings. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct HfConfig {
    /// List at most this many entries per page of a file list.
    pub page_size: Option<usize>,
    /// Send every file at about this many bytes a second.
    pub bytes_per_second: Option<u64>,
    /// Settings for single files, by `<org>/<repo>/<path>`.
    pub files: BTreeMap<String, FileOptions>,
    /// Gated repos, by `<org>/<repo>`, with the token that may read them:
    /// without `Authorization: Bearer <token>` they answer 401, with another
    /// token 403, both with `X-Error-Code: GatedRepo`.
    pub gated: BTreeMap<String, String>,
    /// Chosen answers, checked before anything else, in order.
    pub rules: Vec<Rule>,
    /// Answer downloads (`resolve`) with a 302 to a second address, a file
    /// host on another port of `127.0.0.1`, as Hugging Face sends large files
    /// to its file servers; the file host serves the bytes with the same
    /// ranges, drops and pacing.
    pub redirect_downloads: bool,
    /// Answer a missing repo with 404 instead of Hugging Face's own 401
    /// (both with `X-Error-Code: RepoNotFound`).
    pub missing_repo_404: bool,
    /// The search results' and model pages' details, by `<org>/<repo>`.
    pub models: BTreeMap<String, ModelDetails>,
    /// The tokens `GET /api/whoami-v2` accepts: 200 with
    /// `Authorization: Bearer <token>` for one of them, else 401.
    pub tokens: Vec<String>,
    /// Tokens Hugging Face no longer accepts (expired or revoked): every
    /// request to Hugging Face itself with `Authorization: Bearer <token>`
    /// naming one is answered 401 with `X-Error-Message: Invalid credentials
    /// in Authorization header`, as Hugging Face answers them.
    pub refused_tokens: Vec<String>,
    /// Hold each `GET /api/whoami-v2` until a file of this name exists in
    /// the fake's folder, so a test decides when the check answers; at most
    /// a minute, then it goes on anyway.
    pub whoami_wait_for: Option<String>,
    /// Hold each model page (`GET /api/models/<org>/<repo>`) until a file
    /// of this name exists in the fake's folder, so a test decides when it
    /// answers (a slow Hugging Face, S-9.18); at most a minute, then it goes
    /// on anyway.
    pub page_wait_for: Option<String>,
}

/// A repo's details on the search and model pages. Every field may be left
/// out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ModelDetails {
    /// `downloads`.
    pub downloads: u64,
    /// `likes`.
    pub likes: u64,
    /// `trendingScore`.
    pub trending_score: i64,
    /// `lastModified` and `createdAt`; `2026-01-01T00:00:00.000Z` when
    /// left out.
    pub last_modified: Option<String>,
    /// `pipeline_tag`, null when left out.
    pub pipeline_tag: Option<String>,
    /// `tags`, beside `gguf`.
    pub tags: Vec<String>,
    /// `gated`: `"auto"` or `"manual"`; when left out, `"manual"` for a
    /// repo in [`HfConfig::gated`], else `false`.
    pub gated: Option<String>,
    /// `private`.
    pub private: bool,
}

/// Settings for one file. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileOptions {
    /// List this SHA-256 instead of the file's own (a wrong checksum).
    pub sha256: Option<String>,
    /// List the file without `lfs`, so with no checksum.
    pub no_lfs: bool,
    /// Break the connection after sending this many bytes of the file.
    pub drop_after: Option<u64>,
    /// Break it only in the first this many downloads; in every one when
    /// left out.
    pub drop_times: Option<u32>,
    /// Answer 200 with the whole file even when a range is asked for.
    pub ignore_range: bool,
    /// Send this file at about this many bytes a second.
    pub bytes_per_second: Option<u64>,
    /// Hold each `GET` of this file (on Hugging Face itself) until a file
    /// of this name exists in the fake's folder, so a test decides when the
    /// download goes on; at most a minute, then it goes on anyway.
    pub wait_for: Option<String>,
}

/// The program's entry point; `args` is its command line without its name.
pub fn main(args: impl Iterator<Item = OsString>) -> ExitCode {
    crate::http::run_web("fake-hf", args, server::app)
}

/// Writes `bytes` as the file `path` (with `/` separators) of the repo
/// `org/repo` under `root`, and returns where.
///
/// # Errors
///
/// When it cannot be written.
pub fn add_file(root: &Path, repo: &str, path: &str, bytes: &[u8]) -> Result<PathBuf, FakeError> {
    let target = path
        .split('/')
        .fold(root.join(REPOS_DIR).join(repo), |folder, part| {
            folder.join(part)
        });
    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|source| FakeError::Io {
            action: "make",
            path: parent.to_path_buf(),
            source,
        })?;
    }
    std::fs::write(&target, bytes).map_err(|source| FakeError::Io {
        action: "write",
        path: target.clone(),
        source,
    })?;
    Ok(target)
}

/// Writes the settings file in `root`.
///
/// # Errors
///
/// When it cannot be written.
pub fn write_config(root: &Path, config: &HfConfig) -> Result<(), FakeError> {
    crate::write_json(&root.join(CONFIG_FILE), config)
}
