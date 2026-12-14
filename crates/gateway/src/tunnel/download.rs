//! Downloading `cloudflared` (S-3.21, milestone 18.6): the first time the
//! public address is turned on, the latest of Cloudflare's official
//! releases (github.com/cloudflare/cloudflared) gives its file for this
//! computer, which is checked against the SHA-256 Cloudflare publishes for
//! it in the release's notes (a "SHA256 Checksums" list of `<file name>:
//! <checksum>` lines; decision 617: the release page was read for the file
//! names and that list) before it is kept (REQUIREMENTS R-52's rule for
//! every download). It goes into a `download` folder inside the
//! Gateway's own `cloudflared` folder and only once it matches is it moved
//! to its place there; any failure leaves no program behind. The client
//! and its limits are llama.cpp's (connect 30 s, 60 s of silence), the
//! address GitHub's API, or `RUNVIL_GITHUB_API_URL` for tests; test builds
//! never download from off this computer (R-42).

use gateway_platform::{
    DEFAULT_GITHUB_API, GitHubAsset, atomic_save, causes, download_github_asset,
    github_redirect_policy, is_loopback_url, outside_client, sha256_file, trusted_github_file_url,
    user_agent,
};
use reqwest::Client;
use reqwest::header::{ACCEPT, USER_AGENT};
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Once;
use std::time::Duration;

/// Cloudflare's official repository for `cloudflared`.
pub(crate) const REPO: &str = "cloudflare/cloudflared";

/// How long making a connection may take (as for llama.cpp's download).
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// How long GitHub may stay silent in the middle of an answer (as for
/// llama.cpp's download).
const READ_TIMEOUT: Duration = Duration::from_secs(60);

static WARNED_TUNNEL_API: Once = Once::new();

/// The program's name in the Gateway's `cloudflared` folder.
pub(crate) fn program_name() -> String {
    format!("cloudflared{}", std::env::consts::EXE_SUFFIX)
}

/// The release, as far as the download reads it.
#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

/// The release file for an operating system and processor, as Rust names
/// them (`std::env::consts`); `None` where there is none the Gateway can
/// run as it is (macOS's come packed in `.tgz` files).
pub(crate) fn asset_name(os: &str, arch: &str) -> Option<&'static str> {
    match (os, arch) {
        ("windows", "x86_64" | "aarch64") => Some("cloudflared-windows-amd64.exe"),
        ("windows", "x86") => Some("cloudflared-windows-386.exe"),
        ("linux", "x86_64") => Some("cloudflared-linux-amd64"),
        ("linux", "aarch64") => Some("cloudflared-linux-arm64"),
        _ => None,
    }
}

/// The SHA-256 the release notes `body` publish for the file `name`, in
/// lower case: a line `<name>: <64 hex digits>`, list marks and spaces
/// around it allowed.
pub(crate) fn published_sha256(body: &str, name: &str) -> Option<String> {
    body.lines().find_map(|line| {
        let line = line.trim().trim_start_matches(['-', '*']).trim();
        let (file, sum) = line.split_once(':')?;
        let sum = sum.trim();
        (file.trim().trim_matches('`') == name
            && sum.len() == 64
            && sum.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| sum.to_ascii_lowercase())
    })
}

/// The GitHub API address to use, given `RUNVIL_GITHUB_API_URL` as
/// `given`. Test builds (`test_build`) use only an address on this
/// computer and never download otherwise (R-42); other builds use GitHub
/// itself unless `given` is on this computer (a stand-in), and any other
/// address given is not used.
pub(crate) fn chosen_api(given: Option<&str>, test_build: bool) -> Result<String, String> {
    let given = given
        .map(str::trim)
        .filter(|given| !given.is_empty())
        .map(|given| given.trim_end_matches('/'));
    let local =
        given.filter(|given| reqwest::Url::parse(given).is_ok_and(|url| is_loopback_url(&url)));
    match (local, test_build) {
        (Some(local), _) => Ok(local.to_owned()),
        (None, true) => Err(format!(
            "test builds never download cloudflared from {}",
            given.unwrap_or(DEFAULT_GITHUB_API)
        )),
        (None, false) => {
            if let Some(given) = given {
                WARNED_TUNNEL_API.call_once(|| {
                    tracing::warn!(
                        "RUNVIL_GITHUB_API_URL ({given}) is not used for cloudflared: only an address on this computer is"
                    );
                });
            }
            Ok(DEFAULT_GITHUB_API.to_owned())
        }
    }
}

/// Whether the release file may be fetched from `url`, or a redirect
/// followed to it: https on GitHub's own hosts at the default port, or,
/// when the API is a stand-in on this computer (`local_api`), an address
/// on this computer.
pub(crate) fn trusted_file_address(url: &str, local_api: bool) -> bool {
    trusted_github_file_url(url, local_api)
}

