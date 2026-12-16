//! Release notes: the changes each llama.cpp build
//! release names on the first line of its notes. GitHub's text is
//! untrusted data: it is only ever returned as JSON text, and only links
//! to `https://github.com/` are kept as links.
//!
//! The listing and the link rule are here and in
//! `summary`; the query (`query`), reading the releases from GitHub
//! ([`read`]), keeping each read ([`kept`]) and the answer of
//! `GET /admin/llama/release-notes` (`answer`, S-13.28) in their own
//! files.

use self as read;
use crate::llama::find as record;
use crate::llama::github::REPO;
use crate::llama::github::is_build_tag;
use crate::llama::github::tag_allowed;
use schemars::JsonSchema;
use serde::Deserialize;
use serde::Serialize;
/// At most this many changes are listed.
pub(in crate::llama) const MAX_CHANGES: usize = 50;

/// One release as the release notes read it.
#[derive(Debug, Clone, Deserialize)]
pub(in crate::llama) struct NoteRelease {
    /// Its tag, such as `b12503`.
    pub(in crate::llama) tag_name: String,
    /// Whether it is a draft (not listed).
    #[serde(default)]
    pub(in crate::llama) draft: bool,
    /// Its notes, as GitHub's Markdown.
    #[serde(default)]
    pub(in crate::llama) body: Option<String>,
}

/// One change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "LlamaReleaseChange")]
pub(in crate::llama) struct Change {
    /// The first line of the release's notes, as plain text, at most 500
    /// characters: a longer one is cut and ends with `…`.
    pub(in crate::llama) summary: String,
    /// The release's own page, then the GitHub links in that line.
    pub(in crate::llama) links: Vec<Link>,
}

/// The changes listed, with how many there are.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::llama) struct Listing {
    /// At most [`MAX_CHANGES`], newest first.
    pub(in crate::llama) changes: Vec<Change>,
    /// How many changes there are in all.
    pub(in crate::llama) total_changes: usize,
    /// Whether there are more than [`MAX_CHANGES`].
    pub(in crate::llama) truncated: bool,
    /// Whether the installed release was reached: otherwise these are the
    /// changes read before the read stopped.
    pub(in crate::llama) complete: bool,
}

/// The changes of `releases` (newest first) published after `installed`:
/// those before it in the list, counting only build releases (`b` and a
/// number) and leaving drafts out.
pub(in crate::llama) fn changes(releases: &[NoteRelease], installed: &str) -> Listing {
    let mut listing = Listing::default();
    for release in releases
        .iter()
        .take_while(|release| release.tag_name != installed)
        .filter(|release| !release.draft && is_build_tag(&release.tag_name))
    {
        listing.total_changes += 1;
        if listing.changes.len() < MAX_CHANGES {
            listing.changes.push(change(release));
        }
    }
    listing.truncated = listing.total_changes > MAX_CHANGES;
    listing
}

/// `release`'s change: its first line, its page and that line's links.
fn change(release: &NoteRelease) -> Change {
    let line = release
        .body
        .as_deref()
        .and_then(self::first_line)
        .unwrap_or_default();
    let mut links = Vec::new();
    if tag_allowed(&release.tag_name) {
        links.push(Link {
            label: release.tag_name.clone(),
            url: format!(
                "https://github.com/{REPO}/releases/tag/{}",
                release.tag_name
            ),
        });
    }
    links.extend(self::links(line));
    Change {
        summary: self::summary(line),
        links,
    }
}

use crate::llama::find::Source;
use crate::llama::github::GitHub;
use crate::llama::manage::Manage;
use crate::llama::manage::update_available;
/// `error` when the releases between cannot be read.
pub(in crate::llama) const UNAVAILABLE: &str = "release_notes_unavailable";

