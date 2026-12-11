//! Fetching one file over plain HTTP (S-18.3), resuming and retrying it
//! (S-18.4), and checking it (S-18.5): a Hugging Face file ([`fetch`]) or
//! the file of a pinned link ([`fetch_job`], S-18.37).
//!
//! The data goes to `<target>.part`. An existing `.part` file's length is
//! where the download picks up (`Range: bytes=<length>-`); one longer than
//! the known size is deleted first, and an answer 200 (the range ignored)
//! empties it. A 206 whose `Content-Range` does not start at that length,
//! or names another total, is not used: the `.part` file is deleted and the
//! try counts as failed, so the next one starts over. An empty file is
//! made without fetching anything. A link's size comes from the answer: a
//! 206's `Content-Range` total, else a 200's `Content-Length`; an answer
//! giving neither is not used, and no more bytes than that size are ever
//! written. When the size has arrived, the file is checked: its SHA-256,
//! when the list or the pin gives one, is worked out from the whole file
//! and compared letter case aside; otherwise only its length counts. Then it
//! is renamed into place. At most 4 tries, waiting 0.5, 1.0 and 1.5 seconds
//! before the second, third and fourth; a dropped connection, a body of the
//! wrong length and an HTTP error other than 401, 403 and 404 are retried,
//! a failed checksum is not.

use crate::download::hub::GetError;
use crate::download::hub::Hub;
use crate::download::hub::Redirects;
use crate::download::hub::encode_path;
use crate::download::list::Advice;
use crate::download::list::RepoFile;
use crate::download::list::no_answer;
use crate::download::list::status_text;
use crate::llama::github::chain;
use crate::llama::place::retried;
use crate::llama::server::CANCELLED;
use reqwest::StatusCode;
use reqwest::header::CONTENT_RANGE;
use std::fs;
use std::fs::File;
use std::fs::OpenOptions;
use std::io;
use std::io::Write as _;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
/// The most tries per file (S-18.4).
pub(crate) const TRIES: usize = 4;

/// The waits before the second, third and fourth try (S-18.4).
const WAITS: [Duration; TRIES - 1] = [
    Duration::from_millis(500),
    Duration::from_millis(1000),
    Duration::from_millis(1500),
];

/// One file to fetch from Hugging Face.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Wanted<'a> {
    /// `org/repo`.
    pub(crate) repo: &'a str,
    /// The file, as the list gives it.
    pub(crate) file: &'a RepoFile,
    /// Where it goes.
    pub(crate) target: &'a Path,
}

/// Who serves a file, for the words of its failures.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    /// Hugging Face, for the repo `org/repo` (S-17.3's texts).
    Hub {
        /// `org/repo`.
        repo: &'a str,
    },
    /// The host a pinned link names (S-18.37).
    Link {
        /// The link's host.
        host: &'a str,
    },
}

/// One file to fetch from any address.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Job<'a> {
    /// Where it is fetched from.
    pub(crate) url: &'a str,
    /// Where it goes.
    pub(crate) target: &'a Path,
    /// Its name in messages: its path in the repo, or a link's file name.
    pub(crate) shown: &'a str,
    /// Its size when known beforehand; else the answer gives it.
    pub(crate) size: Option<u64>,
    /// The SHA-256 it is checked against, when there is one.
    pub(crate) sha256: Option<&'a str>,
    /// Who serves it.
    pub(crate) origin: Origin<'a>,
    /// Which redirects it follows.
    pub(crate) redirects: Redirects,
}

impl Job<'_> {
    /// The text of an HTTP error `status`, a refusal of access ending
    /// with `advice`.
    fn status_text(&self, status: StatusCode, advice: Advice) -> String {
        match self.origin {
            Origin::Hub { repo } => status_text(repo, status, advice),
            Origin::Link { host } => {
                format!("{host} answered {} for {}", status.as_u16(), self.shown)
            }
        }
    }

    /// The text of no answer, for `reason`.
    fn no_answer(&self, reason: &str) -> String {
        match self.origin {
            Origin::Hub { .. } => no_answer(reason),
            Origin::Link { host } => format!("contacting {host}: {reason}"),
        }
    }

    /// Who answered, in messages.
    fn who(&self) -> &str {
        match self.origin {
            Origin::Hub { .. } => "Hugging Face",
            Origin::Link { host } => host,
        }
    }
}

