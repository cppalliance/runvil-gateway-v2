//! What one job does, on a thread of its own with its own async runtime, as
//! a load's download does ([`crate::download`], whose parts it reuses):
//! the repo's file list is read, the version's files and the
//! projector picked, the bytes still to fetch worked out
//! from the copies in the models folder and the unfinished
//! `.part` files, and the free space checked. Then any mark of the
//! version is removed and the missing files fetched one after
//! another, model files first and the projector last,
//! with resuming and checksums; a file another job is writing (two
//! versions of a repo share its projector) is waited for, then used when
//! it has come. Last, the record is written and the job ends
//! `done` with the model it became, and the library is brought
//! up to date with the disk.
//!
//! A cancel stops the fetching at once (the unfinished file stays, so the
//! next download resumes it, S-18.4) and writes the version's mark; a
//! failure ends the job `failed` with its reasons and removes the mark. A
//! version whose checksum fails gets no record, so it never becomes a
//! model.

use crate::download::CANCELLED;
use crate::downloads::job::Job;
use crate::downloads::job::Jobs;
use crate::downloads::job::Status;
use crate::library::Library;
use crate::library::found;
use crate::settings::LocalModel;
use gateway_hf::{
    Advice, Copies, HfSource, Hub, RepoFile, Wanted, fetch_file, inside, list_repo, part_path,
    projector as pick_projector, remove_download_mark, version_files, write_download_mark,
    write_download_record,
};
use gateway_platform::free_space;
use std::cell::OnceCell;
use std::fmt;
use std::fs;
use std::panic::AssertUnwindSafe;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Arc;
/// Bytes in a GB (10⁹), for the free-space message.
const GB: f64 = 1_000_000_000.0;

/// How often a job looks again at a file another job is writing.
const CLAIM_PAUSE: std::time::Duration = std::time::Duration::from_millis(200);

/// What a job needs besides itself. Its `Debug` never shows the token.
#[derive(Clone)]
pub(crate) struct Work {
    /// The models folder.
    pub(crate) models_dir: PathBuf,
    /// `[hf] base_url`.
    pub(crate) base_url: String,
    /// The token the download uses, if any.
    pub(crate) token: Option<String>,
    /// The advice ending a refusal of access: the header's for a caller's
    /// own token.
    pub(crate) advice: Advice,
    /// `mmproj` as sent.
    pub(crate) mmproj: Option<bool>,
    /// The `[[local_model]]` entries, for the model a job becomes.
    pub(crate) local_models: Arc<Vec<LocalModel>>,
    /// The library, brought up to date with the disk when a job has
    /// ended done; set by the manager for each job.
    pub(crate) library: Option<Arc<Library>>,
}

impl fmt::Debug for Work {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Work")
            .field("models_dir", &self.models_dir)
            .field("base_url", &self.base_url)
            .field("token", &self.token.as_ref().map(|_| "<hidden>"))
            .field("mmproj", &self.mmproj)
            .finish_non_exhaustive()
    }
}

impl Work {
    /// Hugging Face for this download: a token it refuses is dropped for
    /// the rest of the download, and a refusal of access ends
    /// with the work's advice.
    fn hub(&self) -> Result<Hub, String> {
        Ok(Hub::new(&self.base_url, self.token.as_deref())
            .map_err(|e| e.to_string())?
            .retrying_for_download()
            .advising(self.advice))
    }
}

/// Starts `job` on a thread of its own; it ends `failed` when the thread
/// cannot be started.
pub(crate) fn spawn(job: &Arc<Job>, work: Work, jobs: Jobs) {
    let running = Arc::clone(job);
    let started = std::thread::Builder::new()
        .name("download".to_owned())
        .spawn(move || guarded(&running, || run(&running, &work, &jobs)));
    if let Err(error) = started {
        job.end(Status::Failed(format!(
            "cannot start the download ({error})"
        )));
        job.finished();
    }
}

/// Runs `work` for `job`; should it panic (a bug), the job ends `failed`
/// and its thread counts as ended instead of the job running for ever. The
/// files it was writing are let go as the panic unwinds.
pub(crate) fn guarded(job: &Job, work: impl FnOnce()) {
    if let Err(panic) = std::panic::catch_unwind(AssertUnwindSafe(work)) {
        let why = panic
            .downcast_ref::<&str>()
            .map(|text| (*text).to_owned())
            .or_else(|| panic.downcast_ref::<String>().cloned())
            .unwrap_or_default();
        tracing::error!("download {} of {} stopped: {why}", job.id, job.source);
        job.end(Status::Failed(format!(
            "the download stopped unexpectedly: {why}"
        )));
        job.finished();
    }
}

