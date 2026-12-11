//! Files named by an `https` link with a `sha256` pin (S-18.37), and files
//! on this computer checked against a pin before each load.
//!
//! A link's file goes into the models folder, one place per link
//! (`place`): `<models>/.runvil-links/<16 hex>/<the link's file name>`
//! (OVERNIGHT-DECISIONS.md 330), so two links whose files share a name
//! never collide and an unfinished file begun from another link is never
//! resumed. No link or junction inside that place is ever followed.
//!
//! On a load, one fetch of a place runs at a time (two entries may name one
//! link): a later one waits, then uses the checked copy. A copy already
//! there is used as long as it matches its pin; one that no longer does, or
//! none, is fetched over plain HTTP with the resume, retries and checks of
//! other downloads ([`super::fetch`], S-18.3 to S-18.5), its size taken from
//! the answer, never through Xet. An unfinished file is resumed only when it
//! was begun for the same pin (kept in `<file>.part.pin`); otherwise it
//! starts over. A file that fails its pin is never used, and only the
//! `.part` file the download wrote is deleted. An unload stops a check of
//! a copy or of a pinned file between two 1 MiB reads (S-18.2). The request
//! goes through [`Hub`], so the Hugging Face token is sent only to the
//! Hugging Face address (S-17.4), with its time limits (15 seconds to
//! connect, 60 for each read, S-18.1).
//!
//! Only `https` links are fetched (the settings refuse others, S-18.37, and
//! the fetch checks again), and in the real Gateway a redirect is followed
//! only to an `https` address. Test builds fetch a link only from the
//! loopback address in `RUNVIL_GATEWAY_TEST_LINK_ORIGIN` (R-49), keeping its
//! path, and follow redirects only on this computer, so a test never
//! reaches the internet; the real Gateway never reads that variable.

use crate::download::fetch;
use crate::download::fetch::Job;
use crate::download::fetch::Origin;
use crate::download::fetch::part_path;
use crate::download::fetch::sha256_unless;
use crate::download::hub::Hub;
use crate::download::hub::Redirects;
use crate::download::hub::on_loopback;
use crate::library::browse::without_device;
use crate::library::disk::followable;
use crate::llama::server::CANCELLED;
use crate::settings::is_network_path;
use crate::settings::network_path_problem;
use crate::settings::protected::private_problem;
use reqwest::Url;
use std::collections::HashMap;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::LazyLock;
use std::sync::Mutex;
use std::sync::PoisonError;
/// The test-only setting naming the stand-in for every link's host (R-49).
pub(crate) const ORIGIN_VARIABLE: &str = "RUNVIL_GATEWAY_TEST_LINK_ORIGIN";

/// Where a link is fetched from, and which redirects it follows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Address {
    /// The address asked.
    pub(crate) url: String,
    /// The redirects followed.
    pub(crate) redirects: Redirects,
}

/// A link and the pin its file is checked against.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Pinned<'a> {
    /// The `https` link.
    pub(crate) link: &'a str,
    /// Its `sha256`: 64 hexadecimal digits, any letter case.
    pub(crate) pin: &'a str,
}

/// Whether `source` is a link (`https://` or `http://`, any letter case)
/// rather than a file or a Hugging Face model.
pub(crate) fn is_link(source: &str) -> bool {
    let starts = |start: &str| {
        source
            .get(..start.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(start))
    };
    starts("https://") || starts("http://")
}

/// The refusal of a test build without a usable stand-in.
fn no_stand_in() -> String {
    format!("test builds fetch a link only from the loopback address in {ORIGIN_VARIABLE}")
}

/// Whether `origin` is an address on this computer with no path beyond
/// `/`, no query and no user.
fn stand_in(origin: &Url) -> bool {
    on_loopback(origin)
        && origin.path() == "/"
        && origin.query().is_none()
        && origin.username().is_empty()
        && origin.password().is_none()
}

/// Where `link` is fetched from. The real Gateway: the link itself, only
/// when it is `https`, following redirects only to `https`. A test build
/// (`test_build`): the stand-in `origin` with the link's path and query,
/// following redirects only on this computer, and nothing when `origin` is
/// not an address on this computer.
pub(crate) fn address(
    link: &str,
    origin: Option<&str>,
    test_build: bool,
) -> Result<Address, String> {
    if !test_build {
        let https = Url::parse(link).is_ok_and(|url| url.scheme() == "https");
        if !https {
            return Err(format!(
                "{link} is not an https link; only https links with a sha256 pin may be downloaded"
            ));
        }
        return Ok(Address {
            url: link.to_owned(),
            redirects: Redirects::HttpsOnly,
        });
    }
    let origin = origin
        .and_then(|origin| Url::parse(origin.trim()).ok())
        .filter(stand_in)
        .ok_or_else(no_stand_in)?;
    let link = Url::parse(link).map_err(|error| format!("{link} is not an address ({error})"))?;
    let base = origin.as_str().trim_end_matches('/');
    let url = match link.query() {
        Some(query) => format!("{base}{}?{query}", link.path()),
        None => format!("{base}{}", link.path()),
    };
    Ok(Address {
        url,
        redirects: Redirects::Loopback,
    })
}

