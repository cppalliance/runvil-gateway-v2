//! Downloading a build file and checking it against GitHub's checksum
//! (S-13.11, S-13.12).
//!
//! The file goes into the download folder, emptied first, with progress.
//! Its SHA-256 is worked out while it arrives and compared, in lower case,
//! with the one GitHub publishes. A file whose checksum differs is
//! downloaded once more; still different, it is refused and the download
//! folder removed. The download never carries the GitHub token.

use crate::llama::github::Asset;
use crate::llama::github::chain;
use crate::llama::github::user_agent;
use reqwest::Client;
use reqwest::RequestBuilder;
use reqwest::StatusCode;
use reqwest::header::USER_AGENT;
use sha2::Digest as _;
use sha2::Sha256;
use std::fs;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
/// One build file to download.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted<'a> {
    /// The release it belongs to.
    pub(crate) tag: &'a str,
    /// The file, as the release lists it.
    pub(crate) asset: &'a Asset,
    /// Its published SHA-256, lower case.
    pub(crate) sha256: &'a str,
}

/// Downloads `wanted` into `folder` (emptied first) and checks it, trying
/// once more when the checksum differs. `progress` hears the bytes so far
/// and the size expected, never fewer than before: a second download holds
/// at the first one's highest until it passes it (OVERNIGHT-DECISIONS.md
/// 185). Returns the file.
pub(crate) async fn download(
    client: &Client,
    wanted: Wanted<'_>,
    folder: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<PathBuf, String> {
    let file = folder.join(&wanted.asset.name);
    let mut actual = String::new();
    let mut highest = 0u64;
    let mut forward = |done: u64, total: u64| {
        highest = highest.max(done);
        progress(highest, total);
    };
    for _ in 0..2 {
        empty(folder)?;
        actual = fetch_once(client, wanted, &file, &mut forward).await?;
        if actual == wanted.sha256 {
            return Ok(file);
        }
        tracing::warn!(
            "{} checksum mismatch: expected={} actual={actual}",
            wanted.asset.name,
            wanted.sha256
        );
    }
    let _ = fs::remove_dir_all(folder);
    Err(format!(
        "{} checksum mismatch after retry: expected={} actual={actual}",
        wanted.asset.name, wanted.sha256
    ))
}

/// Makes `folder` exist and be empty.
pub(crate) fn empty(folder: &Path) -> Result<(), String> {
    if folder.exists() {
        fs::remove_dir_all(folder)
            .map_err(|error| format!("cannot empty {} ({error})", folder.display()))?;
    }
    fs::create_dir_all(folder)
        .map_err(|error| format!("cannot make {} ({error})", folder.display()))
}

/// The request for `asset`'s file, from its own address: never with the
/// GitHub token (S-13.8).
pub(crate) fn download_request(client: &Client, asset: &Asset) -> RequestBuilder {
    client
        .get(&asset.browser_download_url)
        .header(USER_AGENT, user_agent())
}

/// One download of `wanted` into `file`; its SHA-256 in lower-case hex.
async fn fetch_once(
    client: &Client,
    wanted: Wanted<'_>,
    file: &Path,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<String, String> {
    let name = &wanted.asset.name;
    let failed = |reason: String| format!("downloading {name} failed ({reason})");
    let mut response = download_request(client, wanted.asset)
        .send()
        .await
        .map_err(|error| failed(chain(&error)))?;
    match response.status() {
        StatusCode::OK => {}
        StatusCode::NOT_FOUND | StatusCode::GONE => {
            return Err(format!(
                "release {} lists {name} but doesn't have it",
                wanted.tag
            ));
        }
        status => return Err(failed(format!("the server answered {status}"))),
    }
    // GitHub lists the size; more bytes than that are refused, so a
    // runaway download cannot fill the disk.
    let total = wanted.asset.size;
    let mut out = File::create(file).map_err(|error| failed(error.to_string()))?;
    let mut hasher = Sha256::new();
    let mut received = 0u64;
    progress(0, total);
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| failed(chain(&error)))?
    {
        received += chunk.len() as u64;
        if received > total {
            return Err(failed(format!(
                "the file is longer than the {total} bytes GitHub lists"
            )));
        }
        hasher.update(&chunk);
        out.write_all(&chunk)
            .map_err(|error| failed(error.to_string()))?;
        progress(received, total);
    }
    out.sync_all().map_err(|error| failed(error.to_string()))?;
    Ok(crate::log::digest::hex_encode(&hasher.finalize()))
}

#[cfg(test)]
#[path = "fetch-tests.rs"]
mod tests;