/// The client for the download: llama.cpp's limits, and redirects followed
/// only to trusted GitHub addresses, at most 5.
fn client(local_api: bool) -> Result<Client, String> {
    outside_client()
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(READ_TIMEOUT)
        .redirect(github_redirect_policy(local_api))
        .build()
        .map_err(|error| format!("cannot set up the HTTP client ({error})"))
}

/// The record beside the program: the SHA-256 it was checked against.
pub(crate) fn record_name() -> String {
    format!("{}.sha256", program_name())
}

/// The program in `folder`, checked against its record before each start;
/// missing, without its record or not matching it, it and its record are
/// removed and it is downloaded again ([`fetch()`]).
pub(crate) async fn ensure(api: Option<&str>, folder: &Path) -> Result<PathBuf, String> {
    let program = folder.join(program_name());
    let record = folder.join(record_name());
    if program.is_file() {
        let recorded = std::fs::read_to_string(&record).ok();
        let actual = sha256_file(&program).ok();
        if let (Some(recorded), Some(actual)) = (&recorded, &actual)
            && recorded.trim().eq_ignore_ascii_case(actual)
        {
            return Ok(program);
        }
        tracing::warn!(
            "{} does not match its record; it is removed and downloaded again",
            program.display()
        );
    }
    let _ = std::fs::remove_file(&program);
    let _ = std::fs::remove_file(&record);
    tracing::info!("downloading cloudflared for the public address");
    fetch(api, folder).await
}

/// Downloads `cloudflared` from GitHub's API at `api` (as [`chosen_api`]
/// says) into `folder` as [`program_name`], checked, with its record
/// ([`record_name`]); its path, or why not. Whatever fails, no program and
/// no download folder are left.
pub(crate) async fn fetch(api: Option<&str>, folder: &Path) -> Result<PathBuf, String> {
    let name = asset_name(std::env::consts::OS, std::env::consts::ARCH).ok_or_else(|| {
        "Cloudflare publishes no cloudflared the Gateway can run on this computer".to_owned()
    })?;
    let api = chosen_api(api, cfg!(debug_assertions))?;
    let local_api = api != DEFAULT_GITHUB_API;
    let client = client(local_api)?;
    let release = latest(&client, &api).await?;
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == name)
        .ok_or_else(|| format!("Cloudflare's release {} has no {name}", release.tag_name))?;
    if !trusted_file_address(&asset.browser_download_url, local_api) {
        return Err(format!(
            "Cloudflare's release {} lists {name} at {}, which is not one of GitHub's addresses",
            release.tag_name, asset.browser_download_url
        ));
    }
    let sha256 =
        published_sha256(release.body.as_deref().unwrap_or_default(), name).ok_or_else(|| {
            format!(
                "Cloudflare's release {} publishes no checksum for {name}",
                release.tag_name
            )
        })?;
    let staging = folder.join("download");
    let result = download_github_asset(
        &client,
        &release.tag_name,
        asset,
        &sha256,
        &staging,
        &mut |_, _| {},
    )
    .await
    .map_err(|error| error.to_string());
    let program = folder.join(program_name());
    let record = folder.join(record_name());
    let placed = result
        .and_then(|file| place(&file, &program))
        .and_then(|program| {
            atomic_save(&record, format!("{sha256}\n").as_bytes())
                .map(|()| program)
                .map_err(|error| format!("cannot write cloudflared's record ({error})"))
        });
    let _ = std::fs::remove_dir_all(&staging);
    if placed.is_err() {
        let _ = std::fs::remove_file(&program);
        let _ = std::fs::remove_file(&record);
    }
    placed
}

/// The latest release (GitHub's `releases/latest`).
async fn latest(client: &Client, api: &str) -> Result<Release, String> {
    let url = format!("{api}/repos/{REPO}/releases/latest");
    let failed = |reason: String| format!("cannot read Cloudflare's latest release ({reason})");
    let response = client
        .get(&url)
        .header(USER_AGENT, user_agent())
        .header(ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| failed(causes(&error)))?;
    let status = response.status();
    if !status.is_success() {
        return Err(failed(format!("GitHub answered {status}")));
    }
    let body = response
        .bytes()
        .await
        .map_err(|error| failed(causes(&error)))?;
    serde_json::from_slice(&body).map_err(|error| failed(error.to_string()))
}

/// Moves the checked `file` to `to`, runnable.
fn place(file: &Path, to: &Path) -> Result<PathBuf, String> {
    let failed =
        |error: std::io::Error| format!("cannot put cloudflared in {} ({error})", to.display());
    std::fs::rename(file, to).map_err(failed)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(to, std::fs::Permissions::from_mode(0o755)).map_err(failed)?;
    }
    Ok(to.to_path_buf())
}

#[cfg(test)]
#[path = "download-tests.rs"]
mod tests;
