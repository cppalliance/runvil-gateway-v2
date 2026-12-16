//! `llama-server` process lifecycle: loopback port reservation, inline chat
//! template ownership registry, job-tied spawn, `/health` readiness polling
//! with resident-memory stall detection, `/props` inspection, and graceful stop.

use crate::children::{Entry, Record as ChildrenRecord};
use crate::error::LlamaError;
use crate::fallback::{self, Copy, Reason as FallbackReason};
use crate::install::percent;
use crate::options::LoadOptions;
use crate::output::{self, Output};
use gateway_platform::{
    PlatformError, Secrets, Task, atomic_replace, child_resident_bytes, hex_encode,
    public_model_name, random_hex_key, sha256, spawn_tied,
};
use std::collections::HashMap;
use std::ffi::OsString;
use std::fmt;
use std::io;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

const HEALTH_EVERY: Duration = Duration::from_millis(250);
const HEALTH_LIMIT: Duration = Duration::from_secs(2);
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const COLLECT: Duration = Duration::from_millis(100);
const STOP_WAIT: Duration = Duration::from_secs(5);
const SECOND_STOP_WAIT: Duration = Duration::from_secs(6);
const MEMORY_STEP: u64 = 1024 * 1024;
const PROPS_TRIES: usize = 3;
const RECENT: Duration = Duration::from_secs(60);
const TRIES: usize = 50;

/// Sentinel message when Gateway shutdown cuts a load short.
pub const STOPPING: &str = "the Gateway is stopping";

/// Sentinel message when an unload cancels a load.
pub const CANCELLED: &str = "the load was cancelled";

pub(crate) const NO_PORT: &str = "no free port that wasn't just handed out";

/// Stall and overall timeouts for `llama-server` readiness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// `[timeouts] load_stall_seconds`.
    pub stall: Duration,
    /// `[timeouts] load_max_seconds`.
    pub max: Duration,
}

/// Type-erased RAII guard returned by [`LaunchObserver::begin_spawn`], dropped
/// once the spawned `Server` has been registered with the observer.
pub struct StartPermit {
    _guard: Box<dyn Send>,
}

impl StartPermit {
    /// Wraps an arbitrary RAII guard in a [`StartPermit`].
    #[must_use]
    pub fn new(guard: impl Send + 'static) -> Self {
        Self {
            _guard: Box::new(guard),
        }
    }
}

impl fmt::Debug for StartPermit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("StartPermit(..)")
    }
}

/// Narrow lifecycle callback interface decoupling `gateway-llama` process
/// startup and fallback from `gateway`'s multi-model state table (`Models`).
pub trait LaunchObserver: Send + Sync {
    /// Acquires a spawn permit, returning `None` if the Gateway has begun
    /// shutting down.
    fn begin_spawn(&self) -> Option<StartPermit>;

    /// Registers the newly spawned `server` handle for `name` before dropping
    /// the [`StartPermit`].
    fn on_started(&self, name: &str, server: &Arc<Server>);

    /// Whether the Gateway is shutting down.
    fn is_stopping(&self) -> bool;

    /// Whether model `name`'s load has been cancelled by an unload.
    fn is_cancelled(&self, name: &str) -> bool;

    /// Reports the latest resident working-set byte count for `name`.
    fn on_loaded_bytes(&self, name: &str, bytes: u64);

    /// Previously remembered CPU fallback reason for `name`, if any.
    fn kept_fallback(&self, name: &str) -> Option<FallbackReason> {
        let _ = name;
        None
    }

    /// Records that `name` succeeded via CPU fallback for `reason`.
    fn on_fell_back(&self, name: &str, reason: FallbackReason) {
        let _ = (name, reason);
    }

    /// Clears any remembered CPU fallback state for `name`.
    fn on_forget_fallback(&self, name: &str) {
        let _ = name;
    }

    /// Test hook invoked right after recording the child entry (`hold_starts`).
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    fn on_spawn_recorded_for_test(&self) {}
}