/// `GET /admin/llama/release-notes`'s answer.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "LlamaReleaseNotes")]
pub(in crate::llama) struct Notes {
    /// Whether the releases between the installed and the newest could be
    /// read.
    pub(in crate::llama) matched: bool,
    /// The installed release.
    pub(in crate::llama) installed_tag: Option<String>,
    /// The newest release.
    pub(in crate::llama) latest_tag: Option<String>,
    /// At most 50 changes, newest first.
    pub(in crate::llama) changes: Vec<Change>,
    /// How many changes there are in all.
    pub(in crate::llama) total_changes: usize,
    /// Whether there are more than 50.
    pub(in crate::llama) truncated: bool,
    /// The newest release's page, under `https://github.com/`.
    pub(in crate::llama) release_url: Option<String>,
    /// `release_notes_unavailable` when the releases between cannot be
    /// read.
    pub(in crate::llama) error: Option<&'static str>,
}

/// The page of the release tagged `tag`, under `https://github.com/`.
pub(in crate::llama) fn release_page(tag: &str) -> String {
    format!("https://github.com/{REPO}/releases/tag/{tag}")
}

impl Manage {
    /// The release notes `asked` for.
    pub(in crate::llama) async fn release_notes(&self, asked: &Asked) -> Notes {
        let deadline = tokio::time::Instant::now() + self.update_limit;
        let mut notes = Notes::default();
        if self.source() != Some(Source::Own) {
            return notes;
        }
        let Some(record) = record::read(&self.folders.install) else {
            return notes;
        };
        let installed = record.tag;
        notes.installed_tag = Some(installed.clone());
        let latest = match (&asked.installed_tag, &asked.latest_tag) {
            (Some(given), Some(latest)) if *given == installed => latest.clone(),
            _ => match self.kept_latest(deadline).await {
                Ok(tag) => tag,
                Err(_) => return notes,
            },
        };
        notes.latest_tag = Some(latest.clone());
        if !update_available(&installed, &latest) {
            return notes;
        }
        notes.release_url = tag_allowed(&latest).then(|| release_page(&latest));
        let read = || self.read_between(&installed, &latest, deadline);
        let kept = self
            .notes
            .get(&installed, &latest, asked.force, &self.hold, deadline, read)
            .await;
        match kept {
            Some(listing) => {
                notes.matched = listing.complete;
                notes.changes = listing.changes;
                notes.total_changes = listing.total_changes;
                notes.truncated = listing.truncated || !listing.complete;
                if !listing.complete {
                    notes.error = Some(UNAVAILABLE);
                }
            }
            None => notes.error = Some(UNAVAILABLE),
        }
        notes
    }

    /// The changes between `installed` and `latest` read from GitHub by
    /// `deadline`: complete when the installed release was reached, else
    /// those read, if any.
    async fn read_between(
        &self,
        installed: &str,
        latest: &str,
        deadline: tokio::time::Instant,
    ) -> Result<Listing, String> {
        let github = GitHub::new(
            self.environment.github_api.as_deref(),
            self.environment.token.as_deref(),
        )
        .map_err(|error| error.to_string())?
        .with_hold(self.hold.clone());
        let mut found = Vec::new();
        let walk = read::between(&github, installed, latest, read::READ_LIMIT, &mut found);
        let walked = tokio::time::timeout_at(deadline, walk)
            .await
            .unwrap_or_else(|_| Err(self.too_late()));
        let mut listing = changes(&found, installed);
        match walked {
            Ok(()) => listing.complete = true,
            Err(reason) if found.is_empty() => return Err(reason),
            Err(reason) => {
                tracing::warn!("the llama.cpp release notes were read only in part: {reason}");
            }
        }
        Ok(listing)
    }

    /// S-13.23's latest release's tag (kept, not refreshed), by `deadline`;
    /// past it, kept as a failure.
    async fn kept_latest(&self, deadline: tokio::time::Instant) -> Result<String, String> {
        let looked = tokio::time::timeout_at(
            deadline,
            self.latest.get(false, &self.hold, || self.ask_latest()),
        )
        .await;
        looked
            .unwrap_or_else(|_| self.latest.keep(Err(self.too_late())))
            .map(|release| release.tag_name)
    }
}

