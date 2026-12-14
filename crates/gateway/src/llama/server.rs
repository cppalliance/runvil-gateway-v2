//! One model server: starting it (S-1.7), waiting until it is ready
//! (S-1.10, S-1.11; a refusal of an option explained, S-11.17), reading what it reports (S-6.6, S-9.2) and stopping
//! it (S-1.20).
//!
//! The command line is the fixed start of S-1.7, then the load's own
//! options from the model's entry and the build's help
//! ([`super::options`]: context, request slots, layers, flash attention,
//! memory formats, batch sizes, memory options, longest reply, the
//! start-up defaults and, last, the model's `extra_args`), built in
//! [`command`]. The model server gets a new random key in `LLAMA_API_KEY`
//! only, then the load's environment (the memory variables S-11.10
//! removes, `CUDA_VISIBLE_DEVICES` for 0 layers, S-11.6, then the model's
//! `env`, S-11.23); its standard input is closed, both output streams
//! are read continuously into its log ([`super::output`]), it has no
//! console window, and it is tied to the Gateway's lifetime
//! (`gateway_platform::process`). It is in the record of running model servers
//! ([`super::children`], S-1.14) from its start until it is stopped or let
//! go of; a model's `chat_template` is written for it at its start and
//! deleted when it stops (`template_file`, S-11.18).

use crate::llama::children as memory;
use crate::llama::children::Entry;
use crate::llama::children::Record;
use crate::llama::fallback;
use crate::llama::fallback::Copy;
use crate::llama::install::percent;
use crate::llama::models::Models;
use crate::llama::options::LoadOptions;
use crate::llama::output;
use crate::llama::output::Output;
use gateway_platform::Task;
use std::path::Path;
use std::process::Child;
use std::process::ExitStatus;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::OnceLock;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
/// How often the health check is asked (S-1.10).
const HEALTH_EVERY: Duration = Duration::from_millis(250);
/// How long one health check may take (S-1.10).
const HEALTH_LIMIT: Duration = Duration::from_secs(2);
/// How long connecting to a model server may take (S-1.10).
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// How long the last output is collected after a model server exits
/// during its load (S-1.10).
const COLLECT: Duration = Duration::from_millis(100);
/// How long a stopped model server gets to exit (S-1.20).
const STOP_WAIT: Duration = Duration::from_secs(5);
/// How long a second stop waits for the stop under way to end: its
/// [`STOP_WAIT`], and a second for the log line and the clean-up after it.
const SECOND_STOP_WAIT: Duration = Duration::from_secs(6);

/// The failure of a load cut short by the stop sequence; never logged.
pub(crate) const STOPPING: &str = "the Gateway is stopping";

/// The failure of a load an unload cancelled (S-10.9); never logged.
pub(crate) const CANCELLED: &str = "the load was cancelled";

/// How much the resident memory must pass its highest value by to count
/// as progress (S-1.11).
const MEMORY_STEP: u64 = 1024 * 1024;

/// The load time limits (S-1.11).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    /// `[timeouts] load_stall_seconds`.
    pub(crate) stall: Duration,
    /// `[timeouts] load_max_seconds`.
    pub(crate) max: Duration,
}

/// What one start needs.
#[derive(Debug, Clone)]
pub(crate) struct Launch<'a> {
    /// The model server program (S-13).
    pub(crate) program: &'a Path,
    /// The model's name.
    pub(crate) name: &'a str,
    /// Its model file.
    pub(crate) file: &'a Path,
    /// The load's options and environment (S-11.3).
    pub(crate) options: &'a LoadOptions,
    /// Its entry's `gpu_layers` as S-13.35's rule reads it: `None` for
    /// `"auto"`.
    pub(crate) gpu_layers: Option<i64>,
    /// Where its log file goes (S-1.12).
    pub(crate) logs_dir: &'a Path,
    /// The values hidden from its log by value (S-3.15).
    pub(crate) secrets: &'a gateway_platform::Secrets,
    /// The Gateway's ports (S-1.8, S-1.9).
    pub(crate) ports: &'a Ports,
    /// The time limits (S-1.11).
    pub(crate) limits: Limits,
    /// The load's `bytes_total` (S-10.22), for the progress text.
    pub(crate) bytes_total: u64,
    /// The load's progress entry (S-10.23).
    pub(crate) task: &'a Task,
    /// The record of running model servers (S-1.14).
    pub(crate) record: &'a Record,
    /// For a start on the card that may fall back (S-13.37): set to how
    /// it exited when it exited by itself during the load; its time limits
    /// end it with S-13.37's message.
    pub(crate) card: Option<&'a OnceLock<ExitStatus>>,
    /// For a replay on the processor: the copy it runs from (S-13.38).
    pub(crate) copy: Option<Arc<Copy>>,
}