/// Parameters for launching one `llama-server` instance. Internal Vulkan-to-CPU
/// fallback plumbing (`card`, `copy`) is sealed inside `gateway-llama`.
#[derive(Debug, Clone)]
pub struct LaunchSpec<'a> {
    /// `llama-server` executable path.
    pub program: &'a Path,
    /// Model identifier.
    pub name: &'a str,
    /// Model `.gguf` file path.
    pub file: &'a Path,
    /// Computed CLI arguments and environment variables.
    pub options: &'a LoadOptions,
    /// Explicit `gpu_layers` setting (`None` for `"auto"`).
    pub gpu_layers: Option<i64>,
    /// Directory where `llama-<name>-<port>.log` is written.
    pub logs_dir: &'a Path,
    /// Secret values masked out of server logs.
    pub secrets: &'a Secrets,
    /// Loopback port allocator.
    pub ports: &'a Ports,
    /// Readiness stall and max timeouts.
    pub limits: Limits,
    /// Expected total model bytes for startup percentage display.
    pub bytes_total: u64,
    /// Active progress task updated as resident memory grows.
    pub task: &'a Task,
    /// Shared `gateway.children.json` process registry.
    pub record: &'a ChildrenRecord,
    pub(crate) card: Option<&'a OnceLock<ExitStatus>>,
    pub(crate) copy: Option<Arc<Copy>>,
}

impl<'a> LaunchSpec<'a> {
    /// Creates a new [`LaunchSpec`] with internal fallback fields initialized to
    /// `None`.
    #[expect(
        clippy::too_many_arguments,
        reason = "aggregates all per-launch paths, limits, and handles while sealing internal fallback state"
    )]
    #[must_use]
    pub const fn new(
        program: &'a Path,
        name: &'a str,
        file: &'a Path,
        options: &'a LoadOptions,
        gpu_layers: Option<i64>,
        logs_dir: &'a Path,
        secrets: &'a Secrets,
        ports: &'a Ports,
        limits: Limits,
        bytes_total: u64,
        task: &'a Task,
        record: &'a ChildrenRecord,
    ) -> Self {
        Self {
            program,
            name,
            file,
            options,
            gpu_layers,
            logs_dir,
            secrets,
            ports,
            limits,
            bytes_total,
            task,
            record,
            card: None,
            copy: None,
        }
    }
}

/// Ready `llama-server` instance and its `/props` metadata. `key` (`LLAMA_API_KEY`)
/// is private and redacted in `Debug`.
pub struct Started {
    /// Running process handle.
    pub server: Arc<Server>,
    /// Context length (`n_ctx`) reported by `/props`, if available.
    pub context: Option<u32>,
    /// Chat template reported by `/props`, if available.
    pub template: Option<String>,
    /// Loopback port (`127.0.0.1:<port>`).
    pub port: u16,
    key: String,
}

impl Started {
    /// Per-process `LLAMA_API_KEY` bearer token.
    #[must_use]
    pub fn key(&self) -> &str {
        &self.key
    }
}

impl fmt::Debug for Started {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Started")
            .field("server", &self.server)
            .field("context", &self.context)
            .field("port", &self.port)
            .field("key", &"<hidden>")
            .finish_non_exhaustive()
    }
}

/// Running `llama-server` process handle; all fields are private and `Drop`
/// terminates the child and cleans up its record entry, CPU copy, and template
/// override file.
#[derive(Debug)]
pub struct Server {
    name: String,
    child: Mutex<Child>,
    output: Output,
    stopping: Stopping,
    recorded: Option<(ChildrenRecord, Entry)>,
    copy: Option<Arc<Copy>>,
    template: TemplateFile,
}

impl Server {
    /// Test-only constructor wrapping `child` in an unrecorded [`Server`].
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests(name: &str, child: Child) -> Self {
        Self {
            name: name.to_owned(),
            child: Mutex::new(child),
            output: Output::default(),
            stopping: Stopping::default(),
            recorded: None,
            copy: None,
            template: TemplateFile::default(),
        }
    }