use crate::llama::manage::Hold;
use std::collections::HashMap;
use std::future::Future;
use std::sync::Mutex;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
/// How long a success is kept.
pub(in crate::llama) const KEEP_SUCCESS: Duration = Duration::from_hours(24);

/// How long GitHub is not asked again after a failure.
pub(in crate::llama) const KEEP_FAILURE: Duration = Duration::from_secs(60);

/// How often `force_refresh` may ask again.
pub(in crate::llama) const FORCE_EVERY: Duration = Duration::from_secs(30);

/// How long ago a read's last success, last failure and last asking were.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::llama) struct Ages {
    /// Since the last success.
    pub(in crate::llama) success: Option<Duration>,
    /// Since the last failure (since the last success, if any).
    pub(in crate::llama) failure: Option<Duration>,
    /// Since GitHub was last asked.
    pub(in crate::llama) asked: Option<Duration>,
}

/// What to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::llama) enum Step {
    /// Use the kept answer, if any.
    Kept,
    /// Ask GitHub.
    Ask,
}

/// What to do with a read of `ages`, `force`d or not, `held` or not.
pub(in crate::llama) fn step(ages: Ages, force: bool, held: bool) -> Step {
    let within = |age: Option<Duration>, limit: Duration| age.is_some_and(|age| age < limit);
    if held || within(ages.failure, KEEP_FAILURE) {
        return Step::Kept;
    }
    let use_kept = if force {
        within(ages.asked, FORCE_EVERY)
    } else {
        within(ages.success, KEEP_SUCCESS)
    };
    if use_kept { Step::Kept } else { Step::Ask }
}

impl Entry {
    /// The answer kept at `now`: the success kept under 24 hours, else
    /// what the last read read when it failed less than 60 seconds ago.
    fn answer(&self, now: Instant) -> Option<Listing> {
        let fresh = self
            .success
            .as_ref()
            .filter(|(at, _)| now.saturating_duration_since(*at) < KEEP_SUCCESS)
            .map(|(_, listing)| listing.clone());
        let recent = self
            .failed
            .is_some_and(|at| now.saturating_duration_since(at) < KEEP_FAILURE);
        fresh.or_else(|| self.partial.clone().filter(|_| recent))
    }

    /// How long ago its answers came, at `now`.
    fn ages(&self, now: Instant) -> Ages {
        let age = |at: Option<Instant>| at.map(|at| now.saturating_duration_since(at));
        Ages {
            success: age(self.success.as_ref().map(|(at, _)| *at)),
            failure: age(self.failed),
            asked: age(self.asked),
        }
    }

    /// Whether it still matters at `now`: a success under 24 hours, or an
    /// asking or failure recent enough to hold back the next one.
    fn in_use(&self, now: Instant) -> bool {
        let ages = self.ages(now);
        let within = |age: Option<Duration>, limit: Duration| age.is_some_and(|age| age < limit);
        within(ages.success, KEEP_SUCCESS)
            || within(ages.failure, KEEP_FAILURE)
            || within(ages.asked, FORCE_EVERY)
    }
}

/// What [`Kept::get`] does with a read.
enum Decision {
    /// Answers with this (the kept answer, or nothing).
    Use(Option<Listing>),
    /// Asks GitHub.
    Ask,
}

/// One read's kept answers.
#[derive(Debug, Default)]
struct Entry {
    /// The last success and when it came.
    success: Option<(Instant, Listing)>,
    /// When the last failure came, if after the last success.
    failed: Option<Instant>,
    /// What the last failed read read before it stopped, if anything.
    partial: Option<Listing>,
    /// When GitHub was last asked.
    asked: Option<Instant>,
}

