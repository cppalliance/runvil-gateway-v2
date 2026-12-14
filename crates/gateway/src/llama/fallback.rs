//! The processor fallback (S-13.35 to S-13.40): when the Gateway's own
//! automatic Vulkan build with automatic placement crashes hard while a
//! model server starts, the start is replayed once on the processor, from a
//! copy of the install without the graphics libraries (`copy`); the model
//! keeps running there until it is unloaded (S-13.39), and its load report
//! says `cpu_fallback` (S-13.40). Leftover copies are removed at start-up
//! (`leftovers`, S-1.16).
//!
//! S-12.5's Vulkan reading is not built yet (feature 13), so its outcome
//! counts as "other" (OVERNIGHT-DECISIONS.md 166): no load is suspect, a
//! start on the card has S-13.36's limits for that outcome, a stall is
//! never replayed and no load starts on the processor at once
//! (`vulkan_startup_stall` and `vulkan_no_device` never happen yet). The
//! retries before a replay (S-15.25, S-12.43, S-12.38), projectors and
//! helper models on the processor, and the model's own placement settings
//! other than `gpu_layers` (S-11, S-12) come with those features: the rule
//! (`when`) takes them once they exist.

use crate::llama::children as identity;
use crate::llama::find as record;
use crate::llama::find::Source;
use crate::llama::load;
use crate::llama::models::Models;
use crate::llama::server;
use crate::llama::server::Launch;
use crate::llama::server::Started;
use std::ffi::OsString;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
/// Where the program in use came from (S-13.22), shared with
/// [`super::manage::Manage`], which notes it at each look.
pub(crate) type SharedSource = Arc<Mutex<Option<Source>>>;

/// S-13.37's warning, logged before a replay (S-13.40).
pub(crate) const WARNING: &str = "The auto-selected Vulkan build hard-crashed (stopped making progress) during startup; retrying once with llama.cpp devices disabled";

/// S-13.39's failure when a kept fallback's copy cannot be made again.
pub(crate) const NOT_AGAIN: &str = "The earlier processor fallback could not be set up again; reinstall the Gateway's llama.cpp (runvil-gateway --install-llama-cpp) to repair it.";

/// S-13.37's reason when a start on the card showed no loading progress
/// for its window.
pub(crate) const NO_PROGRESS: &str = "no loading progress";

/// S-13.37's reason when a start on the card reached its total limit.
pub(crate) const STARTUP_LIMIT: &str = "startup time limit reached";

/// The message of a start ended by its time limits for `why`
/// ([`NO_PROGRESS`] or [`STARTUP_LIMIT`]): for a start `on_card` of a load
/// that may fall back, S-13.37's, else `generic` (S-1.11). `Last output:`
/// and the last lines follow.
pub(crate) fn limit_message(on_card: bool, name: &str, why: &str, generic: String) -> String {
    if !on_card {
        return generic;
    }
    format!(
        "model \"{name}\": llama-server did not finish starting on the auto-selected Vulkan build ({why}). If this keeps happening, switch llama.cpp to the processor-only build (from the Settings page, or runvil-gateway --install-llama-cpp --backend cpu) to run models without the Vulkan driver."
    )
}

/// Why a model runs on the processor (S-13.40).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reason {
    /// Its start on the card crashed hard.
    StartupCrash,
    /// Its start on the card stopped making progress after a suspect
    /// reading (needs S-12.5).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "needs S-12.5's reading (feature 13)")
    )]
    StartupStall,
    /// The Vulkan reading found no device (needs S-12.5).
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "needs S-12.5's reading (feature 13)")
    )]
    NoDevice,
}

impl Reason {
    /// Its name in the load report (S-13.40).
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::StartupCrash => "vulkan_startup_crash",
            Self::StartupStall => "vulkan_startup_stall",
            Self::NoDevice => "vulkan_no_device",
        }
    }
}