    /// Test-only constructor writing `text` to `template_path` as an owned
    /// inline chat template and wrapping `child` in an unrecorded [`Server`].
    #[cfg(any(test, feature = "test-support"))]
    #[doc(hidden)]
    #[must_use]
    pub fn for_tests_with_template(
        name: &str,
        child: Child,
        template_path: &Path,
        text: &str,
    ) -> Self {
        let given = LoadOptions {
            template: Some(Override {
                path: template_path.to_path_buf(),
                text: text.to_owned(),
                at: 0,
            }),
            ..LoadOptions::default()
        };
        let (_, written) = put(name, &given);
        Self {
            name: name.to_owned(),
            child: Mutex::new(child),
            output: Output::default(),
            stopping: Stopping::default(),
            recorded: None,
            copy: None,
            template: written,
        }
    }

    /// Removes the inline `chat_template` file written for this server, if this
    /// start is still its owner.
    pub fn remove_template(&self) {
        self.template.remove();
    }

    /// Returns up to the last `n` masked log lines, oldest first.
    #[must_use]
    pub fn last_output(&self, n: usize) -> Vec<String> {
        self.output.last(n)
    }

    /// Log file path for this server instance, if created with one.
    #[must_use]
    pub fn log_path(&self) -> Option<PathBuf> {
        self.output.path()
    }

    /// OS process identifier.
    #[must_use]
    pub fn pid(&self) -> u32 {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .id()
    }

    /// Returns `Some(ExitStatus)` if the process has exited.
    #[must_use]
    pub fn exited(&self) -> Option<ExitStatus> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        child.try_wait().ok().flatten()
    }

    /// Resident working-set size in bytes, when readable.
    #[must_use]
    pub fn resident(&self) -> Option<u64> {
        let child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        child_resident_bytes(&child)
    }

    /// Whether [`Server::stop`] has been initiated on this handle.
    #[must_use]
    pub fn was_stopped(&self) -> bool {
        self.stopping.begun()
    }

    /// Terminates the process, waits up to 5 seconds for exit, and cleans up
    /// its template file, children record, and CPU fallback copy.
    /// Concurrent callers wait up to 6 seconds for the active stop to complete.
    pub fn stop(&self) {
        if !self.stopping.begin(SECOND_STOP_WAIT) {
            return;
        }
        let exited = self.end();
        self.template.remove();
        self.stopped_after(exited);
        self.stopping.end();
    }

    fn stopped_after(&self, exited: bool) {
        if exited {
            self.forget();
        }
    }

    fn forget(&self) {
        if let Some((record, entry)) = &self.recorded {
            record.remove(entry);
        }
        fallback::remove_if(self.copy.as_deref());
    }

    fn end(&self) -> bool {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        if matches!(child.try_wait(), Ok(Some(_))) {
            return true;
        }
        let _ = child.kill();
        let deadline = Instant::now() + STOP_WAIT;
        loop {
            match child.try_wait() {
                Ok(Some(_)) => {
                    tracing::info!("llama-server stopped for model \"{}\"", self.name);
                    return true;
                }
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                _ => {
                    tracing::warn!(
                        "llama-server for model \"{}\" did not exit within {} seconds of being stopped",
                        self.name,
                        STOP_WAIT.as_secs()
                    );
                    return false;
                }
            }
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if self.stopping.begun() {
            return;
        }
        let child = self.child.get_mut().unwrap_or_else(PoisonError::into_inner);
        if matches!(child.try_wait(), Ok(None)) {
            let _ = child.kill();
            let _ = child.wait();
        }
        self.forget();
    }
}

