//! One install of a llama.cpp build into the program's own folder (S-13.4
//! to S-13.15, S-13.17), showing its progress (S-13.41).
//!
//! The steps, each logged as S-13.16 says: put back an interrupted install
//! (S-13.15); decide the backend from the one asked for, else the choice
//! the record remembers (S-13.6, S-13.19, S-13.20); ask GitHub for the
//! release (the one asked for, else the latest, S-13.4), pick the build
//! file (S-13.7, logging why an automatic choice stepped down); refuse a
//! large download that was not confirmed (S-13.10); download and check it
//! and, for a CUDA build, NVIDIA's libraries file (S-13.17); then unpack the build into the staging folder and the
//! libraries beside the program, in its own folder (OVERNIGHT-DECISIONS.md
//! 178); try it with `--version`, write the record there, and put it in
//! place. While the files download, the progress summary
//! says `Installing llama.cpp <tag> (<backend> build): <n>%`, and then
//! `Installing llama.cpp <tag>: <phase>`. A failure leaves the old install
//! as it was; once this run has begun downloading, it also removes the
//! download and staging folders, which before then may be another
//! install's (OVERNIGHT-DECISIONS.md 182).

use crate::llama as size;
use crate::llama as remember;
use crate::llama::Environment;
use crate::llama::fetch;
use crate::llama::fetch::Wanted;
use crate::llama::find as record;
use crate::llama::find::Platform;
use crate::llama::find::Record;
use crate::llama::github::Asset;
use crate::llama::github::GitHub;
use crate::llama::manage::Hold;
use crate::llama::manage::Job;
use crate::llama::place;
use crate::llama::place::Folders;
use crate::llama::unavailable_text;
use crate::llama::unpack::unpack;
use crate::llama::unpack::unpack_beside;
use crate::progress::Progress;
use crate::progress::Task;
use crate::system::hardware;
use crate::system::hardware::Hardware;
use std::fs;
use std::path::Path;
use std::path::PathBuf;
use std::time::Duration;
use std::time::SystemTime;
/// The folder, inside the download folder, that NVIDIA's libraries file
/// goes into.
const RUNTIME_FOLDER: &str = "cudart";

/// What an install is asked for: by the command (S-1.6) or the
/// automatic install (S-13.41).
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Request<'a> {
    /// The release asked for, such as `b12503`; `None` for the latest
    /// (S-13.4).
    pub(crate) tag: Option<&'a str>,
    /// The backend asked for, or `auto`; `None` for the remembered
    /// choice (S-13.19).
    pub(crate) backend: Option<&'a str>,
    /// Whether a download over 1 GB is allowed (S-13.10): confirmed, or
    /// the automatic install, which is never checked.
    pub(crate) large_allowed: bool,
    /// How the refusal of a large download names the confirmation: the
    /// command's option, or S-13.10's `confirm_large` for the routes
    /// (OVERNIGHT-DECISIONS.md 183).
    pub(crate) confirm_with: &'a str,
    /// The llama.cpp job that shows the install's steps (S-13.26), if any.
    pub(crate) job: Option<&'a Job>,
    /// The running Gateway's GitHub rate-limit hold, which a rate limit
    /// to this install's lookups starts too (S-13.9), if any.
    pub(crate) hold: Option<&'a Hold>,
}

/// What to install, and with what.
#[derive(Debug)]
pub(crate) struct Plan<'a> {
    /// GitHub, and the HTTP client.
    pub(crate) github: &'a GitHub,
    /// The install folder and its working folders.
    pub(crate) folders: &'a Folders,
    /// What is asked for.
    pub(crate) request: Request<'a>,
    /// What the look at the hardware found (S-13.5).
    pub(crate) hardware: &'a Hardware,
    /// This computer's system and processor.
    pub(crate) platform: Platform,
    /// Where to show progress.
    pub(crate) progress: &'a Progress,
    /// How long the new build's `--version` may take (S-13.13).
    pub(crate) version_limit: Duration,
}

/// Installs as `request` asks into `folders`, on a runtime of its own:
/// looks at the hardware first (S-13.5, logged as S-13.16 says), then
/// [`install`]s. The installed program, or why the install failed.
pub(crate) fn blocking(
    folders: &Folders,
    environment: &Environment,
    progress: &Progress,
    request: Request<'_>,
) -> Result<PathBuf, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("cannot start the download's async runtime ({error})"))?;
    let github = github(environment, &request)?;
    let looking = "looking at this computer's graphics hardware...";
    tracing::info!("{looking}");
    step(request.job, "hardware", looking.to_owned(), 0.0);
    let hardware = hardware::once(&environment.tools);
    tracing::debug!("graphics hardware: {hardware:?}");
    let plan = Plan {
        github: &github,
        folders,
        request,
        hardware: &hardware,
        platform: Platform::this(),
        progress,
        version_limit: place::VERSION_LIMIT,
    };
    runtime.block_on(install(&plan))
}