/// How one try ended when it did not bring the file.
enum Failure {
    /// Worth another try.
    Retry(String),
    /// Final: not retried.
    Final(String),
}

/// `<target>.part`, the unfinished file (S-18.1).
pub(crate) fn part_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

/// The length of the file at `path`, 0 when there is none.
fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// Fetches `wanted` from `hub`, telling `progress` how many of its bytes
/// are on the computer as they arrive (counted again from the `.part` file
/// at each try). Once the file has passed its check, `place` says whether
/// it may still be renamed into place: when it says no (its download was
/// cancelled meanwhile), the checked `.part` file is kept for next time and
/// the answer is [`CANCELLED`].
pub(crate) async fn fetch(
    hub: &Hub,
    wanted: Wanted<'_>,
    progress: &mut dyn FnMut(u64),
    place: &dyn Fn() -> bool,
) -> Result<(), String> {
    let url = format!(
        "{}/{}/resolve/main/{}",
        hub.base(),
        wanted.repo,
        encode_path(&wanted.file.path)
    );
    let job = Job {
        url: &url,
        target: wanted.target,
        shown: &wanted.file.path,
        size: Some(wanted.file.size),
        sha256: wanted.file.sha256.as_deref(),
        origin: Origin::Hub { repo: wanted.repo },
        redirects: Redirects::Any,
    };
    fetch_job(hub, job, &mut |have, _| progress(have), place).await
}

/// Fetches `job` through `hub`, which sends its token only where S-17.4
/// allows, telling `progress` the bytes on the computer and the size once
/// known; `place` as [`fetch`] says.
pub(crate) async fn fetch_job(
    hub: &Hub,
    job: Job<'_>,
    progress: &mut dyn FnMut(u64, Option<u64>),
    place: &dyn Fn() -> bool,
) -> Result<(), String> {
    let mut last = String::new();
    for attempt in 0..TRIES {
        if let Some(wait) = attempt.checked_sub(1).and_then(|i| WAITS.get(i)) {
            tokio::time::sleep(*wait).await;
        }
        match try_once(hub, job, progress).await {
            Ok(()) => return check_and_place(job, place),
            Err(Failure::Final(reason)) => return Err(reason),
            Err(Failure::Retry(reason)) => {
                tracing::warn!("downloading {}: {reason}; trying again", job.shown);
                last = reason;
            }
        }
    }
    Err(format!(
        "downloading {} gave up after {TRIES} tries: {last}",
        job.shown
    ))
}