/// Where this build fetches `link` from ([`address`]); only a test build
/// reads [`ORIGIN_VARIABLE`].
pub(crate) fn fetch_address(link: &str) -> Result<Address, String> {
    #[cfg(debug_assertions)]
    let origin = std::env::var(ORIGIN_VARIABLE).ok();
    #[cfg(not(debug_assertions))]
    let origin: Option<String> = None;
    address(link, origin.as_deref(), cfg!(debug_assertions))
}

/// The lock of the place `target`: one fetch of it at a time.
fn place_lock(target: &Path) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: LazyLock<Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>> =
        LazyLock::new(Mutex::default);
    let mut locks = LOCKS.lock().unwrap_or_else(PoisonError::into_inner);
    Arc::clone(locks.entry(target.to_path_buf()).or_default())
}

/// Whether the file at `file` matches `pin`, asking `cancelled` between
/// reads: [`CANCELLED`] as soon as it says yes.
fn matches(file: &Path, pin: &str, cancelled: &dyn Fn() -> bool) -> Result<bool, String> {
    match sha256_unless(file, cancelled) {
        Ok(Some(found)) => Ok(found.eq_ignore_ascii_case(pin)),
        Ok(None) => Err(CANCELLED.to_owned()),
        Err(error) => Err(format!("reading {}: {error}", file.display())),
    }
}

/// The refusal of a place that may not be used.
fn refused_place(target: &Path) -> String {
    private_problem("the link's file", &target.to_string_lossy())
}

/// Removes an unfinished file of `target` begun for a pin other than `pin`
/// (or for an unknown one), then records `pin` for the download about to
/// run.
fn start_for_pin(target: &Path, pin: &str) -> Result<(), String> {
    let part = part_path(target);
    let begun = std::fs::read_to_string(pin_path(target)).ok();
    let same = begun.is_some_and(|begun| begun.trim().eq_ignore_ascii_case(pin));
    if !same && std::fs::symlink_metadata(&part).is_ok() {
        std::fs::remove_file(&part)
            .map_err(|error| format!("saving {}: {error}", part.display()))?;
    }
    std::fs::write(pin_path(target), pin)
        .map_err(|error| format!("saving {}: {error}", pin_path(target).display()))
}

/// Makes sure the file of `pinned` is in `models_dir`, fetched from
/// `address` through `hub` when no copy matches its pin, telling `progress`
/// the bytes on the computer and the size once known; `cancelled` says
/// whether an unload cancelled the load. The file's path.
pub(crate) async fn ensure(
    hub: &Hub,
    models_dir: &Path,
    pinned: Pinned<'_>,
    address: &Address,
    progress: &mut dyn FnMut(u64, u64),
    cancelled: &dyn Fn() -> bool,
) -> Result<PathBuf, String> {
    let target = place_of(models_dir, pinned.link);
    let shown = file_name(pinned.link);
    let lock = place_lock(&target);
    let _held = lock.lock().await;
    if !self::plain_place(models_dir, &target) {
        return Err(refused_place(&target));
    }
    if let Ok(meta) = std::fs::symlink_metadata(&target)
        && meta.is_file()
    {
        if matches(&target, pinned.pin, cancelled)? {
            progress(meta.len(), meta.len());
            return Ok(target);
        }
        tracing::warn!(
            "{}: the copy no longer matches its sha256 pin; it is fetched again",
            target.display()
        );
    }
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder)
            .map_err(|error| format!("saving {}: {error}", folder.display()))?;
    }
    // Made just now: judged again before anything is written there.
    if !self::plain_place(models_dir, &target) {
        return Err(refused_place(&target));
    }
    start_for_pin(&target, pinned.pin)?;
    let host = Url::parse(pinned.link)
        .ok()
        .and_then(|url| url.host_str().map(str::to_owned))
        .unwrap_or_default();
    let job = Job {
        url: &address.url,
        target: &target,
        shown: &shown,
        size: None,
        sha256: Some(pinned.pin),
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
    // Placed, or discarded by its check: the pin goes with the `.part` file.
    if std::fs::symlink_metadata(part_path(&target)).is_err() {
        let _ = std::fs::remove_file(pin_path(&target));
    }
    fetched.map(|()| target)
}