/// What the fallback needs; one per Gateway.
#[derive(Debug, Clone, Default)]
pub(crate) struct Fallback {
    /// `<home>/.runvil/runtime`, where the copies go (S-13.38).
    runtime_dir: PathBuf,
    /// The program's own llama.cpp folder, holding its record (S-13.2).
    install_dir: PathBuf,
    /// Where the program in use came from.
    source: SharedSource,
}

impl Fallback {
    /// Copies into `runtime_dir`, the own install in `install_dir`, the
    /// program's source as `source` says.
    pub(crate) fn new(runtime_dir: PathBuf, install_dir: PathBuf, source: SharedSource) -> Self {
        Self {
            runtime_dir,
            install_dir,
            source,
        }
    }

    /// Whether a load with the program `program` and `placement` may fall
    /// back (S-13.35): the program's own install (`own`), a Vulkan build
    /// (S-12.1) whose record counts as automatic (S-13.19, S-13.20), and
    /// automatic placement.
    pub(crate) fn may(&self, program: &Path, placement: &self::Placement<'_>) -> bool {
        let source = *self.source.lock().unwrap_or_else(PoisonError::into_inner);
        source == Some(Source::Own)
            && gateway_platform::ggml_backend(program) == "vulkan"
            && record::read(&self.install_dir).is_some_and(|record| self::automatic(&record))
            && self::automatic_placement(placement)
    }

    /// Starts the model server of `launch` (S-1.7), on the processor
    /// straight away when the model kept a fallback (S-13.39), else on the
    /// card and, after a hard crash, replayed once on the processor
    /// (S-13.37, S-13.38). The model's kept fallback is set or forgotten.
    pub(crate) async fn start(
        &self,
        launch: &Launch<'_>,
        models: &Models,
    ) -> Result<Started, String> {
        let name = launch.name;
        let placement =
            self::Placement::of_load(launch.gpu_layers, launch.options, &self::gateway_env);
        if !self.may(launch.program, &placement) {
            models.forget_fallback(name);
            return server::start(launch, models).await;
        }
        if let Some(reason) = models.kept_fallback(name) {
            let Ok(copy) = self::make(&self.runtime_dir, launch.program) else {
                models.forget_fallback(name);
                return Err(NOT_AGAIN.to_owned());
            };
            tracing::warn!(
                "model \"{name}\": starting on the processor again ({})",
                reason.name()
            );
            return on_processor(launch, copy, models, reason).await;
        }
        let exit = OnceLock::new();
        let card = Launch {
            limits: self::for_card(
                self::NOT_READ,
                true,
                launch.limits,
                load::bytes_total(launch.file, None),
            ),
            card: Some(&exit),
            ..launch.clone()
        };
        let failed = match server::start(&card, models).await {
            Ok(started) => return Ok(started),
            Err(failed) => failed,
        };
        let crashed = exit.get().copied().is_some_and(status_is_hard_crash);
        if !crashed || models.is_cancelled(name) || models.is_stopping() {
            return Err(failed);
        }
        tracing::warn!("model \"{name}\": {WARNING}");
        match self::make(&self.runtime_dir, launch.program) {
            Ok(copy) => on_processor(launch, copy, models, Reason::StartupCrash).await,
            Err(why) => {
                tracing::warn!("model \"{name}\": no processor-only copy, so no replay ({why})");
                Err(failed)
            }
        }
    }
}

/// Starts `launch` on the processor from `copy` with S-1.11's limits;
/// on success the model keeps `reason` (S-13.39).
async fn on_processor(
    launch: &Launch<'_>,
    copy: self::Copy,
    models: &Models,
    reason: Reason,
) -> Result<Started, String> {
    let copy = Arc::new(copy);
    let replay = Launch {
        program: copy.program(),
        copy: Some(Arc::clone(&copy)),
        card: None,
        ..launch.clone()
    };
    let started = server::start(&replay, models).await;
    match &started {
        Ok(_) => models.fell_back(launch.name, reason),
        Err(_) => models.forget_fallback(launch.name),
    }
    started
}

