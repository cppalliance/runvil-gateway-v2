//! Resumable HTTP file fetching with SHA-256 verification, forward-progress
//! retry reset, and bounded backoff jitter.
//!
//! Data is streamed to `<target>.part` and resumed via `Range: bytes=<have>-`.
//! Consecutive stalled attempts (where `<target>.part` fails to advance its
//! high-water byte mark by at least `PROGRESS_RESET_STEP` bytes — `64 KiB` on
//! multi-megabyte files, or smaller for tiny files) are capped at
//! [`MAX_STALLED_TRIES`] (4 tries). Genuine forward progress resets the stalled
//! counter with no arbitrary attempt ceiling so multi-ten-gigabyte GGUF
//! downloads survive dozens of transient drops while 1-byte drips still abort
//! after 4 stalled tries. If an initial stale `.part` file is discarded or
//! truncated on the first retry (`416`, mismatched `206`, or `200 OK`),
//! `high_water` rebases once to the fresh `.part` length so subsequent resumed
//! chunks count as forward progress.

use crate::error::{HfError, status_text};
use crate::hub::{Advice, GetError, Hub, Redirects, encode_path};
use crate::list::RepoFile;
use gateway_platform::{causes, retried_io, sha256_file};
use rand::TryRng as _;
use reqwest::StatusCode;
use reqwest::header::CONTENT_RANGE;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// Maximum consecutive attempts without meaningful forward byte progress.
pub(crate) const MAX_STALLED_TRIES: usize = 4;

/// Minimum bytes of forward progress required to reset the stalled-retry
/// counter on large files (prevents 1-byte drip loops without capping total
/// resumes on multi-ten-GB downloads).
pub(crate) const PROGRESS_RESET_STEP: u64 = 64 * 1024;

/// Base backoff delays before retry 2, 3, and 4+ of a stalled streak.
const BASE_WAITS_MS: [u64; MAX_STALLED_TRIES - 1] = [500, 1_000, 1_500];