/// How the fetching ended when it did not bring every file.
enum Stopped {
    /// A cancel.
    Cancelled,
    /// A failure, with its reasons.
    Failed(String),
}

/// The job's work, on its thread, to its end.
fn run(job: &Job, work: &Work, jobs: &Jobs) {
    let source = &job.parsed;
    let repo_dir = work.models_dir.join(source.org()).join(source.repo());
    let picked = OnceCell::new();
    let ended = match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime.block_on(async {
            tokio::select! {
                fetched = fetch_all(job, work, jobs, &picked) => fetched.map_err(|reason| {
                    // A cancel noticed at a file's placing.
                    if reason == CANCELLED {
                        Stopped::Cancelled
                    } else {
                        Stopped::Failed(reason)
                    }
                }),
                () = job.cancelled() => Err(Stopped::Cancelled),
            }
        }),
        Err(error) => Err(Stopped::Failed(format!(
            "cannot start the download's async runtime ({error})"
        ))),
    };
    let status = match ended {
        Ok(()) => Status::Done(model_name(job, work)),
        Err(Stopped::Failed(reason)) => Status::Failed(reason),
        Err(Stopped::Cancelled) => Status::Cancelled,
    };
    let finished_done = matches!(status, Status::Done(_));
    let cancelled = status == Status::Cancelled || !job.end(status);
    if cancelled {
        let files: &[RepoFile] = picked.get().map_or(&[], Vec::as_slice);
        write_download_mark(&repo_dir, &source.repo_name(), source.quant(), files);
        tracing::info!("download {} of {} was cancelled", job.id, job.source);
    } else {
        remove_download_mark(&repo_dir, source.quant());
    }
    job.finished();
    // The new model joins the library at once, after the job
    // counts as ended, so a stop never waits for the disk.
    if finished_done
        && !cancelled
        && let Some(library) = &work.library
    {
        library.update_now();
    }
}

/// The model a finished job became: the `[[local_model]]` entry
/// whose `source` is exactly the job's, else the version found on disk,
/// named `org/repo:QUANT` as its record spells it.
fn model_name(job: &Job, work: &Work) -> String {
    if let Some(model) = work
        .local_models
        .iter()
        .find(|model| model.source == job.source)
    {
        return model.name.clone();
    }
    let source = &job.parsed;
    found::version(
        &work.models_dir,
        None,
        source.org(),
        source.repo(),
        source.quant(),
    )
    .map_or_else(
        || format!("{}:{}", source.repo_name(), source.quant()),
        |version| version.name(),
    )
}

/// The projector the download brings: none with `mmproj`
/// `false`; else the repo's, when it has one; with `true` a repo without
/// one fails the job.
pub(crate) fn chosen_projector(
    files: &[RepoFile],
    mmproj: Option<bool>,
) -> Result<Option<RepoFile>, String> {
    match mmproj {
        Some(false) => Ok(None),
        Some(true) => pick_projector(files)
            .cloned()
            .map(Some)
            .ok_or_else(|| "mmproj is true but the repo has no mmproj file".to_owned()),
        None => Ok(pick_projector(files).cloned()),
    }
}

/// The free-space refusal when `free` bytes are fewer than the
/// `need` bytes still to fetch of `repo` into `folder`.
pub(crate) fn space_refusal(repo: &str, need: u64, folder: &Path, free: u64) -> Option<String> {
    #[expect(
        clippy::cast_precision_loss,
        reason = "sizes are far below 2^53 bytes, where the conversion is exact"
    )]
    let gb = |bytes: u64| bytes as f64 / GB;
    (free < need).then(|| {
        format!(
            "Not enough disk space to download {repo}: need about {:.1} GB free in {}, but only {:.1} GB is available. Free up space and try again.",
            gb(need),
            folder.display(),
            gb(free)
        )
    })
}

/// The length of `target`'s `.part` file of a `size`-byte file, which the
/// fetch picks up from; 0 for one longer than `size`, which the fetch
/// deletes and starts over.
pub(crate) fn part_length(target: &Path, size: u64) -> u64 {
    fs::metadata(part_path(target)).map_or(0, |meta| if meta.len() > size { 0 } else { meta.len() })
}