/// Whether `status` is a hard crash (S-13.37).
fn status_is_hard_crash(status: ExitStatus) -> bool {
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&status);
    #[cfg(not(unix))]
    let signal = None;
    self::hard_crash(status.code(), signal)
}

/// The options of a replay on the processor (S-13.38): `args` without
/// the placement options (`--fit`, the layer counts) when `on_processor`,
/// then `--gpu-layers 0 --fit off --device none`; else `args` as they are.
pub(crate) fn processor_options(on_processor: bool, args: Vec<OsString>) -> Vec<OsString> {
    const PLACEMENT: [&str; 4] = ["--fit", "-ngl", "--gpu-layers", "--n-gpu-layers"];
    if !on_processor {
        return args;
    }
    let mut kept = Vec::with_capacity(args.len() + 6);
    let mut words = args.into_iter();
    while let Some(word) = words.next() {
        if PLACEMENT.iter().any(|option| word == *option) {
            words.next();
            continue;
        }
        kept.push(word);
    }
    for word in ["--gpu-layers", "0", "--fit", "off", "--device", "none"] {
        kept.push(word.into());
    }
    kept
}

use std::fs;
use std::io;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::Duration;
use std::time::Instant;
/// The owner file's name.
pub(crate) const OWNER_FILE: &str = "runvil-gateway-owner.pid";

/// The start of a copy's folder name.
pub(crate) const PREFIX: &str = "llama-cpu-";

/// How long a removal is retried while Windows still holds the files of a
/// model server that has just exited (S-13.38, S-1.16).
pub(crate) const REMOVE_RETRY: Duration = Duration::from_secs(3);

/// llama.cpp's graphics libraries: `ggml-` (or `libggml-`) and one of
/// these (S-13.38).
const GRAPHICS: [&str; 9] = [
    "cann", "cuda", "hip", "metal", "musa", "opencl", "sycl", "virtgpu", "vulkan",
];

/// A processor-only copy, removed (once) when dropped or asked.
#[derive(Debug)]
pub(crate) struct Copy {
    folder: PathBuf,
    program: PathBuf,
    removed: AtomicBool,
}

impl Copy {
    /// The copy's program.
    pub(crate) fn program(&self) -> &Path {
        &self.program
    }

    /// Removes the folder, retried for 3 seconds, the owner file last; a
    /// second call does nothing. A folder that cannot be removed is left
    /// for the next start (S-1.16).
    pub(crate) fn remove(&self) {
        if self.removed.swap(true, Ordering::Relaxed) {
            return;
        }
        if let Err(error) = remove_folder(&self.folder, REMOVE_RETRY) {
            tracing::warn!(
                "cannot remove the processor-only copy {} ({error}); the next start removes it",
                self.folder.display()
            );
        }
    }
}

impl Drop for Copy {
    fn drop(&mut self) {
        self.remove();
    }
}

/// Removes `copy`, if there is one.
pub(crate) fn remove_if(copy: Option<&Copy>) {
    if let Some(copy) = copy {
        copy.remove();
    }
}

/// Whether the lower-case file `name` is a shared library (S-13.38).
fn is_library(name: &str) -> bool {
    Path::new(name)
        .extension()
        .is_some_and(|extension| extension == "dll" || extension == "dylib")
        || name.contains(".so")
}

/// The lower-case `name` without a leading `lib` before `ggml-`.
fn ggml_name(name: &str) -> &str {
    name.strip_prefix("lib")
        .filter(|rest| rest.starts_with("ggml-"))
        .unwrap_or(name)
}

/// Whether the lower-case library `name` is a graphics one.
fn is_graphics(name: &str) -> bool {
    ggml_name(name)
        .strip_prefix("ggml-")
        .is_some_and(|rest| GRAPHICS.iter().any(|library| rest.starts_with(library)))
}

/// Whether the lower-case library `name` is the processor one.
fn is_processor(name: &str) -> bool {
    ggml_name(name).starts_with("ggml-cpu")
}