/// One repository file to fetch from Hugging Face.
#[derive(Debug, Clone, Copy)]
pub struct Wanted<'a> {
    /// `<org>/<repo>`.
    pub repo: &'a str,
    /// Repository file metadata (path, size, optional SHA-256).
    pub file: &'a RepoFile,
    /// Final destination path on disk.
    pub target: &'a Path,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Origin<'a> {
    Hub { repo: &'a str },
    Link { host: &'a str },
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Job<'a> {
    pub(crate) url: &'a str,
    pub(crate) target: &'a Path,
    pub(crate) shown: &'a str,
    pub(crate) size: Option<u64>,
    pub(crate) sha256: Option<&'a str>,
    pub(crate) origin: Origin<'a>,
    pub(crate) redirects: Redirects,
}

impl Job<'_> {
    fn status_text(&self, status: StatusCode, advice: Advice) -> String {
        match self.origin {
            Origin::Hub { repo } => status_text(repo, status.as_u16(), advice),
            Origin::Link { host } => {
                format!("{host} answered {} for {}", status.as_u16(), self.shown)
            }
        }
    }

    fn no_answer(&self, reason: &str) -> String {
        match self.origin {
            Origin::Hub { .. } => format!("contacting Hugging Face: {reason}"),
            Origin::Link { host } => format!("contacting {host}: {reason}"),
        }
    }

    fn who(&self) -> &str {
        match self.origin {
            Origin::Hub { .. } => "Hugging Face",
            Origin::Link { host } => host,
        }
    }
}

enum Failure {
    Retry(String),
    Final(String),
}

/// Path to the unfinished `<target>.part` file beside `target`.
#[must_use]
pub fn part_path(target: &Path) -> PathBuf {
    let mut name = target.as_os_str().to_owned();
    name.push(".part");
    PathBuf::from(name)
}

fn length(path: &Path) -> u64 {
    fs::metadata(path).map_or(0, |meta| meta.len())
}

/// Computes retry wait with +/- 20% random jitter around `BASE_WAITS_MS`.
pub(crate) fn jittered_wait(stalled_streak: usize) -> Duration {
    let mut bytes = [0u8; 8];
    let sample = if rand::rngs::SysRng.try_fill_bytes(&mut bytes).is_ok() {
        Some(u64::from_le_bytes(bytes))
    } else {
        None
    };
    jittered_wait_from_sample(stalled_streak, sample)
}

pub(crate) fn jittered_wait_from_sample(stalled_streak: usize, sample: Option<u64>) -> Duration {
    let idx = stalled_streak
        .saturating_sub(1)
        .min(BASE_WAITS_MS.len() - 1);
    let base_ms = BASE_WAITS_MS[idx];
    let spread = base_ms / 5; // 20%
    let offset = sample.map_or(spread, |raw| raw % (spread * 2 + 1));
    Duration::from_millis((base_ms - spread) + offset)
}

/// Fetches `wanted` from `hub`, reporting cumulative bytes on disk to `progress`
/// and consulting `place` before renaming `<target>.part` to `target`.
///
/// # Errors
/// Returns [`HfError::Cancelled`] if `place()` returns `false`,
/// [`HfError::DownloadGaveUp`] if retries are exhausted, or
/// [`HfError::DownloadFailed`] on unrecoverable HTTP/checksum/disk failures.
pub async fn fetch(
    hub: &Hub,
    wanted: Wanted<'_>,
    progress: &mut dyn FnMut(u64),
    place: &dyn Fn() -> bool,
) -> Result<(), HfError> {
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

pub(crate) async fn fetch_job(
    hub: &Hub,
    job: Job<'_>,
    progress: &mut dyn FnMut(u64, Option<u64>),
    place: &dyn Fn() -> bool,
) -> Result<(), HfError> {
    fetch_job_with_limits(
        hub,
        job,
        progress,
        place,
        MAX_STALLED_TRIES,
        PROGRESS_RESET_STEP,
        jittered_wait,
    )
    .await
}

pub(crate) async fn fetch_job_with_limits(
    hub: &Hub,
    job: Job<'_>,
    progress: &mut dyn FnMut(u64, Option<u64>),
    place: &dyn Fn() -> bool,
    max_stalled_tries: usize,
    progress_step: u64,
    wait_for: fn(usize) -> Duration,
) -> Result<(), HfError> {
    let part = part_path(job.target);
    let initial_len = length(&part);
    let mut high_water = match job.size {
        Some(size) if initial_len > size => 0,
        _ => initial_len,
    };
    // Allow rebasing `high_water` downward once if an inherited `.part` file is
    // legitimately discarded/truncated on the first retry (`416`, mismatched
    // `206`, or `200 OK` reset), without allowing an oscillating server to
    // reset `high_water` indefinitely.
    let mut rebases_left = usize::from(high_water > 0);
    let min_step = match job.size {
        Some(size) => progress_step.min((size / 8).max(1)).max(1),
        None => progress_step.max(1),
    };
    let mut stalled_tries = 0usize;
    let mut total_tries = 0usize;
    let mut last = String::new();

    while stalled_tries < max_stalled_tries {
        if total_tries > 0 {
            let sleep_streak = stalled_tries.max(1);
            let delay = wait_for(sleep_streak);
            if !delay.is_zero() {
                tokio::time::sleep(delay).await;
            }
        }
        total_tries += 1;
        match try_once(hub, job, progress).await {
            Ok(()) => return check_and_place(job, place),
            Err(Failure::Final(message)) => return Err(HfError::DownloadFailed { message }),
            Err(Failure::Retry(reason)) => {
                tracing::warn!("downloading {}: {reason}; trying again", job.shown);
                last = reason;
                let now_len = length(&part);
                if now_len >= high_water.saturating_add(min_step) {
                    high_water = now_len;
                    stalled_tries = 0;
                } else if now_len < high_water && rebases_left > 0 {
                    rebases_left -= 1;
                    high_water = now_len;
                    stalled_tries += 1;
                } else {
                    stalled_tries += 1;
                }
            }
        }
    }
    Err(HfError::DownloadGaveUp {
        shown: job.shown.to_owned(),
        tries: total_tries,
        reason: last,
    })
}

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
            Err(error) => return Err(Failure::Retry(job.no_answer(&causes(&error)))),
        };
        let room = size.saturating_sub(have);
        let take = chunk.len().min(usize::try_from(room).unwrap_or(usize::MAX));
        out.write_all(chunk.get(..take).unwrap_or_default())
            .map_err(saving)?;
        have += take as u64;
        progress(have, Some(size));
        if take < chunk.len() {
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

fn check_and_place(job: Job<'_>, place: &dyn Fn() -> bool) -> Result<(), HfError> {
    let part = part_path(job.target);
    if let Some(listed) = job.sha256 {
        let found = sha256_file(&part).map_err(|error| HfError::DownloadFailed {
            message: format!("saving {}: {error}", part.display()),
        })?;
        if !found.eq_ignore_ascii_case(listed) {
            let _ = fs::remove_file(&part);
            return Err(HfError::DownloadFailed {
                message: format!(
                    "{} failed its checksum (expected sha256 {listed}, got {found}); the download was discarded",
                    job.shown
                ),
            });
        }
    }
    if !place() {
        return Err(HfError::Cancelled);
    }
    // Windows antivirus scanners and search indexers may hold the newly flushed
    // `.part` file momentarily; retry transient sharing violations before failing.
    retried_io(|| fs::rename(&part, job.target)).map_err(|error| HfError::DownloadFailed {
        message: format!("saving {}: {error}", job.target.display()),
    })
}

#[cfg(test)]
#[path = "fetch-tests.rs"]
mod tests;
