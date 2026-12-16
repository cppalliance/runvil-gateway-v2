//! Pinned `https` link fetching and pre-load SHA-256 file verification.
//!
//! Each pinned link gets an isolated destination folder
//! `<models>/.runvil-links/<16-hex-sha256>/<file-name>`, never follows symlinks
//! or junctions inside `.runvil-links`, serializes concurrent fetches of the
//! same target path, and restricts redirect hops to `https` in release builds
//! (or loopback stand-ins via `RUNVIL_GATEWAY_TEST_LINK_ORIGIN` in debug/test
//! builds).

use crate::error::HfError;
use crate::fetch::{self, Job, Origin, part_path};
use crate::hub::{Hub, Redirects};
use gateway_platform::{
    PathPolicy, atomic_save, hex_encode, is_loopback_url as on_loopback, sha256, sha256_file_unless,
};
use reqwest::Url;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// Test-only env var naming the loopback stand-in origin for pinned links.
pub(crate) const ORIGIN_VARIABLE: &str = "RUNVIL_GATEWAY_TEST_LINK_ORIGIN";

/// Subfolder inside `models_dir` storing downloaded pinned-link files.
pub(crate) const FOLDER: &str = ".runvil-links";

/// Fallback filename when a link's URL path has no safe plain filename.
pub(crate) const FALLBACK_NAME: &str = "model.gguf";

/// Validated fetch target and redirect policy (crate-private).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) url: String,
    pub(crate) redirects: Redirects,
}

/// Validated pinned `https` link paired with its SHA-256 digest. All fields are
/// private so URL/origin and redirect invariants cannot be bypassed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pinned {
    link: String,
    pin: String,
    address: Address,
}

impl Pinned {
    /// Validates `link` (`https` scheme required in all builds; resolved
    /// against `RUNVIL_GATEWAY_TEST_LINK_ORIGIN` in debug/test builds) and
    /// validates and trims `pin` as a 64-digit hexadecimal SHA-256 digest.
    ///
    /// # Errors
    /// Returns [`HfError::DownloadFailed`] if `link` is not `https`, `pin` is
    /// empty or not 64 hex digits, or no loopback stand-in is configured in
    /// debug/test mode.
    pub fn parse(link: &str, pin: &str) -> Result<Self, HfError> {
        let pin = validate_sha256_pin(pin)?;
        let resolved = fetch_address(link)?;
        Ok(Self {
            link: link.to_owned(),
            pin: pin.to_owned(),
            address: resolved,
        })
    }
}

fn validate_sha256_pin(pin: &str) -> Result<&str, HfError> {
    let trimmed = pin.trim();
    if trimmed.is_empty() {
        return Err(HfError::DownloadFailed {
            message: "an https source needs a sha256 pin".to_owned(),
        });
    }
    if trimmed.len() != 64 || !trimmed.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(HfError::DownloadFailed {
            message: format!("invalid sha256 pin \"{trimmed}\": expected 64 hexadecimal digits"),
        });
    }
    Ok(trimmed)
}

/// Whether `source` starts with `https://` or `http://` (case-insensitive).
#[must_use]
pub fn is_link(source: &str) -> bool {
    let starts = |start: &str| {
        source
            .get(..start.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(start))
    };
    starts("https://") || starts("http://")
}

fn no_stand_in() -> String {
    format!("test builds fetch a link only from the loopback address in {ORIGIN_VARIABLE}")
}

fn stand_in(origin: &Url) -> bool {
    on_loopback(origin)
        && origin.path() == "/"
        && origin.query().is_none()
        && origin.username().is_empty()
        && origin.password().is_none()
}

pub(crate) fn address(
    link: &str,
    origin: Option<&str>,
    test_build: bool,
) -> Result<Address, HfError> {
    let https = Url::parse(link).is_ok_and(|url| url.scheme() == "https");
    if !https {
        return Err(HfError::DownloadFailed {
            message: format!(
                "{link} is not an https link; only https links with a sha256 pin may be downloaded"
            ),
        });
    }
    if !test_build {
        return Ok(Address {
            url: link.to_owned(),
            redirects: Redirects::HttpsOnly,
        });
    }
    let origin = origin
        .and_then(|origin| Url::parse(origin.trim()).ok())
        .filter(stand_in)
        .ok_or_else(|| HfError::DownloadFailed {
            message: no_stand_in(),
        })?;
    let link_url = Url::parse(link).map_err(|error| HfError::DownloadFailed {
        message: format!("{link} is not an address ({error})"),
    })?;
    let base = origin.as_str().trim_end_matches('/');
    let url = match link_url.query() {
        Some(query) => format!("{base}{}?{query}", link_url.path()),
        None => format!("{base}{}", link_url.path()),
    };
    Ok(Address {
        url,
        redirects: Redirects::Loopback,
    })
}