/// A hard link of `from` at `to`, else a copy.
fn link(from: &Path, to: &Path) -> io::Result<()> {
    fs::hard_link(from, to).or_else(|_| fs::copy(from, to).map(|_| ()))
}

/// `context` and `error` as one reason.
fn reason(context: &str, path: &Path, error: &io::Error) -> String {
    format!("{context} {}: {error}", path.display())
}

/// A new, empty copy folder in `runtime_dir`, never one that exists.
fn new_folder(runtime_dir: &Path) -> Result<PathBuf, String> {
    fs::create_dir_all(runtime_dir).map_err(|error| reason("cannot make", runtime_dir, &error))?;
    let mut last = String::new();
    for _ in 0..5 {
        let key = crate::settings::new_key().map_err(|error| error.to_string())?;
        let folder = runtime_dir.join(format!("{PREFIX}{}", key.get(..16).unwrap_or(&key)));
        match fs::create_dir(&folder) {
            Ok(()) => return Ok(folder),
            Err(error) => last = reason("cannot make", &folder, &error),
        }
    }
    Err(last)
}

/// Makes a processor-only copy of the install of `program` in
/// `runtime_dir` (S-13.38). Without a processor library the folder is
/// removed and the reason given.
pub(crate) fn make(runtime_dir: &Path, program: &Path) -> Result<Copy, String> {
    let (Some(source), Some(program_name)) = (program.parent(), program.file_name()) else {
        return Err(format!(
            "{} names no program in a folder",
            program.display()
        ));
    };
    let folder = new_folder(runtime_dir)?;
    let copy = Copy {
        program: folder.join(program_name),
        folder,
        removed: AtomicBool::new(false),
    };
    let owner = copy.folder.join(OWNER_FILE);
    fs::write(&owner, std::process::id().to_string())
        .map_err(|error| reason("cannot write", &owner, &error))?;
    link(program, &copy.program).map_err(|error| reason("cannot link", program, &error))?;
    let entries = fs::read_dir(source).map_err(|error| reason("cannot read", source, &error))?;
    let mut processor = false;
    for entry in entries {
        let entry = entry.map_err(|error| reason("cannot read", source, &error))?;
        let name = entry.file_name();
        let lower = name.to_string_lossy().to_lowercase();
        let is_file = entry.file_type().is_ok_and(|kind| kind.is_file());
        if !is_file || name == program_name || !is_library(&lower) || is_graphics(&lower) {
            continue;
        }
        processor |= is_processor(&lower);
        let from = entry.path();
        link(&from, &copy.folder.join(&name))
            .map_err(|error| reason("cannot link", &from, &error))?;
    }
    if !processor {
        return Err(format!(
            "{} holds no processor library (ggml-cpu)",
            source.display()
        ));
    }
    Ok(copy)
}