/// The reads, by installed and newest release.
#[derive(Debug, Default)]
pub(in crate::llama) struct Kept {
    entries: Mutex<HashMap<(String, String), Entry>>,
    /// Held while GitHub is asked: one read at a time.
    asking: tokio::sync::Mutex<()>,
}

impl Kept {
    /// The changes between `installed` and `latest`: kept, or read with
    /// `read`; `None` when they cannot be read.
    pub(in crate::llama) async fn get<F>(
        &self,
        installed: &str,
        latest: &str,
        force: bool,
        hold: &Hold,
        deadline: tokio::time::Instant,
        read: impl FnOnce() -> F,
    ) -> Option<Listing>
    where
        F: Future<Output = Result<Listing, String>>,
    {
        let key = (installed.to_owned(), latest.to_owned());
        let arrived = Instant::now();
        if let Decision::Use(kept) = self.decide(&key, force, hold, None) {
            return kept;
        }
        let Ok(_asking) = tokio::time::timeout_at(deadline, self.asking.lock()).await else {
            return self.kept_answer(&key);
        };
        if let Decision::Use(kept) = self.decide(&key, force, hold, Some(arrived)) {
            return kept;
        }
        let answer = read().await;
        if let Err(reason) = &answer {
            tracing::warn!("the llama.cpp release notes cannot be read: {reason}");
        }
        self.store(installed, latest, answer)
    }

    /// The answer kept for `key` now, if any.
    fn kept_answer(&self, key: &(String, String)) -> Option<Listing> {
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries
            .get(key)
            .and_then(|entry| entry.answer(Instant::now()))
    }

    /// Whether to use the kept answer for `key` or ask GitHub. With
    /// `arrived`, a read asked since then is used as it is.
    fn decide(
        &self,
        key: &(String, String),
        force: bool,
        hold: &Hold,
        arrived: Option<Instant>,
    ) -> Decision {
        let now = Instant::now();
        let entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(entry) = entries.get(key) else {
            return if hold.remaining().is_some() {
                Decision::Use(None)
            } else {
                Decision::Ask
            };
        };
        let asked_meanwhile = arrived
            .zip(entry.asked)
            .is_some_and(|(arrived, asked)| asked >= arrived);
        if asked_meanwhile {
            return Decision::Use(entry.answer(now));
        }
        match step(entry.ages(now), force, hold.remaining().is_some()) {
            Step::Kept => Decision::Use(entry.answer(now)),
            Step::Ask => Decision::Ask,
        }
    }

    /// Keeps `answer` for the read of `installed` and `latest`, asked now;
    /// the changes to answer with: on a failure, the success kept under 24
    /// hours, else what the read read before it stopped, if anything. Reads
    /// no longer in use are dropped.
    pub(in crate::llama) fn store(
        &self,
        installed: &str,
        latest: &str,
        answer: Result<Listing, String>,
    ) -> Option<Listing> {
        let now = Instant::now();
        let mut entries = self.entries.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|_, entry| entry.in_use(now));
        let entry = entries
            .entry((installed.to_owned(), latest.to_owned()))
            .or_default();
        entry.asked = Some(now);
        match answer {
            Ok(listing) if listing.complete => {
                entry.success = Some((now, listing.clone()));
                entry.failed = None;
                entry.partial = None;
                Some(listing)
            }
            read => {
                entry.failed = Some(now);
                entry.partial = read.ok();
                entry.answer(now)
            }
        }
    }
}

use crate::http::error::ApiError;
use gateway_platform::form_decode as decode;
use gateway_secrets::query_value;
/// The most characters a tag in the query may have.
pub(in crate::llama) const MAX_TAG: usize = 200;

/// What the query asks for.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::llama) struct Asked {
    /// Whether to read the releases again (at most every 30 seconds).
    pub(in crate::llama) force: bool,
    /// The installed release, as the caller knows it.
    pub(in crate::llama) installed_tag: Option<String>,
    /// The newest release to list up to, as the caller knows it.
    pub(in crate::llama) latest_tag: Option<String>,
}