/// A model server that answered its health check, and what it reported.
#[derive(Debug)]
pub(crate) struct Started {
    /// The process.
    pub(crate) server: Arc<Server>,
    /// The context it runs with, from its `/props`.
    pub(crate) context: Option<u32>,
    /// Its chat template, from its `/props` (S-6.6).
    pub(crate) template: Option<String>,
    /// Its port on `127.0.0.1` (S-1.8).
    pub(crate) port: u16,
    /// Its key (`LLAMA_API_KEY`).
    pub(crate) key: String,
}

/// A model server process the Gateway started.
#[derive(Debug)]
pub(crate) struct Server {
    name: String,
    child: Mutex<Child>,
    output: Output,
    /// Its stop (S-1.20).
    stopping: Stopping,
    /// Its entry in the record (S-1.14), removed when it is stopped or let
    /// go of.
    recorded: Option<(Record, Entry)>,
    /// Its processor-only copy, removed with its entry (S-13.38).
    copy: Option<Arc<Copy>>,
    /// The chat template file written for it (S-11.18).
    template: TemplateFile,
}

impl Server {
    /// A model server named `name` for the running `child`, not recorded,
    /// for unit tests.
    #[cfg(test)]
    pub(crate) fn for_tests(name: &str, child: Child) -> Self {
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

    /// [`Self::for_tests`] with the chat template file `template`.
    #[cfg(test)]
    pub(crate) fn for_tests_with(name: &str, child: Child, template: TemplateFile) -> Self {
        Self {
            name: name.to_owned(),
            child: Mutex::new(child),
            output: Output::default(),
            stopping: Stopping::default(),
            recorded: None,
            copy: None,
            template,
        }
    }

    /// Deletes the chat template file written for it, if any (S-11.18).
    pub(crate) fn remove_template(&self) {
        self.template.remove();
    }

    /// Its output.
    pub(crate) fn output(&self) -> &Output {
        &self.output
    }

    /// Its process id.
    pub(crate) fn pid(&self) -> u32 {
        self.child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .id()
    }

    /// How it exited, if it has.
    pub(crate) fn exited(&self) -> Option<ExitStatus> {
        let mut child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        child.try_wait().ok().flatten()
    }

    /// Its resident memory in bytes, when it can be read (S-1.11).
    pub(crate) fn resident(&self) -> Option<u64> {
        let child = self.child.lock().unwrap_or_else(PoisonError::into_inner);
        memory::resident(&child)
    }

    /// Whether the Gateway stopped it.
    pub(crate) fn was_stopped(&self) -> bool {
        self.stopping.begun()
    }

    /// Ends it at once and waits up to 5 seconds for it to exit (S-1.20),
    /// then removes its record entry (S-1.14). One that already exited is
    /// left alone. A second stop ends nothing more: it waits (up to
    /// [`SECOND_STOP_WAIT`]) for the stop under way to end, so the stop
    /// sequence never returns while one is still being stopped (S-1.24).
    pub(crate) fn stop(&self) {
        if !self.stopping.begin(SECOND_STOP_WAIT) {
            return;
        }
        let exited = self.end();
        self.template.remove();
        self.stopped_after(exited);
        self.stopping.end();
    }

    /// After a stop: its record entry is removed once it has `exited`; one
    /// still running keeps it, so the next start can stop it (S-1.15,
    /// OVERNIGHT-DECISIONS.md 158).
    fn stopped_after(&self, exited: bool) {
        if exited {
            self.forget();
        }
    }

    /// Removes its record entry (S-1.14) and its processor-only copy
    /// (S-13.38).
    fn forget(&self) {
        if let Some((record, entry)) = &self.recorded {
            record.remove(entry);
        }
        fallback::remove_if(self.copy.as_deref());
    }

    /// [`Self::stop`]'s ending of the process; whether it has exited.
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
    /// A model server the Gateway lets go of without stopping it is ended
    /// the same way, by its handle (S-1.20), and its record entry removed
    /// (S-1.14): also when it died on its own and the Gateway, having
    /// noticed (S-1.18), lets go of it.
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

/// Starts the model server of `launch` (S-1.7), tells `models` of the
/// process, and waits until it is ready (S-1.10, S-1.11). On failure the
/// process is stopped and the reason returned.
pub(crate) async fn start(launch: &Launch<'_>, models: &Models) -> Result<Started, String> {
    let name = launch.name;
    if !launch.file.is_file() {
        return Err(format!(
            "model \"{name}\": file not found: {}",
            launch.file.display()
        ));
    }
    let port = launch
        .ports
        .pick()
        .map_err(|reason| format!("model \"{name}\": {reason}"))?;
    let key = crate::settings::new_key().map_err(|error| format!("model \"{name}\": {error}"))?;
    // Written now, for this start (S-11.18); deleted again if it fails.
    let (own, template) = self::put(name, launch.options);
    let args = self::arguments(name, launch.file, port, &own);
    let args = fallback::processor_options(launch.copy.is_some(), args);
    let mut command_line = launch.program.display().to_string();
    for arg in &args {
        command_line.push(' ');
        command_line.push_str(&arg.to_string_lossy());
    }
    let mut command = self::command(
        launch.program,
        &args,
        &key,
        (&launch.options.removed_env, &launch.options.env),
    );
    // Until `models` knows of it, the stop sequence waits for this start;
    // once the stop has begun, none starts (S-1.24).
    let Some(under_way) = models.start_under_way() else {
        return Err(STOPPING.to_owned());
    };
    let mut child = gateway_platform::spawn_tied(&mut command).map_err(|error| match error {
        gateway_platform::PlatformError::SpawnStart(error) => format!(
            "model \"{name}\": could not start {}: {error}",
            launch.program.display()
        ),
        other => format!("model \"{name}\": {other}"),
    })?;
    // Recorded right after it starts, before it is ready (S-1.14).
    let entry = Entry::of(&child, launch.program);
    launch.record.add(&entry);
    #[cfg(test)]
    models.held_start();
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
    models.started(name, &server);
    drop(under_way);
    let waited = wait_until_ready(launch, models, &server, port, &key).await;
    if let Err(reason) = waited {
        server.stop();
        return Err(reason);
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

/// A client for one model server: no proxy, and S-1.10's limits.
fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .no_proxy()
        .connect_timeout(CONNECT_LIMIT)
        .timeout(HEALTH_LIMIT)
        .build()
        .map_err(|error| format!("cannot make an HTTP client ({error})"))
}

/// Asks `GET /health` every 250 ms until it answers 2xx (S-1.10), failing
/// when the process exits, when no progress is seen for the stall limit or
/// the whole load passes its limit (S-1.11), when an unload cancels the
/// load (S-10.9), or when the Gateway stops. Progress is a new output line,
/// or the resident memory passing its highest value by more than 1 MiB;
/// that value is the model's loaded bytes (S-10.22) and, below the total,
/// the percent of the progress text (S-10.23).
async fn wait_until_ready(
    launch: &Launch<'_>,
    models: &Models,
    server: &Server,
    port: u16,
    key: &str,
) -> Result<(), String> {
    let name = launch.name;
    let client = client().map_err(|reason| format!("model \"{name}\": {reason}"))?;
    let url = format!("http://127.0.0.1:{port}/health");
    let began = Instant::now();
    let mut progressed = began;
    let mut lines = server.output().count();
    let mut highest = 0u64;
    loop {
        if models.is_stopping() {
            return Err(STOPPING.to_owned());
        }
        if models.is_cancelled(name) {
            return Err(CANCELLED.to_owned());
        }
        if let Some(status) = server.exited() {
            let _ = launch.card.map(|exit| exit.set(status));
            tokio::time::sleep(COLLECT).await;
            // The model server refusing an option is explained (S-11.17).
            let message = server.output().refusal().unwrap_or_else(|| {
                format!("model \"{name}\": llama-server exited during load ({status}).")
            });
            return Err(server.output().quoted(&message));
        }
        let asked = client.get(&url).bearer_auth(key).send().await;
        if asked.is_ok_and(|answer| answer.status().is_success()) {
            return Ok(());
        }
        let now = Instant::now();
        let count = server.output().count();
        if count > lines {
            lines = count;
            progressed = now;
        }
        if let Some(resident) = server.resident()
            && resident > highest.saturating_add(MEMORY_STEP)
        {
            highest = resident;
            progressed = now;
            loaded(launch, models, highest);
        }
        let card = launch.card.is_some();
        if now.duration_since(progressed) >= launch.limits.stall {
            let generic = format!(
                "model \"{name}\": llama-server showed no sign of loading progress for {} s.",
                launch.limits.stall.as_secs()
            );
            let message = fallback::limit_message(card, name, fallback::NO_PROGRESS, generic);
            return Err(server.output().quoted(&message));
        }
        if now.duration_since(began) >= launch.limits.max {
            let generic = format!(
                "model \"{name}\": llama-server was not ready after {} s.",
                launch.limits.max.as_secs()
            );
            let message = fallback::limit_message(card, name, fallback::STARTUP_LIMIT, generic);
            return Err(server.output().quoted(&message));
        }
        tokio::time::sleep(HEALTH_EVERY).await;
    }
}

/// The model of `launch` has `bytes` in memory: its loaded bytes, and the
/// progress text with the percent while that is below the total (S-10.23).
fn loaded(launch: &Launch<'_>, models: &Models, bytes: u64) {
    models.loaded_bytes(launch.name, bytes);
    let total = launch.bytes_total;
    if total > 0 && bytes < total {
        launch.task.say(format!(
            "Starting {} {}%",
            launch.name,
            percent(bytes, total)
        ));
    }
}

use crate::library::hide::public_name;
use std::ffi::OsString;
use std::process::Command;
use std::process::Stdio;
/// The model server's command line: the fixed start of S-1.7, with
/// `--alias` the model's public name ([`server_name`]), then the load's own
/// `options` ([`crate::llama::options`]).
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

/// The name a model server is started with, and that requests to it carry
/// (S-4.2): the model's public name (S-9.9, decision 512), so a reply's
/// `model` never shows where a file found on disk sits.
pub(crate) fn server_name(name: &str) -> String {
    public_name(name)
}

/// The command that starts `program` with `args`: its key only in
/// `LLAMA_API_KEY`, the inherited variables `removed` taken out (S-11.10),
/// then the load's environment `env`, which may replace it or set them
/// again (S-1.7, S-11.6, S-11.23);
/// otherwise the Gateway's environment is inherited. Standard input is
/// closed and both output streams are piped.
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

/// How many times `/props` is asked before giving up.
const PROPS_TRIES: usize = 3;

/// The context size and chat template a ready model server reports in its
/// `/props` (`default_generation_settings.n_ctx`, `chat_template`), asked
/// up to [`PROPS_TRIES`] times, [`HEALTH_EVERY`] apart, each within
/// `super::HEALTH_LIMIT`. When it still cannot be read, a warning naming the
/// model is logged and both are `None`.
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

/// One ask of `/props`: its body, or why not.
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

/// [`props`]'s reading of the body `bytes`.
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

use std::sync::Condvar;
/// A model server's stop: begun once, ended once.
#[derive(Debug, Default)]
pub(crate) struct Stopping {
    /// Whether a stop has begun, and whether it has ended.
    state: Mutex<(bool, bool)>,
    /// Told when the stop ends.
    ended: Condvar,
    /// For tests: holds the first stop once it has begun.
    #[cfg(test)]
    gate: Option<Arc<Gate>>,
}

impl Stopping {
    /// For tests: a stop whose first caller waits at `gate`.
    #[cfg(test)]
    pub(crate) fn gated(gate: Arc<Gate>) -> Self {
        Self {
            gate: Some(gate),
            ..Self::default()
        }
    }

    /// Whether a stop has begun.
    pub(crate) fn begun(&self) -> bool {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    /// Begins the stop: `true` for the first caller, who then ends it with
    /// [`Stopping::end`]. A later caller waits up to `limit` for the stop
    /// under way to end, and gets `false`.
    pub(crate) fn begin(&self, limit: Duration) -> bool {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if !state.0 {
            state.0 = true;
            drop(state);
            #[cfg(test)]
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

    /// Ends the stop, letting any caller waiting in [`Stopping::begin`] go.
    pub(crate) fn end(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.ended.notify_all();
    }
}

/// For tests: a gate the first stop (or a held start,
/// `Models::hold_starts`) waits at until released.
#[cfg(test)]
#[derive(Debug, Default)]
pub(crate) struct Gate {
    /// Whether the stop reached the gate, and whether it was released.
    state: Mutex<(bool, bool)>,
    /// Told when either changes.
    changed: Condvar,
}

#[cfg(test)]
impl Gate {
    /// Called by the one held: says it is here and waits for release.
    pub(crate) fn pass(&self) {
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

    /// Waits until the first stop is at the gate.
    pub(crate) fn wait_reached(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        while !state.0 {
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// Lets the first stop go on.
    pub(crate) fn release(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.changed.notify_all();
    }
}

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::LazyLock;
use std::sync::MutexGuard;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;
/// A load's `chat_template`, to be written at each start (S-11.18).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Override {
    /// The file.
    pub(crate) path: PathBuf,
    /// The template.
    pub(crate) text: String,
    /// Where `--chat-template-file <path>` goes among the load's options.
    pub(crate) at: usize,
}

/// The file of model `name`'s `chat_template` in `folder`:
/// `override-<name>-<h>.jinja`, `<name>` with every character other than
/// a letter, a digit, `-` and `.` made `_` (letters read as ASCII ones),
/// `<h>` the first 8 hexadecimal digits of the SHA-256 of the name.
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
    let digest = gateway_platform::sha256(name.as_bytes());
    let hash = gateway_platform::hex_encode(&digest[..4]);
    folder.join(format!("override-{safe}-{hash}.jinja"))
}

/// Each file's current owner: the start that last wrote it. A stop deletes
/// the file only while it is still the owner, so a slow stop of an old
/// server never deletes the file a newer start of the same model wrote
/// (S-11.19). One lock covers an owner's change plus its write, and a
/// check plus its delete, so the two never interleave.
static OWNERS: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Mutex::default);

/// The next start's number.
static STARTS: AtomicU64 = AtomicU64::new(1);

fn owners() -> MutexGuard<'static, HashMap<PathBuf, u64>> {
    OWNERS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The template file a model server was started with, if any, and the
/// start's number; deleted once, by [`TemplateFile::remove`] or when let go
/// of, unless a newer start owns the file by then.
#[derive(Debug, Default)]
pub(crate) struct TemplateFile(Mutex<Option<(PathBuf, u64)>>);

impl TemplateFile {
    /// Deletes the file, if there is one still and this start still owns it.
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

/// The options a start of model `name` with `options` gives its model
/// server, and the template file it wrote: `options`' own, with
/// `--chat-template-file <path>` in its place once the load's
/// `chat_template` is written; without it, and with a warning, when it
/// cannot be.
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

/// Writes `text` to `path` unless it holds that text already.
fn write_if_changed(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|bytes| bytes == text.as_bytes()) {
        return Ok(());
    }
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    gateway_platform::atomic_replace(path, text.as_bytes())
        .map_err(gateway_platform::PlatformError::into_io)
}

use std::io;
use std::net::TcpListener;
/// How long a handed-out port is not handed out again (S-1.9).
const RECENT: Duration = Duration::from_secs(60);

/// How many times the operating system is asked (S-1.9).
const TRIES: usize = 50;

/// The failure after [`TRIES`] answers that were all handed out lately
/// (S-1.9).
pub(crate) const NO_PORT: &str = "no free port that wasn't just handed out";

/// The ports handed to model servers lately; one per Gateway.
#[derive(Debug, Default)]
pub(crate) struct Ports(Mutex<Vec<(u16, Instant)>>);

impl Ports {
    /// A free port not handed out in the last 60 seconds, now handed out.
    pub(crate) fn pick(&self) -> Result<u16, String> {
        self.pick_with(ask_system, Instant::now())
    }

    /// [`Ports::pick`], asking `ask` for a free port, at `now`.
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

/// A port on `127.0.0.1` that was free a moment ago: bind port 0, read the
/// port, release it (S-1.8).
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
        // It was free: it can be bound on the loopback address.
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
        // After 60 seconds the first port may be handed out again.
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