/// Spawns `llama-server` for `launch` and waits until `GET /health` succeeds,
/// stopping the process on any failure.
///
/// # Errors
/// Returns [`LlamaError::Stopping`], [`LlamaError::Cancelled`], or
/// [`LlamaError::Launch`].
pub async fn start(
    launch: &LaunchSpec<'_>,
    observer: &dyn LaunchObserver,
) -> Result<Started, LlamaError> {
    let name = launch.name;
    let fail = |message: String| LlamaError::Launch { message };
    if !launch.file.is_file() {
        return Err(fail(format!(
            "model \"{name}\": file not found: {}",
            launch.file.display()
        )));
    }
    let port = launch
        .ports
        .pick()
        .map_err(|reason| fail(format!("model \"{name}\": {reason}")))?;
    let key = random_hex_key().map_err(|error| fail(format!("model \"{name}\": {error}")))?;
    let (own, template) = put(name, launch.options);
    let args = arguments(name, launch.file, port, &own);
    let args = fallback::processor_options(launch.copy.is_some(), args);
    let mut command_line = launch.program.display().to_string();
    for arg in &args {
        command_line.push(' ');
        command_line.push_str(&arg.to_string_lossy());
    }
    let mut command = command(
        launch.program,
        &args,
        &key,
        (&launch.options.removed_env, &launch.options.env),
    );
    let Some(under_way) = observer.begin_spawn() else {
        return Err(LlamaError::Stopping);
    };
    let mut child = spawn_tied(&mut command).map_err(|error| match error {
        PlatformError::SpawnStart(error) => fail(format!(
            "model \"{name}\": could not start {}: {error}",
            launch.program.display()
        )),
        other => fail(format!("model \"{name}\": {other}")),
    })?;
    let entry = Entry::of(&child, launch.program);
    launch.record.add(&entry);
    #[cfg(any(test, feature = "test-support"))]
    observer.on_spawn_recorded_for_test();
    let output = Output::create(
        &output::log_path(launch.logs_dir, name, port),
        &command_line,
        launch.secrets,
    );
    if let Some(stdout) = child.stdout.take() {
        output.read(stdout);
    }
    if let Some(stderr) = child.stderr.take() {
        output.read(stderr);
    }
    tracing::info!("starting llama-server for model \"{name}\" on port {port}");
    let server = Arc::new(Server {
        name: name.to_owned(),
        child: Mutex::new(child),
        output,
        stopping: Stopping::default(),
        recorded: Some((launch.record.clone(), entry)),
        copy: launch.copy.clone(),
        template,
    });
    observer.on_started(name, &server);
    drop(under_way);
    if let Err(error) = wait_until_ready(launch, observer, &server, port, &key).await {
        server.stop();
        return Err(error);
    }
    tracing::info!("llama-server is ready for model \"{name}\" on port {port}");
    let (context, template) = props(name, port, &key).await;
    Ok(Started {
        server,
        context,
        template,
        port,
        key,
    })
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_LIMIT)
        .timeout(HEALTH_LIMIT)
        .build()
        .map_err(|error| format!("cannot make an HTTP client ({error})"))
}

async fn wait_until_ready(
    launch: &LaunchSpec<'_>,
    observer: &dyn LaunchObserver,
    server: &Server,
    port: u16,
    key: &str,
) -> Result<(), LlamaError> {
    let name = launch.name;
    let client = client().map_err(|reason| LlamaError::Launch {
        message: format!("model \"{name}\": {reason}"),
    })?;
    let url = format!("http://127.0.0.1:{port}/health");
    let began = Instant::now();
    let mut progressed = began;
    let mut lines = server.output.count();
    let mut highest = 0u64;
    loop {
        if observer.is_stopping() {
            return Err(LlamaError::Stopping);
        }
        if observer.is_cancelled(name) {
            return Err(LlamaError::Cancelled);
        }
        if let Some(status) = server.exited() {
            let _ = launch.card.map(|exit| exit.set(status));
            tokio::time::sleep(COLLECT).await;
            let message = server.output.refusal().unwrap_or_else(|| {
                format!("model \"{name}\": llama-server exited during load ({status}).")
            });
            return Err(LlamaError::Launch {
                message: server.output.quoted(&message),
            });
        }
        let asked = client.get(&url).bearer_auth(key).send().await;
        if asked.is_ok_and(|answer| answer.status().is_success()) {
            return Ok(());
        }
        let now = Instant::now();
        let count = server.output.count();
        if count > lines {
            lines = count;
            progressed = now;
        }
        if let Some(resident) = server.resident()
            && resident > highest.saturating_add(MEMORY_STEP)
        {
            highest = resident;
            progressed = now;
            loaded(launch, observer, highest);
        }
        let card = launch.card.is_some();
        if now.duration_since(progressed) >= launch.limits.stall {
            let generic = format!(
                "model \"{name}\": llama-server showed no sign of loading progress for {} s.",
                launch.limits.stall.as_secs()
            );
            let message = fallback::limit_message(card, name, fallback::NO_PROGRESS, generic);
            return Err(LlamaError::Launch {
                message: server.output.quoted(&message),
            });
        }
        if now.duration_since(began) >= launch.limits.max {
            let generic = format!(
                "model \"{name}\": llama-server was not ready after {} s.",
                launch.limits.max.as_secs()
            );
            let message = fallback::limit_message(card, name, fallback::STARTUP_LIMIT, generic);
            return Err(LlamaError::Launch {
                message: server.output.quoted(&message),
            });
        }
        tokio::time::sleep(HEALTH_EVERY).await;
    }
}