pub(crate) fn fetch_address(link: &str) -> Result<Address, HfError> {
    #[cfg(any(test, debug_assertions))]
    let origin = std::env::var(ORIGIN_VARIABLE).ok();
    #[cfg(not(any(test, debug_assertions)))]
    let origin: Option<String> = None;
    address(link, origin.as_deref(), cfg!(any(test, debug_assertions)))
}

fn place_lock(target: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
        LazyLock::new(Mutex::default);
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(locks.entry(target.to_path_buf()).or_default())
}

fn matches_pin(file: &Path, pin: &str, cancelled: &dyn Fn() -> bool) -> Result<bool, HfError> {
    match sha256_file_unless(file, cancelled) {
        Ok(Some(found)) => Ok(found.eq_ignore_ascii_case(pin)),
        Ok(None) => Err(HfError::Cancelled),
        Err(error) => Err(HfError::DownloadFailed {
            message: format!("reading {}: {error}", file.display()),
        }),
    }
}

fn refused_place(target: &Path) -> HfError {
    HfError::DownloadFailed {
        message: PathPolicy::private_problem("the link's file", &target.to_string_lossy()),
    }
}

fn start_for_pin(target: &Path, pin: &str) -> Result<(), HfError> {
    let part = part_path(target);
    let pin_file = pin_path(target);
    let begun = std::fs::read_to_string(&pin_file).ok();
    let same = begun.is_some_and(|begun| begun.trim().eq_ignore_ascii_case(pin));
    if !same && std::fs::symlink_metadata(&part).is_ok() {
        std::fs::remove_file(&part).map_err(|error| HfError::DownloadFailed {
            message: format!("saving {}: {error}", part.display()),
        })?;
    }
    atomic_save(&pin_file, pin.as_bytes()).map_err(|error| HfError::DownloadFailed {
        message: format!("saving {}: {}", pin_file.display(), error.into_io()),
    })
}