/// The query `query`, checked in order: `force_refresh`, `installed_tag`,
/// `latest_tag`.
pub(in crate::llama) fn parse(query: &str) -> Result<Asked, ApiError> {
    let force = match query_value(query, "force_refresh") {
        None if !named(query, "force_refresh") => false,
        None => return Err(bad_force()),
        Some(value) => flag(&value).ok_or_else(bad_force)?,
    };
    Ok(Asked {
        force,
        installed_tag: tag(query, "installed_tag")?,
        latest_tag: tag(query, "latest_tag")?,
    })
}

/// S-13.28's refusal of a `force_refresh` that is not one of its words.
fn bad_force() -> ApiError {
    ApiError::malformed("force_refresh: must be true or false").with_param("force_refresh")
}

/// The word `value` as a yes or no.
fn flag(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" | "t" | "y" => Some(true),
        "false" | "0" | "no" | "off" | "f" | "n" => Some(false),
        _ => None,
    }
}

/// Whether `query` has a field called `name`, whatever its value.
fn named(query: &str, name: &str) -> bool {
    query.split('&').any(|field| {
        let found = field.split_once('=').map_or(field, |(found, _)| found);
        decode(found).as_deref() == Some(name)
    })
}

/// The tag `name` in `query`: `None` when left out or empty; refused when
/// longer than [`MAX_TAG`] characters.
fn tag(query: &str, name: &'static str) -> Result<Option<String>, ApiError> {
    match query_value(query, name) {
        Some(value) if value.chars().count() > MAX_TAG => Err(ApiError::malformed(format!(
            "{name}: must be at most {MAX_TAG} characters"
        ))
        .with_param(name)),
        Some(value) if value.is_empty() => Ok(None),
        given => Ok(given),
    }
}

use gateway_platform::causes as chain;
use reqwest::header::LINK;
/// Releases asked for per page: small enough to stay well under
/// [`MAX_ANSWER`].
pub(in crate::llama) const PER_PAGE: u32 = 25;

/// Pages read at most (250 releases, about a month of llama.cpp's).
pub(in crate::llama) const MAX_PAGES: u32 = 10;

/// How long each read may take.
pub(in crate::llama) const READ_LIMIT: Duration = Duration::from_secs(6);

/// The largest answer read.
pub(in crate::llama) const MAX_ANSWER: usize = 4 * 1024 * 1024;

/// The releases listed from `latest` (included) down to `installed` (not
/// included), newest first, put in `found` as they are read, each page
/// within `limit`. `Ok` when the installed release was reached; otherwise
/// `found` holds what was read from `latest` down (empty if `latest` was
/// not reached either).
pub(in crate::llama) async fn between(
    github: &GitHub,
    installed: &str,
    latest: &str,
    limit: Duration,
    found: &mut Vec<NoteRelease>,
) -> Result<(), String> {
    let mut listing = false;
    for page in 1..=MAX_PAGES {
        let (releases, more) = tokio::time::timeout(limit, list_page(github, page))
            .await
            .unwrap_or_else(|_| {
                Err(format!(
                    "GitHub did not answer within {} ms",
                    limit.as_millis()
                ))
            })?;
        for release in releases {
            if release.tag_name == installed {
                return if listing {
                    Ok(())
                } else {
                    Err(format!(
                        "release {latest} is not listed before the installed release {installed}"
                    ))
                };
            }
            listing = listing || release.tag_name == latest;
            if listing {
                found.push(release);
            }
        }
        if !more {
            break;
        }
    }
    Err(format!(
        "the installed release {installed} is not in GitHub's release list"
    ))
}