/// Brings every file of the job's version into the models folder; `picked`
/// is given the version's own files once they are known.
async fn fetch_all(
    job: &Job,
    work: &Work,
    jobs: &Jobs,
    picked: &OnceCell<Vec<RepoFile>>,
) -> Result<(), String> {
    let source: &HfSource = &job.parsed;
    let repo = source.repo_name();
    let hub = work.hub()?;
    let listed = list_repo(&hub, source.org(), source.repo())
        .await
        .map_err(|error| error.with_advice(hub.advice()))?;
    let version = version_files(&listed, source.quant()).map_err(|e| e.to_string())?;
    let projector = chosen_projector(&listed, work.mmproj)?;
    let _ = picked.set(version.clone());
    let repo_dir = work.models_dir.join(source.org()).join(source.repo());
    let copies = Copies::read(&repo_dir);
    let files: Vec<&RepoFile> = version.iter().chain(projector.as_ref()).collect();
    // What each file has on the computer: all of it with a counted copy,
    // else its unfinished file, which will resume.
    let mut have: Vec<Option<u64>> = files
        .iter()
        .map(|file| {
            (!copies.counted(file)).then(|| part_length(&inside(&repo_dir, &file.path), file.size))
        })
        .collect();
    let total = files
        .iter()
        .fold(0u64, |sum, file| sum.saturating_add(file.size));
    let on_disk = |have: &[Option<u64>]| {
        files.iter().zip(have).fold(0u64, |sum, (file, part)| {
            sum.saturating_add(part.unwrap_or(file.size))
        })
    };
    let need = files.iter().zip(&have).fold(0u64, |sum, (file, part)| {
        sum.saturating_add(part.map_or(0, |part| file.size - part))
    });
    job.set_sizes(on_disk(&have), total);
    if let Some(free) = free_space(&work.models_dir) {
        let folder =
            std::path::absolute(&work.models_dir).unwrap_or_else(|_| work.models_dir.clone());
        if let Some(refusal) = space_refusal(&repo, need, &folder, free) {
            return Err(refusal);
        }
    }
    remove_download_mark(&repo_dir, source.quant());
    // The commit point is the placing of the last file fetched:
    // checked, it is placed only if no cancel came first, and from then on
    // a cancel is too late. With nothing to fetch, it is the record.
    let last = have.iter().rposition(Option::is_some);
    for (at, file) in files.iter().enumerate() {
        if have.get(at).copied().flatten().is_none() {
            continue;
        }
        let target = inside(&repo_dir, &file.path);
        // One job at a time writes a file (two versions share the
        // projector); the other may have brought it meanwhile.
        let _writing = loop {
            if let Some(writing) = jobs.claim(&target) {
                break writing;
            }
            tokio::time::sleep(CLAIM_PAUSE).await;
        };
        if Copies::read(&repo_dir).counted(file) {
            if let Some(slot) = have.get_mut(at) {
                *slot = None;
            }
            job.set_done(on_disk(&have));
            continue;
        }
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder)
                .map_err(|error| format!("saving {}: {error}", folder.display()))?;
        }
        let wanted = Wanted {
            repo: &repo,
            file,
            target: &target,
        };
        let others = {
            let mut without = have.clone();
            if let Some(slot) = without.get_mut(at) {
                *slot = Some(0);
            }
            on_disk(&without)
        };
        let place = || {
            if Some(at) == last {
                job.commit()
            } else {
                job.is_running()
            }
        };
        fetch_file(
            &hub,
            wanted,
            &mut |bytes| job.set_done(others.saturating_add(bytes)),
            &place,
        )
        .await
        .map_err(|err| map_fetch_error(&err))?;
        if let Some(slot) = have.get_mut(at) {
            *slot = None;
        }
        job.set_done(on_disk(&have));
    }
    if !job.commit() {
        return Err(CANCELLED.to_owned());
    }
    write_download_record(&repo_dir, source.quant(), &version, projector.as_ref());
    Ok(())
}

fn map_fetch_error(err: &gateway_hf::HfError) -> String {
    if err.is_cancelled() {
        CANCELLED.to_owned()
    } else {
        err.to_string()
    }
}