pub(crate) fn loaded(launch: &LaunchSpec<'_>, observer: &dyn LaunchObserver, bytes: u64) {
    observer.on_loaded_bytes(launch.name, bytes);
    let total = launch.bytes_total;
    if total > 0 && bytes < total {
        launch.task.say(format!(
            "Starting {} {}%",
            launch.name,
            percent(bytes, total)
        ));
    }
}

pub(crate) fn arguments(name: &str, file: &Path, port: u16, options: &[OsString]) -> Vec<OsString> {
    let mut args: Vec<OsString> = vec!["-m".into(), file.as_os_str().to_owned()];
    for arg in ["--host", "127.0.0.1", "--port"] {
        args.push(arg.into());
    }
    args.push(port.to_string().into());
    args.push("--alias".into());
    args.push(server_name(name).into());
    args.push("--jinja".into());
    args.push("--no-webui".into());
    args.extend_from_slice(options);
    args
}

/// Public `--alias` name passed to `llama-server` and forwarded in upstream
/// requests.
#[must_use]
pub fn server_name(name: &str) -> String {
    public_model_name(name)
}

fn first_part(name: &str) -> Option<(&str, &str, &str)> {
    let stem = name.get(..name.len().checked_sub(".gguf".len())?)?;
    let extension = name.get(stem.len()..)?;
    let (rest, count) = stem.rsplit_once("-of-")?;
    let prefix = rest.strip_suffix("-00001")?;
    (extension.eq_ignore_ascii_case(".gguf")
        && count.len() == 5
        && count.bytes().all(|byte| byte.is_ascii_digit()))
    .then_some((prefix, count, extension))
}

/// Total expected model bytes for `file` (summing all `<prefix>-<NNNNN>-of-<total>.gguf`
/// shards when `file` is part `00001`) plus optional `projector`.
#[must_use]
pub fn model_bytes_total(file: &Path, projector: Option<&Path>) -> u64 {
    let size = |path: &Path| std::fs::metadata(path).map_or(0, |meta| meta.len());
    let name = file
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
    let models = match first_part(&name) {
        Some((prefix, count, extension)) => (1..=count.parse::<u32>().unwrap_or(1))
            .map(|part| {
                let part_name = format!("{prefix}-{part:05}-of-{count}{extension}");
                size(&file.with_file_name(part_name))
            })
            .fold(0u64, u64::saturating_add),
        None => size(file),
    };
    models.saturating_add(projector.map_or(0, size))
}