/// GitHub as `environment` says, starting `request`'s hold, if any, when
/// it rate limits a lookup (S-13.9, OVERNIGHT-DECISIONS.md 187).
pub(crate) fn github(environment: &Environment, request: &Request<'_>) -> Result<GitHub, String> {
    let github = GitHub::new(
        environment.github_api.as_deref(),
        environment.token.as_deref(),
    )?;
    Ok(match request.hold {
        Some(hold) => github.with_hold(hold.clone()),
        None => github,
    })
}

/// Installs as `plan` says; the installed program on success, the reason
/// otherwise. Its progress text ends with it, whichever way it ends (S-10.23). A
/// failure cleans up only what this run started (OVERNIGHT-DECISIONS.md
/// 182).
pub(crate) async fn install(plan: &Plan<'_>) -> Result<PathBuf, String> {
    let mut downloading = false;
    let installed = steps(plan, &mut downloading).await;
    if installed.is_err() && downloading {
        let _ = fs::remove_dir_all(&plan.folders.download);
        let _ = fs::remove_dir_all(&plan.folders.staging);
    }
    installed
}

/// Bytes as decimal megabytes with one decimal, for people.
pub(crate) fn megabytes(bytes: u64) -> String {
    let tenths = (bytes + 50_000) / 100_000;
    format!("{}.{}", tenths / 10, tenths % 10)
}

/// The summary while downloading: `n` percent done.
pub(crate) fn downloading_text(tag: &str, backend: &str, percent: u64) -> String {
    format!("Installing llama.cpp {tag} ({backend} build): {percent}%")
}

/// The summary after the download, in `phase`.
pub(crate) fn phase_text(tag: &str, phase: &str) -> String {
    format!("Installing llama.cpp {tag}: {phase}")
}

/// The whole number percentage of `done` out of `total` (0 without a
/// total), at most 100.
pub(crate) fn percent(done: u64, total: u64) -> u64 {
    if total == 0 {
        0
    } else {
        u64::try_from(u128::from(done) * 100 / u128::from(total))
            .unwrap_or(100)
            .min(100)
    }
}

/// Shows the install at `phase`, saying `message`, `progress` done, in
/// `job` when there is one (S-13.26).
fn step(job: Option<&Job>, phase: &str, message: String, progress: f64) {
    if let Some(job) = job {
        job.step(phase, message, progress);
    }
}

/// Says which build of release `tag` goes where (S-13.16).
fn announce(plan: &Plan<'_>, tag: &str, picked: &crate::llama::find::Picked<'_>) {
    let chosen = format!(
        "llama.cpp {tag} ({} build, {}, {} MB) into {}",
        picked.backend,
        picked.build.name,
        megabytes(picked.build.size),
        plan.folders.install.display()
    );
    tracing::info!("{chosen}");
    step(plan.request.job, "release", chosen, 0.0);
}

/// The published SHA-256 of `asset`, or S-13.11's refusal.
fn published_sha256(asset: &Asset) -> Result<String, String> {
    asset.sha256().ok_or_else(|| {
        format!(
            "no published SHA-256 for {}; not installing an unchecked build",
            asset.name
        )
    })
}

/// S-13.3's refusal (the owner's decision 620) of a file of release `tag`
/// listed at an address that is not GitHub's.
fn from_github(plan: &Plan<'_>, tag: &str, file: &Asset) -> Result<(), String> {
    if plan.github.trusts_file(&file.browser_download_url) {
        Ok(())
    } else {
        Err(format!(
            "release {tag} lists {} at {}, which is not one of GitHub's addresses",
            file.name, file.browser_download_url
        ))
    }
}

/// Puts back an interrupted install first (S-13.15); an error when that
/// fails, since installing now would remove the build waiting there.
fn repair_first(folders: &Folders) -> Result<(), String> {
    match place::repair(folders) {
        place::Repair::Nothing => Ok(()),
        place::Repair::Restored => {
            crate::llama::restored(folders);
            Ok(())
        }
        place::Repair::Failed(reason) => {
            crate::llama::not_restored(folders, &reason);
            Err(format!(
                "an earlier llama.cpp install in {} could not be put back ({reason}); not installing",
                folders.rollback.display()
            ))
        }
    }
}

/// Writes the install `record` into the `staging` folder; the reason when
/// it cannot.
fn write_record(staging: &Path, record: &Record) -> Result<(), String> {
    record::write(staging, record).map_err(|error| {
        format!(
            "cannot write the install record in {} ({error})",
            staging.display()
        )
    })
}