/// Removes `folder` (a copy), the owner file last, retrying for `retry`
/// while a file is still held. A folder already gone counts as removed.
pub(crate) fn remove_folder(folder: &Path, retry: Duration) -> io::Result<()> {
    let deadline = Instant::now() + retry;
    loop {
        match remove_once(folder) {
            Ok(()) => return Ok(()),
            Err(error) if Instant::now() >= deadline => return Err(error),
            Err(_) => thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Whether `meta` (read without following links) is a link: a symbolic
/// link, a junction or any other reparse point.
fn is_link(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        /// `FILE_ATTRIBUTE_REPARSE_POINT`.
        const REPARSE_POINT: u32 = 0x400;
        if meta.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    meta.file_type().is_symlink()
}

/// Removes the link at `path` itself, never what it points to (a link to
/// a folder is removed as a folder on Windows).
fn remove_link(path: &Path) -> io::Result<()> {
    fs::remove_dir(path).or_else(|_| fs::remove_file(path))
}

/// One try of [`remove_folder`]. A `folder` that is itself a link loses
/// only the link, checked before each try.
fn remove_once(folder: &Path) -> io::Result<()> {
    match fs::symlink_metadata(folder) {
        Ok(meta) if is_link(&meta) => return remove_link(folder),
        Ok(_) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    }
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        if entry.file_name() == OWNER_FILE {
            continue;
        }
        let path = entry.path();
        let meta = fs::symlink_metadata(&path)?;
        if is_link(&meta) {
            remove_link(&path)?;
        } else if meta.is_dir() {
            fs::remove_dir_all(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    match fs::remove_file(folder.join(OWNER_FILE)) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    fs::remove_dir(folder)
}

use std::io::Read as _;
/// Whether `name` is a copy's folder name: `llama-cpu-<16 hex digits>`.
pub(crate) fn is_copy_name(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|hex| hex.len() == 16 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// The most of an owner file that is read.
const OWNER_LIMIT: u64 = 64;

/// The process id the owner file in `folder` names, if it names one; only
/// its first 64 bytes are read.
pub(crate) fn owner(folder: &Path) -> Option<u32> {
    let mut text = String::new();
    fs::File::open(folder.join(OWNER_FILE))
        .ok()?
        .take(OWNER_LIMIT)
        .read_to_string(&mut text)
        .ok()?;
    text.trim().parse().ok()
}

/// Removes every leftover copy in `runtime_dir` whose owner is no longer
/// running; `after_stopping` (S-1.15 stopped a model server) retries each
/// removal for 3 seconds. How many were removed.
pub(crate) fn remove(runtime_dir: &Path, after_stopping: bool) -> usize {
    remove_with(runtime_dir, after_stopping, identity::is_running)
}

/// [`remove`], with `running` telling whether a process id is running.
fn remove_with(runtime_dir: &Path, after_stopping: bool, running: impl Fn(u32) -> bool) -> usize {
    let Ok(entries) = fs::read_dir(runtime_dir) else {
        return 0;
    };
    let retry = if after_stopping {
        REMOVE_RETRY
    } else {
        Duration::ZERO
    };
    let mut removed = 0;
    for entry in entries.filter_map(Result::ok) {
        // A link (a junction, say) is never followed.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        if !is_folder || !is_copy_name(&entry.file_name().to_string_lossy()) {
            continue;
        }
        let folder = entry.path();
        if owner(&folder).is_none_or(&running) {
            continue;
        }
        match remove_folder(&folder, retry) {
            Ok(()) => removed += 1,
            Err(error) => tracing::warn!(
                "cannot remove the leftover processor-only copy {} ({error}); the next start tries again",
                folder.display()
            ),
        }
    }
    if removed > 0 {
        tracing::info!("removed {removed} leftover processor-only llama.cpp copy(ies)");
    }
    removed
}

use crate::llama::server::Limits;
/// The outcome of the Vulkan reading (S-12.5, S-13.36).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "S-12.5's reading is feature 13")
)]
pub(crate) enum Reading {
    /// At least one device found.
    Devices,
    /// It ran and found none.
    NoDevice,
    /// No answer within 15 seconds.
    Timeout,
    /// It died of a fault.
    Crashed,
    /// Any other failure.
    Error,
}

/// The reading while S-12.5 is not built: "other" (OVERNIGHT-DECISIONS.md
/// 166).
pub(crate) const NOT_READ: Reading = Reading::Error;

impl Reading {
    /// Whether the load is suspect after it (S-13.36).
    fn suspect(self) -> bool {
        matches!(self, Self::Timeout | Self::Crashed)
    }
}

/// A GiB.
const GIB: u128 = 1 << 30;

/// `seconds` for each GiB of `bytes`.
fn per_gib(seconds: u64, bytes: u64) -> Duration {
    let millis = u128::from(seconds) * 1000 * u128::from(bytes) / GIB;
    Duration::from_millis(u64::try_from(millis).unwrap_or(u64::MAX))
}

/// The limits of a start on the card (`first` for the load's first one)
/// after `reading`, with S-1.11's `limits` (W and T) and a model file of
/// `model_bytes` (S-13.36). After a suspect reading the first start's
/// window is the smaller of W and 300 s, later ones W, and the total the
/// larger of the window and 60 s per GiB; after any other outcome the
/// window is W and the total the larger of 3 × W and 180 s per GiB. The
/// total never exceeds T.
pub(crate) fn for_card(reading: Reading, first: bool, limits: Limits, model_bytes: u64) -> Limits {
    let (stall, total) = if reading.suspect() {
        let window = if first {
            limits.stall.min(Duration::from_secs(300))
        } else {
            limits.stall
        };
        (window, window.max(per_gib(60, model_bytes)))
    } else {
        let three = limits.stall.saturating_mul(3);
        (limits.stall, three.max(per_gib(180, model_bytes)))
    };
    Limits {
        stall,
        max: total.min(limits.max),
    }
}

use crate::llama::find::Record;
use crate::llama::options::LoadOptions;
use crate::settings::same_variable;
/// llama.cpp's options that place a model by hand (S-13.35).
const OPTIONS: [&str; 31] = [
    "-sm",
    "--split-mode",
    "-ts",
    "--tensor-split",
    "-ngl",
    "--gpu-layers",
    "--n-gpu-layers",
    "-fit",
    "--fit",
    "-ncmoe",
    "--n-cpu-moe",
    "-cmoe",
    "--cpu-moe",
    "--device",
    "-dev",
    "--main-gpu",
    "-mg",
    "-ot",
    "--override-tensor",
    "-otd",
    "--override-tensor-draft",
    "--spec-draft-override-tensor",
    "--spec-draft-device",
    "-devd",
    "--device-draft",
    "--spec-draft-ngl",
    "-ngld",
    "--gpu-layers-draft",
    "--n-gpu-layers-draft",
    "--mmproj-offload",
    "--no-mmproj-offload",
];

/// llama.cpp's variables that place a model by hand (S-13.35).
const VARIABLES: [&str; 14] = [
    "LLAMA_ARG_CPU_MOE",
    "LLAMA_ARG_N_CPU_MOE",
    "LLAMA_ARG_N_GPU_LAYERS",
    "LLAMA_ARG_TENSOR_SPLIT",
    "LLAMA_ARG_FIT",
    "LLAMA_ARG_FIT_TARGET",
    "LLAMA_ARG_FIT_CTX",
    "LLAMA_ARG_DEVICE",
    "LLAMA_ARG_MAIN_GPU",
    "LLAMA_ARG_SPLIT_MODE",
    "LLAMA_ARG_OVERRIDE_TENSOR",
    "LLAMA_ARG_N_GPU_LAYERS_DRAFT",
    "LLAMA_ARG_MMPROJ_OFFLOAD",
    "GGML_BACKEND_PATH",
];

/// A load's placement settings (S-11, S-12) and the model server's
/// environment. Of the settings, only `gpu_layers`, `extra_args` and
/// `env` exist yet ([`Placement::of_load`]).
pub(crate) struct Placement<'a> {
    /// `gpu_layers`, when set.
    pub(crate) gpu_layers: Option<i64>,
    /// How many cards `gpus` lists.
    pub(crate) gpus: usize,
    /// Whether `tensor_split` is set.
    pub(crate) tensor_split: bool,
    /// `n_cpu_moe`, when set.
    pub(crate) n_cpu_moe: Option<u32>,
    /// `extra_args`.
    pub(crate) extra_args: &'a [String],
    /// The variables the Gateway sets in the model server's environment,
    /// the model's `env` among them (S-11.23); the last of a name counts.
    pub(crate) model_env: &'a [(OsString, OsString)],
    /// The Gateway's own environment, which the model server inherits
    /// where [`Placement::model_env`] does not set a variable.
    pub(crate) env: &'a dyn Fn(&str) -> Option<OsString>,
}

/// The Gateway's own environment.
pub(crate) fn gateway_env(name: &str) -> Option<OsString> {
    std::env::var_os(name)
}

impl<'a> Placement<'a> {
    /// A load with `options` (its `extra_args` and environment, S-11.3,
    /// S-11.23) and its entry's `gpu_layers` (`None` for `"auto"`), no
    /// other placement settings yet, and the Gateway's environment `env`
    /// ([`gateway_env`]).
    pub(crate) fn of_load(
        gpu_layers: Option<i64>,
        options: &'a LoadOptions,
        env: &'a dyn Fn(&str) -> Option<OsString>,
    ) -> Self {
        Self {
            gpu_layers,
            gpus: 0,
            tensor_split: false,
            n_cpu_moe: None,
            extra_args: &options.extra_args,
            model_env: &options.env,
            env,
        }
    }

    /// The model server's value of the variable `name`: the one the
    /// Gateway sets, else its own.
    fn variable(&self, name: &str) -> Option<OsString> {
        self.model_env
            .iter()
            .rev()
            .find(|(set, _)| set.to_str().is_some_and(|set| same_variable(set, name)))
            .map(|(_, value)| value.clone())
            .or_else(|| (self.env)(name))
    }
}

/// Whether `record` counts as automatic (S-13.19, S-13.20): its choice is
/// `auto` or marked unavailable, or an old record has none.
pub(crate) fn automatic(record: &Record) -> bool {
    record.backend_choice_unavailable
        || record
            .backend_choice
            .as_deref()
            .is_none_or(|choice| choice == "auto")
}

/// Whether `placement` is automatic (S-13.35): no `gpu_layers`, no cards,
/// no `tensor_split`, `n_cpu_moe` 0 or unset, none of llama.cpp's
/// placement options in `extra_args` (also `--flag=value`, `_` read as
/// `-`), and none of its placement variables set and not empty.
pub(crate) fn automatic_placement(placement: &Placement<'_>) -> bool {
    placement.gpu_layers.is_none()
        && placement.gpus == 0
        && !placement.tensor_split
        && placement.n_cpu_moe.is_none_or(|n| n == 0)
        && !placement.extra_args.iter().any(|arg| places_by_hand(arg))
        && !VARIABLES.iter().any(|name| {
            placement
                .variable(name)
                .is_some_and(|value| !value.is_empty())
        })
}

/// Whether the word `arg` is one of llama.cpp's placement options.
fn places_by_hand(arg: &str) -> bool {
    if !arg.starts_with('-') {
        return false;
    }
    let option = arg.split_once('=').map_or(arg, |(option, _)| option);
    let option = option.replace('_', "-");
    OPTIONS.contains(&option.as_str())
}

/// Whether an exit with `code`, or killed by `signal`, is a hard crash
/// (S-13.37): on Windows an exit code of 0xC0000000 or above (an access
/// violation and the like) or 3 (a failed assert); elsewhere killed by
/// SIGILL, SIGABRT, SIGBUS, SIGFPE or SIGSEGV. A kill, a stop or an
/// ordinary error exit is not.
pub(crate) fn hard_crash(code: Option<i32>, signal: Option<i32>) -> bool {
    if cfg!(windows) {
        return code.is_some_and(|code| {
            let code = u32::from_ne_bytes(code.to_ne_bytes());
            code >= 0xC000_0000 || code == 3
        });
    }
    // SIGILL, SIGABRT, SIGFPE, SIGSEGV, and SIGBUS (7 on Linux, 10 on
    // macOS and the BSDs).
    let bus = if cfg!(target_os = "linux") { 7 } else { 10 };
    signal.is_some_and(|signal| [4, 6, 8, 11, bus].contains(&signal))
}

#[cfg(test)]
#[path = "fallback-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "fallback-copy-tests.rs"]
mod copy_tests;

#[cfg(test)]
#[path = "fallback-leftovers-tests.rs"]
mod leftovers_tests;

#[cfg(test)]
#[path = "fallback-limits-tests.rs"]
mod limits_tests;

#[cfg(test)]
#[path = "fallback-when-tests.rs"]
mod when_tests;