/// Ensures the file for `pinned` exists in `models_dir` and matches its SHA-256
/// pin, fetching or resuming it through `hub` if absent or stale.
///
/// # Errors
/// Returns [`HfError::Cancelled`] if `cancelled()` returns `true` during local
/// hash checking, or [`HfError`] if fetching or verification fails.
pub async fn ensure(
    hub: &Hub,
    models_dir: &Path,
    pinned: &Pinned,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, HfError> {
    ensure_at(
        hub,
        models_dir,
        &pinned.link,
        &pinned.pin,
        &pinned.address,
        progress,
        cancelled,
    )
    .await
}

pub(crate) async fn ensure_at(
    hub: &Hub,
    models_dir: &Path,
    link: &str,
    pin: &str,
    address: &Address,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, HfError> {
    let target = place_of(models_dir, link);
    let shown = file_name(link);
    let lock = place_lock(&target);
    let _held = lock.lock().await;
    if !plain_place(models_dir, &target) {
        return Err(refused_place(&target));
    }
    if let Ok(meta) = std::fs::symlink_metadata(&target)
        && meta.is_file()
    {
        if matches_pin(&target, pin, cancelled)? {
            progress(meta.len(), meta.len());
            return Ok(target);
        }
        tracing::warn!(
            "{}: the copy no longer matches its sha256 pin; it is fetched again",
            target.display()
        );
    }
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(|error| HfError::DownloadFailed {
            message: format!("saving {}: {error}", folder.display()),
        })?;
    }
    // Made just now: judged again before anything is written there.
    if !plain_place(models_dir, &target) {
        return Err(refused_place(&target));
    }
    start_for_pin(&target, pin)?;
    let host = Url::parse(link)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    let job = Job {
        url: &address.url,
        target: &target,
        shown: &shown,
        size: None,
        sha256: Some(pin),
        origin: Origin::Link { host: &host },
        redirects: address.redirects,
    };
    let fetched = fetch::fetch_job(
        hub,
        job,
        &mut |have, size| {
            if let Some(size) = size {
                progress(have, size);
            }
        },
        &|| true,
    )
    .await;
    if std::fs::symlink_metadata(part_path(&target)).is_err() {
        let _ = std::fs::remove_file(pin_path(&target));
    }
    fetched.map(|()| target)
}

/// Verifies a local file `file` (configured as `shown`) against `pin` before
/// model load, enforcing network-path, device, and symlink safety first.
///
/// # Errors
/// Returns [`HfError::Cancelled`] if `cancelled()` fires between reads, or
/// [`HfError::DownloadFailed`] if the path is unsafe, unreadable, or fails its
/// SHA-256 pin.
pub fn check_path(
    file: &Path,
    shown: &str,
    pin: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), HfError> {
    let pin = validate_sha256_pin(pin)?;
    let fail = |message: String| HfError::DownloadFailed { message };
    if PathPolicy::is_network_path(shown) || PathPolicy::is_network_path(&file.to_string_lossy()) {
        return Err(fail(PathPolicy::network_path_problem(
            "source",
            Path::new(shown),
        )));
    }
    if PathPolicy::without_device(file) {
        return Err(fail(format!("source ({shown}): Path does not exist")));
    }
    if !PathPolicy::followable(file) {
        return Err(fail(PathPolicy::private_problem("source", shown)));
    }
    match sha256_file_unless(file, cancelled) {
        Ok(Some(found)) if found.eq_ignore_ascii_case(pin) => Ok(()),
        Ok(Some(_)) => Err(fail(format!("{shown} does not match its sha256 pin"))),
        Ok(None) => Err(HfError::Cancelled),
        Err(error) => Err(fail(format!("reading {shown}: {error}"))),
    }
}

fn is_device(stem: &str) -> bool {
    let upper = stem.to_uppercase();
    let numbered = ["COM", "LPT"].iter().any(|start| {
        upper.strip_prefix(start).is_some_and(|rest| {
            matches!(
                rest,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        })
    });
    numbered
        || matches!(
            upper.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
}

fn plain_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && !name.ends_with(['.', ' '])
        && !name
            .chars()
            .any(|c| c.is_control() || "<>:\"/\\|?*".contains(c))
        && !is_device(stem)
}

/// Derives a safe local filename for `link` (`model.gguf` if the URL path does
/// not end in a plain filename).
#[must_use]
pub fn file_name(link: &str) -> String {
    Url::parse(link)
        .ok()
        .and_then(|url| {
            url.path_segments()
                .and_then(|mut parts| parts.next_back().map(str::to_owned))
        })
        .and_then(|last| gateway_platform::percent_decode(&last))
        .filter(|name| plain_name(name))
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}

/// Dedicated per-link directory `<models_dir>/.runvil-links/<16-hex-sha256>`.
#[must_use]
pub fn link_folder(models_dir: &Path, link: &str) -> PathBuf {
    let digest = sha256(link.as_bytes());
    models_dir.join(FOLDER).join(hex_encode(&digest[..8]))
}

pub(crate) fn place_of(models_dir: &Path, link: &str) -> PathBuf {
    link_folder(models_dir, link).join(file_name(link))
}

/// Companion `<target>.part.pin` file recording the SHA-256 a partial download
/// was started for.
pub(crate) fn pin_path(target: &Path) -> PathBuf {
    let mut name = part_path(target).into_os_string();
    name.push(".pin");
    PathBuf::from(name)
}

fn not_a_link(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => !meta.file_type().is_symlink(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

pub(crate) fn plain_place(models_dir: &Path, target: &Path) -> bool {
    let Some(folder) = target.parent() else {
        return false;
    };
    PathPolicy::followable(models_dir)
        && [
            models_dir.join(FOLDER),
            folder.to_path_buf(),
            target.to_path_buf(),
            part_path(target),
            pin_path(target),
        ]
        .iter()
        .all(|path| not_a_link(path))
}

/// Existing regular file at `place_of(models_dir, link)` if its `.runvil-links`
/// ancestry contains no symlinks or junctions.
#[must_use]
pub fn own_copy(models_dir: &Path, link: &str) -> Option<PathBuf> {
    let target = place_of(models_dir, link);
    let there = plain_place(models_dir, &target)
        && std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file());
    there.then_some(target)
}

#[cfg(test)]
#[derive(Debug, Clone, Copy)]
pub(super) struct PinnedRef<'a> {
    pub(super) link: &'a str,
    pub(super) pin: &'a str,
}

#[cfg(test)]
#[path = "link-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "link-more-tests.rs"]
mod more_tests;