pub(crate) fn command(
    program: &Path,
    args: &[OsString],
    key: &str,
    (removed, env): (&[OsString], &[(OsString, OsString)]),
) -> Command {
    let mut command = Command::new(program);
    command.args(args).env("LLAMA_API_KEY", key);
    for name in removed {
        command.env_remove(name);
    }
    for (name, value) in env {
        command.env(name, value);
    }
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

pub(crate) async fn props(name: &str, port: u16, key: &str) -> (Option<u32>, Option<String>) {
    let mut reason = String::new();
    for try_number in 1..=PROPS_TRIES {
        if try_number > 1 {
            tokio::time::sleep(HEALTH_EVERY).await;
        }
        match props_once(port, key).await {
            Ok(bytes) => return read_props(&bytes),
            Err(why) => reason = why,
        }
    }
    tracing::warn!(
        "model \"{name}\": could not read llama-server's /props ({reason}); its context and chat template are unknown"
    );
    (None, None)
}

async fn props_once(port: u16, key: &str) -> Result<Vec<u8>, String> {
    let client = client()?;
    let url = format!("http://127.0.0.1:{port}/props");
    let answer = client
        .get(&url)
        .bearer_auth(key)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = answer.status();
    if !status.is_success() {
        return Err(format!("it answered {}", status.as_u16()));
    }
    let bytes = answer.bytes().await.map_err(|error| error.to_string())?;
    Ok(bytes.to_vec())
}

pub(crate) fn read_props(bytes: &[u8]) -> (Option<u32>, Option<String>) {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else {
        return (None, None);
    };
    let context = value["default_generation_settings"]["n_ctx"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0);
    let template = value["chat_template"]
        .as_str()
        .filter(|template| !template.is_empty())
        .map(str::to_owned);
    (context, template)
}

#[derive(Debug, Default)]
pub(crate) struct Stopping {
    state: Mutex<(bool, bool)>,
    ended: Condvar,
    #[cfg(any(test, feature = "test-support"))]
    gate: Option<Arc<StopGate>>,
}

impl Stopping {
    #[cfg(all(test, windows))]
    pub(crate) fn gated(gate: Arc<StopGate>) -> Self {
        Self {
            gate: Some(gate),
            ..Self::default()
        }
    }

    pub(crate) fn begun(&self) -> bool {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    pub(crate) fn begin(&self, limit: Duration) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.0 {
            state.0 = true;
            drop(state);
            #[cfg(any(test, feature = "test-support"))]
            if let Some(gate) = &self.gate {
                gate.pass();
            }
            return true;
        }
        let deadline = Instant::now() + limit;
        while !state.1 {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                tracing::warn!("a model server's stop did not end within {limit:?}");
                break;
            }
            state = self
                .ended
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        false
    }

    pub(crate) fn end(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.ended.notify_all();
    }
}

/// Test synchronization gate for holding starts/stops in concurrency tests.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug, Default)]
pub struct StopGate {
    state: Mutex<(bool, bool)>,
    changed: Condvar,
}

#[cfg(any(test, feature = "test-support"))]
impl StopGate {
    pub fn pass(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 = true;
        self.changed.notify_all();
        while !state.1 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn wait_reached(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while !state.0 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    pub fn release(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.changed.notify_all();
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Override {
    pub(crate) path: PathBuf,
    pub(crate) text: String,
    pub(crate) at: usize,
}

pub(crate) fn path_for(folder: &Path, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '.' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let digest = sha256(name.as_bytes());
    let hash = hex_encode(&digest[..4]);
    folder.join(format!("override-{safe}-{hash}.jinja"))
}

/// Process-wide owner registry for inline chat-template files: a slow stop of
/// an older server deletes the file only if no newer start of the same model
/// has taken ownership since.
static OWNERS: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);
static STARTS: AtomicU64 = AtomicU64::new(1);

fn owners() -> MutexGuard<'static, HashMap<PathBuf, u64>> {
    OWNERS.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, Default)]
pub(crate) struct TemplateFile(Mutex<Option<(PathBuf, u64)>>);

impl TemplateFile {
    pub(crate) fn remove(&self) {
        let taken = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        let Some((path, start)) = taken else {
            return;
        };
        let mut owners = owners();
        if owners.get(&path) != Some(&start) {
            return;
        }
        owners.remove(&path);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!(
                "the chat template file {} could not be deleted ({error})",
                path.display()
            );
        }
    }
}

impl Drop for TemplateFile {
    fn drop(&mut self) {
        self.remove();
    }
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[derive(Debug)]
pub struct TestTemplateHandle {
    _file: TemplateFile,
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[must_use]
pub fn put_template_for_test(
    name: &str,
    options: &LoadOptions,
) -> (Vec<OsString>, TestTemplateHandle) {
    let (args, file) = put(name, options);
    (args, TestTemplateHandle { _file: file })
}

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[must_use]
pub const fn has_template_override(options: &LoadOptions) -> bool {
    options.template.is_some()
}

pub(crate) fn put(name: &str, options: &LoadOptions) -> (Vec<OsString>, TemplateFile) {
    let mut args = options.args.clone();
    let Some(template) = &options.template else {
        return (args, TemplateFile::default());
    };
    let start = STARTS.fetch_add(1, Ordering::Relaxed);
    let mut owners = owners();
    if let Err(error) = write_if_changed(&template.path, &template.text) {
        tracing::warn!(
            "model \"{name}\": its chat template could not be written to {} ({error}); it starts with its own template",
            template.path.display()
        );
        return (args, TemplateFile::default());
    }
    owners.insert(template.path.clone(), start);
    let at = template.at.min(args.len());
    args.splice(
        at..at,
        [
            OsString::from("--chat-template-file"),
            template.path.clone().into_os_string(),
        ],
    );
    (
        args,
        TemplateFile(Mutex::new(Some((template.path.clone(), start)))),
    )
}

fn write_if_changed(path: &Path, text: &str) -> io::Result<()> {
    if std::fs::read(path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    atomic_replace(path, text.as_bytes()).map_err(PlatformError::into_io)
}

/// Loopback port allocator enforcing a 60-second cooldown before reusing a
/// recently assigned port. All fields are private.
#[derive(Debug, Default)]
pub struct Ports(Mutex<Vec<(u16, Instant)>>);

impl Ports {
    pub(crate) fn pick(&self) -> Result<u16, String> {
        self.pick_with(ask_system, Instant::now())
    }

    pub(crate) fn pick_with(
        &self,
        mut ask: impl FnMut() -> io::Result<u16>,
        now: Instant,
    ) -> Result<u16, String> {
        let mut handed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        handed.retain(|(_, at)| now.saturating_duration_since(*at) < RECENT);
        for _ in 0..TRIES {
            let port = ask().map_err(|error| format!("cannot find a free port: {error}"))?;
            if !handed.iter().any(|(listed, _)| *listed == port) {
                handed.push((port, now));
                return Ok(port);
            }
        }
        Err(NO_PORT.to_owned())
    }
}

fn ask_system() -> io::Result<u16> {
    let listener = TcpListener::bind(("127.0.0.1", 0))?;
    Ok(listener.local_addr()?.port())
}

#[cfg(test)]
mod port_inline_tests {
    use super::{NO_PORT, Ports};
    use std::time::{Duration, Instant};

    #[test]
    fn s1_8_a_free_loopback_port_is_asked_of_the_system() {
        let ports = Ports::default();
        let port = ports.pick().unwrap();
        assert_ne!(port, 0);
        drop(std::net::TcpListener::bind(("127.0.0.1", port)).unwrap());
    }

    #[test]
    fn s1_9_a_port_handed_out_in_the_last_60_seconds_is_not_handed_out_again() {
        let ports = Ports::default();
        let now = Instant::now();
        assert_eq!(ports.pick_with(|| Ok(4000), now), Ok(4000));
        let mut answers = [4000, 4000, 4001].into_iter();
        let next = || Ok(answers.next().unwrap());
        assert_eq!(
            ports.pick_with(next, now + Duration::from_secs(59)),
            Ok(4001)
        );
        assert_eq!(
            ports.pick_with(|| Ok(4000), now + Duration::from_secs(60)),
            Ok(4000)
        );
    }

    #[test]
    fn s1_9_after_50_tries_without_such_a_port_the_load_fails() {
        let ports = Ports::default();
        let now = Instant::now();
        ports.pick_with(|| Ok(5000), now).unwrap();
        let mut asked = 0;
        let found = ports.pick_with(
            || {
                asked += 1;
                Ok(5000)
            },
            now,
        );
        assert_eq!(found, Err(NO_PORT.to_owned()));
        assert_eq!(asked, 50);
    }
}

#[cfg(test)]
#[path = "server-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "server-command-tests.rs"]
mod command_tests;

#[cfg(test)]
#[path = "server-template_file-tests.rs"]
mod template_file_tests;