/// Checks the file `file`, written `shown` in the settings, against `pin`
/// before a load (S-18.37), asking `cancelled` between reads ([`CANCELLED`]
/// as soon as it says yes). A path on another computer or a device, a
/// drive letter with no device now, or a link on the way that may not be
/// followed is refused before anything is opened.
pub(crate) fn check_path(
    file: &Path,
    shown: &str,
    pin: &str,
    cancelled: &dyn Fn() -> bool,
) -> Result<(), String> {
    if is_network_path(shown) || is_network_path(&file.to_string_lossy()) {
        return Err(network_path_problem("source", Path::new(shown)));
    }
    if without_device(file) {
        return Err(format!("source ({shown}): Path does not exist"));
    }
    if !followable(file) {
        return Err(private_problem("source", shown));
    }
    match sha256_unless(file, cancelled) {
        Ok(Some(found)) if found.eq_ignore_ascii_case(pin) => Ok(()),
        Ok(Some(_)) => Err(format!("{shown} does not match its sha256 pin")),
        Ok(None) => Err(CANCELLED.to_owned()),
        Err(error) => Err(format!("reading {shown}: {error}")),
    }
}

/// The folder inside the models folder that holds the links' files.
pub(crate) const FOLDER: &str = ".runvil-links";

/// A link's file name when its own is not a plain file name.
pub(crate) const FALLBACK_NAME: &str = "model.gguf";

/// `text` with each `%XX` turned into its byte; `None` when that is not
/// UTF-8.
fn percent_decoded(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let hex = bytes
            .get(at + 1..at + 3)
            .and_then(|pair| std::str::from_utf8(pair).ok())
            .and_then(|pair| u8::from_str_radix(pair, 16).ok());
        if let (b'%', Some(decoded)) = (byte, hex) {
            out.push(decoded);
            at += 3;
        } else {
            out.push(byte);
            at += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// Whether `stem` (a name before its first `.`, spaces after it removed) is
/// a Windows device name, any letter case: `CON`, `PRN`, `AUX`, `NUL`,
/// `CONIN$`, `CONOUT$`, and `COM` or `LPT` with a digit 1 to 9 or a
/// superscript ¹, ² or ³.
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

/// Whether `name` is a plain file name on every system: not empty, at most
/// 200 bytes, no separator, `:`, wildcard, quote or control character, not
/// starting with `.` (so never `..` or one of the Gateway's own `.runvil-`
/// files), not ending with `.` or a space, and not a Windows device name.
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

/// The name of `link`'s file: its last path part, percent-decoded, when
/// that is a plain file name; else [`FALLBACK_NAME`].
pub(crate) fn file_name(link: &str) -> String {
    Url::parse(link)
        .ok()
        .and_then(|url| {
            url.path_segments()
                .and_then(|mut parts| parts.next_back().map(str::to_owned))
        })
        .and_then(|last| percent_decoded(&last))
        .filter(|name| plain_name(name))
        .unwrap_or_else(|| FALLBACK_NAME.to_owned())
}

/// The folder of `link`'s file in `models_dir`: [`FOLDER`], then the first
/// 16 hex digits of the link's SHA-256.
pub(crate) fn link_folder(models_dir: &Path, link: &str) -> PathBuf {
    let digest = crate::log::digest::sha256(link.as_bytes());
    models_dir
        .join(FOLDER)
        .join(crate::log::digest::hex_encode(&digest[..8]))
}

/// Where `link`'s file goes in `models_dir`: its [`link_folder`], then
/// [`file_name`].
pub(crate) fn place_of(models_dir: &Path, link: &str) -> PathBuf {
    link_folder(models_dir, link).join(file_name(link))
}

/// `<target>.part.pin`: the pin the unfinished file beside it was begun
/// for.
pub(crate) fn pin_path(target: &Path) -> PathBuf {
    let mut name = part_path(target).into_os_string();
    name.push(".pin");
    PathBuf::from(name)
}

/// Whether `path` is not a link or junction: nothing there counts; any
/// other answer than "not found" refuses.
fn not_a_link(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => !meta.file_type().is_symlink(),
        Err(error) => error.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Whether the place of the file `target` in `models_dir` may be used: the
/// models folder's own links may be followed (S-2.18, S-2.19), and no part
/// from `.runvil-links` down to the file and its companions is a link or
/// junction.
pub(crate) fn plain_place(models_dir: &Path, target: &Path) -> bool {
    let Some(folder) = target.parent() else {
        return false;
    };
    followable(models_dir)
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

/// `link`'s file in `models_dir`, when it is there in a plain place
/// ([`plain_place`]).
pub(crate) fn own_copy(models_dir: &Path, link: &str) -> Option<PathBuf> {
    let target = place_of(models_dir, link);
    let there = plain_place(models_dir, &target)
        && std::fs::symlink_metadata(&target).is_ok_and(|meta| meta.is_file());
    there.then_some(target)
}

#[cfg(test)]
#[path = "link-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "link-more-tests.rs"]
mod more_tests;