/// Page `page` of the release list, and whether another page follows
/// (GitHub's `Link` header's `rel="next"`).
async fn list_page(github: &GitHub, page: u32) -> Result<(Vec<NoteRelease>, bool), String> {
    let request = github
        .list_request_of(PER_PAGE, page)
        .map_err(|error| error.to_string())?;
    let response = github
        .client()
        .execute(request)
        .await
        .map_err(|error| format!("cannot reach GitHub ({})", chain(&error)))?;
    if !response.status().is_success() {
        return Err(github.refusal(response).await.to_string());
    }
    let more = response
        .headers()
        .get_all(LINK)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .any(|value| value.contains("rel=\"next\""));
    let body = capped(response).await?;
    let entries: Vec<serde_json::Value> = serde_json::from_slice(&body)
        .map_err(|error| format!("GitHub's release list cannot be read ({error})"))?;
    let releases = entries
        .into_iter()
        .filter(serde_json::Value::is_object)
        .filter_map(|entry| serde_json::from_value(entry).ok())
        .collect();
    Ok((releases, more))
}

/// The body of `response`, refused when over [`MAX_ANSWER`] bytes.
async fn capped(mut response: reqwest::Response) -> Result<Vec<u8>, String> {
    let too_big = || format!("GitHub's release list is over {MAX_ANSWER} bytes");
    if response
        .content_length()
        .is_some_and(|length| usize::try_from(length).map_or(true, |length| length > MAX_ANSWER))
    {
        return Err(too_big());
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("GitHub's release list cannot be read ({})", chain(&error)))?
    {
        if body.len() + chunk.len() > MAX_ANSWER {
            return Err(too_big());
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}

/// One link in a change: only to `https://github.com/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[schemars(rename = "LlamaReleaseNoteLink")]
pub(in crate::llama) struct Link {
    /// What it is called.
    pub(in crate::llama) label: String,
    /// Where it goes, under `https://github.com/`.
    pub(in crate::llama) url: String,
}

/// Where links may go.
const GITHUB: &str = "https://github.com/";

/// The most characters (Unicode characters, not bytes) in one summary.
pub(in crate::llama) const SUMMARY_CHARACTERS: usize = 500;

/// A piece of a line: text, or a Markdown link `[label](url)`.
enum Piece<'a> {
    Text(&'a str),
    Link { label: &'a str, url: &'a str },
}

/// The first line of `notes` holding text, as written: a line of only
/// white space and invisible characters does not count.
pub(in crate::llama) fn first_line(notes: &str) -> Option<&str> {
    notes.lines().find(|line| {
        line.chars()
            .any(|character| !character.is_whitespace() && !invisible(character))
    })
}

/// Whether `character` is an invisible character: Unicode's "format"
/// category (soft hyphens, zero-width spaces and joiners, direction marks,
/// embeddings, overrides and isolates, word joiners, the byte order mark,
/// tags and the like), and the blanks and joiners that show nothing (the
/// Hangul fillers, the braille blank, the combining grapheme joiner and the
/// variation selectors; 9f review).
pub(in crate::llama) fn invisible(character: char) -> bool {
    matches!(
        u32::from(character),
        0x00AD
            | 0x034F
            | 0x0600..=0x0605
            | 0x061C
            | 0x06DD
            | 0x070F
            | 0x0890..=0x0891
            | 0x08E2
            | 0x115F..=0x1160
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x206F
            | 0x2800
            | 0x3164
            | 0xFE00..=0xFE0F
            | 0xFEFF
            | 0xFFA0
            | 0xFFF9..=0xFFFB
            | 0x110BD
            | 0x110CD
            | 0x13430..=0x1343F
            | 0x1BCA0..=0x1BCA3
            | 0x1D173..=0x1D17A
            | 0xE0001
            | 0xE0020..=0xE007F
            | 0xE0100..=0xE01EF
    )
}

/// `line` without its invisible format characters.
fn visible(line: &str) -> String {
    line.chars()
        .filter(|character| !invisible(*character))
        .collect()
}

/// Marks that may open around a bare address.
const OPENING: &[char] = &[
    '*', '"', '\'', '<', '(', '[', '{', '`', '\u{201C}', '\u{2018}', '\u{AB}',
];

/// Marks that end an address wherever they are: quotes, apostrophes,
/// backticks and angle brackets.
const ENDING: &[char] = &[
    '"', '\'', '<', '>', '`', '\u{201C}', '\u{201D}', '\u{2018}', '\u{2019}', '\u{AB}', '\u{BB}',
];

/// Marks and punctuation that may close after a bare address.
const CLOSING: &[char] = &[
    '*', '"', '\'', '>', ')', ']', '}', '`', '.', ',', ';', ':', '!', '?', '\u{201D}', '\u{2019}',
    '\u{BB}',
];

/// `word` as an address: without the marks opening and closing around it,
/// and ending at the first mark no address holds. Used for bare addresses
/// and, after any title, for Markdown link addresses (9f review).
fn bare(word: &str) -> &str {
    let word = word.trim_start_matches(OPENING);
    let word = word.find(ENDING).map_or(word, |end| &word[..end]);
    word.trim_end_matches(CLOSING)
}

/// `line` as plain text: Markdown links replaced by their
/// label, backticks and `**` removed, runs of white space made one space,
/// then [`cut`] to [`SUMMARY_CHARACTERS`].
pub(in crate::llama) fn summary(line: &str) -> String {
    cut(whole(&visible(line)))
}

/// The visible `line` as plain text, before any cut: its text and its
/// links' labels, made [`Plain`].
fn whole(line: &str) -> String {
    let mut plain = Plain::default();
    for piece in pieces(line) {
        match piece {
            Piece::Text(part) => plain.push(part),
            Piece::Link { label, .. } => plain.push(label),
        }
    }
    plain.finish()
}

/// How many of the plain text `text`'s characters a summary keeps: all when
/// there are at most [`SUMMARY_CHARACTERS`]; else the first
/// `SUMMARY_CHARACTERS - 1` without white space at the end, leaving room
/// for the `…`. Counted in Unicode characters, so a character is never cut
/// in two.
fn kept(text: &str) -> usize {
    if text.chars().nth(SUMMARY_CHARACTERS).is_none() {
        return text.chars().count();
    }
    let first: String = text.chars().take(SUMMARY_CHARACTERS - 1).collect();
    first.trim_end().chars().count()
}

/// `text` when it holds at most [`SUMMARY_CHARACTERS`] characters; else the
/// characters [`kept`] and `…`, at most [`SUMMARY_CHARACTERS`] in all.
fn cut(text: String) -> String {
    let kept = kept(&text);
    if text.chars().nth(kept).is_none() {
        return text;
    }
    let mut short: String = text.chars().take(kept).collect();
    short.push('…');
    short
}

/// The `https://github.com/` links written in `line`: Markdown
/// links with their label, and bare addresses labelled with themselves,
/// only from the part of the line its summary keeps ([`kept`]; 12.12
/// review). Any other link is left out (it stays plain text in the
/// summary).
pub(in crate::llama) fn links(line: &str) -> Vec<Link> {
    let line = visible(line);
    let kept = kept(&whole(&line));
    // The summary's text so far, to know where each link ends in it.
    let mut so_far = Plain::default();
    let mut found = Vec::new();
    for piece in pieces(&line) {
        match piece {
            Piece::Link { label, url } => {
                so_far.push(label);
                if so_far.count > kept {
                    return found;
                }
                if is_github(link_address(url)) {
                    found.push(Link {
                        label: plain(label),
                        url: link_address(url).to_owned(),
                    });
                }
            }
            Piece::Text(part) => {
                for chunk in part.split_inclusive(char::is_whitespace) {
                    so_far.push(chunk);
                    if so_far.count > kept {
                        return found;
                    }
                    let url = bare(chunk.trim_end());
                    if is_github(url) {
                        found.push(Link {
                            label: url.to_owned(),
                            url: url.to_owned(),
                        });
                    }
                }
            }
        }
    }
    found
}

/// A Markdown link's address `url`: its first word (a title may follow),
/// cleaned as a bare address is.
fn link_address(url: &str) -> &str {
    bare(url.split_whitespace().next().unwrap_or_default())
}

/// Whether `url` is under `https://github.com/`, with no white
/// space, control or invisible characters and no backslash in it.
pub(in crate::llama) fn is_github(url: &str) -> bool {
    url.len() > GITHUB.len()
        && url.starts_with(GITHUB)
        && !url.chars().any(|character| {
            character.is_whitespace()
                || character.is_control()
                || invisible(character)
                || character == '\\'
        })
}

/// `text` with backticks and `**` removed and white space made single
/// spaces, trimmed ([`Plain`]).
fn plain(text: &str) -> String {
    let mut plain = Plain::default();
    plain.push(text);
    plain.finish()
}

/// Plain text made a piece at a time, in one pass: backticks removed, then
/// each `**` (left to right), then white space made single spaces and
/// trimmed. Backticks go first, so that removing them cannot join two `*`
/// into a `**` that stays.
#[derive(Default)]
struct Plain {
    /// The text so far.
    text: String,
    /// How many characters `text` holds.
    count: usize,
    /// A `*` not yet written: a second one right after removes both.
    star: bool,
    /// White space not yet written: one space before the next character.
    space: bool,
}

impl Plain {
    /// Adds `raw`.
    fn push(&mut self, raw: &str) {
        for character in raw.chars() {
            match character {
                '`' => {}
                '*' => self.star = !self.star,
                _ => {
                    if std::mem::take(&mut self.star) {
                        self.write('*');
                    }
                    if character.is_whitespace() {
                        self.space = self.count > 0;
                    } else {
                        self.write(character);
                    }
                }
            }
        }
    }

    /// Writes `character`, after a space if one is waiting.
    fn write(&mut self, character: char) {
        if std::mem::take(&mut self.space) {
            self.text.push(' ');
            self.count += 1;
        }
        self.text.push(character);
        self.count += 1;
    }

    /// The text, with a last `*` still waiting written.
    fn finish(mut self) -> String {
        if self.star {
            self.write('*');
        }
        self.text
    }
}

/// `line` split into text and Markdown links.
fn pieces(line: &str) -> Vec<Piece<'_>> {
    let mut found = Vec::new();
    let mut rest = line;
    // One pass: a label holds no `]`, so it ends at the first `]` after
    // its `[`, and every `[` before that `]` shares its fate.
    while let Some(open) = rest.find('[') {
        let Some(close) = rest[open..].find(']').map(|at| open + at) else {
            break;
        };
        let after_label = &rest[close + 1..];
        let Some(from_url) = after_label.strip_prefix('(') else {
            found.push(Piece::Text(&rest[..=close]));
            rest = after_label;
            continue;
        };
        // No `)` left: no link can finish anywhere after this.
        let Some((url, after)) = from_url.split_once(')') else {
            break;
        };
        found.push(Piece::Text(&rest[..open]));
        found.push(Piece::Link {
            label: &rest[open + 1..close],
            url: url.trim(),
        });
        rest = after;
    }
    found.push(Piece::Text(rest));
    found
}

#[cfg(test)]
#[path = "notes-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "notes-answer-tests.rs"]
mod answer_tests;

#[cfg(test)]
#[path = "notes-kept-tests.rs"]
mod kept_tests;

#[cfg(test)]
#[path = "notes-query-tests.rs"]
mod query_tests;

#[cfg(test)]
#[path = "notes-read-tests.rs"]
mod read_tests;

#[cfg(test)]
#[path = "notes-summary-tests.rs"]
mod summary_tests;