/// One try: brings `<target>.part` to the file's size.
async fn try_once(
    hub: &Hub,
    job: Job<'_>,
    progress: &mut dyn FnMut(u64, Option<u64>),
) -> Result<(), Failure> {
    let part = part_path(job.target);
    let saving = |error: io::Error| Failure::Final(format!("saving {}: {error}", part.display()));
    let mut have = length(&part);
    if let Some(size) = job.size {
        if have > size {
            fs::remove_file(&part).map_err(saving)?;
            have = 0;
        }
        progress(have, Some(size));
        if have == size {
            if size == 0 {
                // An empty file: nothing to fetch, but a file to place.
                File::create(&part).map_err(saving)?;
            }
            return Ok(());
        }
    } else {
        progress(have, None);
    }
    let mut response = hub
        .get_following(job.url, Some(have), job.redirects)
        .await
        .map_err(|error| match error {
            GetError::NoAnswer(reason) => Failure::Retry(job.no_answer(&reason)),
            GetError::Refused(reason) => Failure::Final(job.no_answer(&reason)),
        })?;
    let status = response.status();
    let (out, size) = match status {
        StatusCode::PARTIAL_CONTENT => {
            let Some(size) = continues(&response, have, job.size) else {
                // Not the rest of the `.part` file: the next try starts over.
                drop(response);
                if part.exists() {
                    fs::remove_file(&part).map_err(saving)?;
                }
                return Err(Failure::Retry(format!(
                    "{} answered a range that does not start at byte {have} of {}",
                    job.who(),
                    job.size
                        .map_or_else(|| "the file".to_owned(), |size| size.to_string())
                )));
            };
            if have > 0 {
                (OpenOptions::new().append(true).open(&part), size)
            } else {
                (File::create(&part), size)
            }
        }
        StatusCode::OK => {
            have = 0;
            let Some(size) = job.size.or_else(|| response.content_length()) else {
                return Err(Failure::Final(format!(
                    "{} gave no size for {}",
                    job.who(),
                    job.shown
                )));
            };
            (File::create(&part), size)
        }
        StatusCode::RANGE_NOT_SATISFIABLE if job.size.is_none() && have > 0 => {
            // A link's whole file may already be in the `.part` file.
            if whole_size(&response) == Some(have) {
                progress(have, Some(have));
                return Ok(());
            }
            drop(response);
            fs::remove_file(&part).map_err(saving)?;
            return Err(Failure::Retry(job.status_text(status, hub.advice())));
        }
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN | StatusCode::NOT_FOUND => {
            return Err(Failure::Final(job.status_text(status, hub.advice())));
        }
        _ => return Err(Failure::Retry(job.status_text(status, hub.advice()))),
    };
    let mut out = out.map_err(saving)?;
    progress(have, Some(size));
    loop {
        let chunk = match response.chunk().await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(error) => return Err(Failure::Retry(job.no_answer(&chain(&error)))),
        };
        let room = size.saturating_sub(have);
        let take = chunk.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        out.write_all(chunk.get(..take).unwrap_or_default())
            .map_err(saving)?;
        have += take as u64;
        progress(have, Some(size));
        if take < chunk.len() {
            // Longer than its size: the extra bytes are not kept.
            drop(out);
            let _ = fs::remove_file(&part);
            return Err(Failure::Retry("download ended early".to_owned()));
        }
    }
    out.sync_all().map_err(saving)?;
    if have == size {
        Ok(())
    } else {
        Err(Failure::Retry("download ended early".to_owned()))
    }
}

/// The whole file's size when a 206 `response` continues a `.part` file of
/// `have` bytes: its `Content-Range` is `bytes <have>-<end>/<total>`, the
/// total being `size` when that is known (or `*`, the total not given).
/// `None` when it does not continue it, or no size can be had.
fn continues(response: &reqwest::Response, have: u64, size: Option<u64>) -> Option<u64> {
    let range = response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())?;
    let (span, total) = range
        .trim()
        .strip_prefix("bytes ")
        .and_then(|rest| rest.split_once('/'))?;
    let start = span
        .split_once('-')
        .and_then(|(start, _)| start.trim().parse::<u64>().ok());
    if start != Some(have) {
        return None;
    }
    match (total.trim(), size) {
        ("*", size) => size,
        (total, size) => {
            let total = total.parse::<u64>().ok()?;
            size.is_none_or(|size| size == total).then_some(total)
        }
    }
}

/// The whole file's size a 416 `response` gives (`Content-Range: bytes
/// */<total>`).
fn whole_size(response: &reqwest::Response) -> Option<u64> {
    response
        .headers()
        .get(CONTENT_RANGE)
        .and_then(|value| value.to_str().ok())?
        .trim()
        .strip_prefix("bytes */")?
        .trim()
        .parse()
        .ok()
}

/// Checks the finished `.part` file (S-18.5) and renames it into place when
/// `place` allows. A file that fails is deleted: only the `.part` file this
/// download wrote.
fn check_and_place(job: Job<'_>, place: &dyn Fn() -> bool) -> Result<(), String> {
    let part = part_path(job.target);
    if let Some(listed) = job.sha256 {
        let found =
            sha256_of(&part).map_err(|error| format!("saving {}: {error}", part.display()))?;
        if !found.eq_ignore_ascii_case(listed) {
            let _ = fs::remove_file(&part);
            return Err(format!(
                "{} failed its checksum (expected sha256 {listed}, got {found}); the download was discarded",
                job.shown
            ));
        }
    }
    if !place() {
        return Err(CANCELLED.to_owned());
    }
    // An antivirus scan or an indexer may hold the new file for a moment
    // (S-13.14's retries, as the llama.cpp install does).
    retried(|| fs::rename(&part, job.target))
        .map_err(|error| format!("saving {}: {error}", job.target.display()))
}

pub(crate) use crate::log::digest::sha256_file as sha256_of;
pub(crate) use crate::log::digest::sha256_file_unless as sha256_unless;