/// The install's steps; `downloading` is set once the first download
/// begins.
async fn steps(plan: &Plan<'_>, downloading: &mut bool) -> Result<PathBuf, String> {
    let folders = plan.folders;
    repair_first(folders)?;
    // The remembered choice is read after the repair, which may have put
    // the earlier install back (S-13.15).
    let decided = remember::decide(
        plan.request.backend,
        record::read(&folders.install).as_ref(),
        plan.hardware,
        plan.platform,
    )?;
    if let Some(why) = &decided.unavailable {
        tracing::info!("{why}");
        tracing::info!("{}", unavailable_text(&decided.backend_choice));
    }
    let release = plan.github.chosen_release(plan.request.tag).await?;
    let (picked, unavailable) = remember::pick(&release, &decided, plan.hardware, plan.platform)?;
    if let Some(why) = &picked.step_down {
        tracing::info!("{why}");
    }
    let (tag, backend) = (release.tag_name.as_str(), picked.backend);
    // Every checksum is known before anything is downloaded (S-13.11).
    let sha256 = published_sha256(picked.build)?;
    let runtime_sha256 = picked.runtime.map(published_sha256).transpose()?;
    // And every file is on GitHub's own hosts (S-13.3, decision 620).
    for file in std::iter::once(picked.build).chain(picked.runtime) {
        from_github(plan, tag, file)?;
    }
    announce(plan, tag, &picked);
    // Nothing is downloaded before the size check (S-13.10).
    size::check(
        &picked,
        plan.request.large_allowed,
        plan.request.confirm_with,
    )?;
    *downloading = true;
    // Dropped when the install ends, whichever way (S-10.23).
    let task = plan.progress.begin(downloading_text(tag, backend, 0));
    let total = size::download_bytes(&picked);
    let archive = download(
        plan,
        (tag, backend),
        (picked.build, &sha256),
        (&folders.download, 0, total),
        &task,
    )
    .await?;
    // NVIDIA's libraries file is downloaded and checked before anything
    // is unpacked (OVERNIGHT-DECISIONS.md 178), into a folder of its own
    // inside the download folder, which each download empties first.
    let runtime_archive = match (picked.runtime, &runtime_sha256) {
        (Some(runtime), Some(runtime_sha256)) => Some(
            download(
                plan,
                (tag, backend),
                (runtime, runtime_sha256),
                (
                    &folders.download.join(RUNTIME_FOLDER),
                    picked.build.size,
                    total,
                ),
                &task,
            )
            .await?,
        ),
        _ => None,
    };
    let phase = |name: &str, short: &str, progress: f64| {
        tracing::info!("{name}");
        task.say(phase_text(tag, name));
        step(plan.request.job, short, name.to_owned(), progress);
    };
    phase("unpacking", "unpacking", crate::llama::manage::UNPACKING);
    unpack(&archive, &folders.staging)?;
    let program = place::program_in(&folders.staging).ok_or("the build has no llama-server")?;
    if let Some(runtime_archive) = runtime_archive {
        let beside = program.parent().unwrap_or(&folders.staging);
        unpack_beside(&runtime_archive, beside)?;
    }
    let _ = fs::remove_dir_all(&folders.download);
    let (trying, placing) = (crate::llama::manage::TRYING, crate::llama::manage::PLACING);
    phase("trying the new llama-server", "trying", trying);
    place::try_version(&program, plan.version_limit)?;
    let relative = program
        .strip_prefix(&folders.staging)
        .map_err(|error| error.to_string())?
        .to_path_buf();
    let record = Record {
        tag: tag.to_owned(),
        backend: backend.to_owned(),
        asset: picked.build.name.clone(),
        sha256,
        size_bytes: picked.build.size,
        binary: record::with_slashes(&relative),
        installed_at: record::utc_seconds(SystemTime::now())?,
        backend_choice: Some(decided.backend_choice),
        backend_choice_unavailable: unavailable,
        runtime_asset: picked.runtime.map(|runtime| runtime.name.clone()),
        runtime_sha256,
    };
    write_record(&folders.staging, &record)?;
    phase("switching to the new build", "switching", placing);
    place::put_in_place(folders)?;
    let installed = folders.install.join(relative);
    tracing::info!("installed llama.cpp {tag} ({backend})");
    tracing::info!("installed: {}", installed.display());
    Ok(installed)
}

/// Downloads `file` (with its checksum) of release `tag` into `folder`
/// (emptied first), showing the progress of all the install's files:
/// `done` bytes before it, out of `total`.
async fn download(
    plan: &Plan<'_>,
    (tag, backend): (&str, &str),
    (file, sha256): (&Asset, &str),
    (folder, done, total): (&Path, u64, u64),
    task: &Task,
) -> Result<PathBuf, String> {
    let message = format!("downloading {} ({} MB)", file.name, megabytes(file.size));
    tracing::info!("{message}");
    let mut logged = percent(done, total) / 10;
    let mut on_progress = |now: u64, _: u64| {
        let percent = percent(done + now, total);
        let fraction = crate::llama::manage::downloading(done + now, total);
        step(plan.request.job, "downloading", message.clone(), fraction);
        task.say(downloading_text(tag, backend, percent));
        if percent / 10 > logged {
            logged = percent / 10;
            tracing::info!("downloading: {}%", logged * 10);
        }
    };
    let wanted = Wanted {
        tag,
        asset: file,
        sha256,
    };
    fetch::download(plan.github.client(), wanted, folder, &mut on_progress).await
}

#[cfg(test)]
#[path = "install-tests.rs"]
mod tests;
