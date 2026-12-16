//! Loading a start-up model once its file is on the computer (S-1.2,
//! S-1.3), and watching its model server while it is ready.
//!
//! While the model server starts, the model is `loading`, listed
//! in `loading_models`, and the progress summary is busy with
//! `Starting <name>`. Once it is ready, the model is listed in
//! `GET /v1/models` with the context and chat template its model server
//! reported. A failure is logged at error level and leaves the model
//! `failed` with the reason; the next model still loads. A ready
//! model whose model server exits is `failed` at once, and the
//! next request that needs it loads it again (S-1.17, [`crate::chat`]).

use crate::llama::help;
use crate::llama::models::Fields;
use crate::llama::models::Launched;
use crate::llama::models::Listing;
use crate::llama::models::ModelKind;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::options;
use crate::llama::server::Launch;
use crate::llama::server::Limits;
use crate::llama::server::Ports;
use crate::llama::server::Server;
use crate::llama::template_check::Template;
use crate::llama::template_check::Thinking;
use crate::progress::Progress;
use crate::settings::LocalModel;
use gateway_platform::Task;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitStatus;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
/// How often a ready model server is checked for having exited.
const WATCH_EVERY: Duration = Duration::from_millis(250);

/// How many lines of its last output are logged when a ready model server
/// exits.
const DIED_LINES: usize = 10;

/// What loading needs; one per Gateway.
#[derive(Debug)]
pub(crate) struct Loader {
    /// The model server logs folder.
    pub(crate) logs_dir: PathBuf,
    /// The values hidden from the model servers' logs by value.
    pub(crate) secrets: gateway_platform::Secrets,
    /// The ports handed to model servers.
    pub(crate) ports: Ports,
    /// The load time limits, replaced at apply and read at each
    /// load.
    pub(crate) limits: std::sync::Mutex<Limits>,
    /// The models' states.
    pub(crate) models: Models,
    /// The progress summary.
    pub(crate) progress: Progress,
    /// The help of the model server program last read.
    pub(crate) help: help::Cache,
    /// The folder saved conversations go to: in the MVP
    /// `<home>/.runvil/runtime/llama-slots` (PLAN.md, the
    /// owner's sprint-1 and sprint-2 answers).
    pub(crate) slots_dir: PathBuf,
    /// The download manager's jobs: a load of a version one writes is
    /// refused.
    pub(crate) jobs: crate::downloads::Jobs,
    /// The record of running model servers.
    pub(crate) record: crate::llama::children::Record,
    /// The processor fallback.
    pub(crate) fallback: crate::llama::fallback::Fallback,
    /// The home folder, which a leading `~` in `chat_template_file`
    /// names.
    pub(crate) home: PathBuf,
    /// The folder the models' `chat_template` files are written to:
    /// `<home>/.runvil/runtime/chat-templates`.
    pub(crate) templates_dir: PathBuf,
    /// `[local] pin_in_memory` and `reserve_ram`, replaced at
    /// apply and read at each load.
    pub(crate) hold: std::sync::Mutex<crate::settings::Hold>,
    /// The one kept save of conversations.
    pub(crate) saves: crate::llama::loads::Saves,
}

/// How a load ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// The model is ready.
    Ready,
    /// The load failed with this reason; the model is `failed`.
    Failed(String),
    /// An unload cancelled it; the model is `unloaded`.
    Cancelled,
    /// The Gateway is stopping.
    Stopping,
    /// Hugging Face refused the token, and the read without it failed too;
    /// the model is `failed`.
    TokenRejected,
}

pub(crate) use gateway_llama::model_bytes_total as bytes_total;

impl Loader {
    /// Loads `model` from `file` with the model server `program`, on this
    /// thread, until it is ready, has failed or is cancelled. `projector`
    /// counts toward the bytes to load. `own_limit` is a model
    /// found on disk's own context limit below 32,768 tokens, for its load
    /// report's note; `quant` the quant of the name it
    /// was downloaded or cached as, for the model list. `earlier`
    /// is the progress entry of the download that fetched the file.
    pub(crate) fn load(
        &self,
        program: &Path,
        model: &LocalModel,
        file: &Path,
        (projector, own_limit, quant): (Option<&Path>, Option<u32>, Option<&str>),
        earlier: Option<Task>,
    ) -> Outcome {
        let name = model.name.as_str();
        if self.models.is_stopping() {
            return Outcome::Stopping;
        }
        if self.models.is_cancelled(name) {
            self.models.cancelled(name, false);
            return Outcome::Cancelled;
        }
        // Judged again now, before the model server is handed it (S-2.18,
        // S-2.19, S-11.19).
        if let Some(reason) = crate::settings::template_refused_now(model, &self.home) {
            self.fail(name, &reason);
            return Outcome::Failed(reason);
        }
        let bytes_total = bytes_total(file, projector);
        self.models.loading(name);
        self.models.load_bytes(name, bytes_total);
        // Its text ends when this load does, however it ends.
        let task = self.progress.begin(format!("Starting {name}"));
        // The download's entry, if there was one, ends only now: no idle
        // moment between the two.
        drop(earlier);
        let help = self
            .help
            .get(program, |program| help::read(program, help::HELP_LIMIT));
        // What the list shows of its file, read now; an
        // embedding model starts in embedding mode.
        let facts = crate::library::at_load(model, file, quant);
        let fields = Fields::of(model, facts.embedding);
        let inputs = self.inputs(help, fields.kind, name);
        let options = inputs.options(&model.args_spec());
        let limits = *self
            .limits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let launch = Launch::new(
            program,
            name,
            file,
            &options,
            model.gpu_layers.setting(),
            &self.logs_dir,
            &self.secrets,
            &self.ports,
            limits,
            bytes_total,
            &task,
            &self.record,
        );
        let started = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| gateway_llama::LlamaError::Setup {
                message: format!(
                    "model \"{name}\": cannot start the load's async runtime ({error})"
                ),
            })
            .and_then(|runtime| runtime.block_on(self.fallback.start(&launch, &self.models)));
        match started {
            Ok(started) => {
                let listing = Listing {
                    context: started.context.or(model.context),
                    thinking: Thinking::of(
                        fields.kind.never_thinks(),
                        model.thinking.as_deref(),
                        started.template.as_deref(),
                    ),
                    own_limit,
                    fields,
                    file: facts,
                };
                if listing.context.is_none() {
                    tracing::warn!(
                        "model \"{name}\": its context is unknown, so /v1/models does not list it"
                    );
                }
                let key = started.key().to_owned();
                let upstream = Upstream {
                    port: started.port,
                    key: key.clone(),
                    template: started.template.as_deref().map(Template::read),
                    words: crate::llama::words::Cell::default(),
                };
                let launched = Launched::new(model, inputs, options.clone(), (file, program));
                self.restore_and_record(name, launched, (started.port, &key));
                if self.models.ready(name, listing, upstream) {
                    watch(self.models.clone(), name.to_owned(), started.server);
                    Outcome::Ready
                } else {
                    started.server.stop();
                    self.models.cancelled(name, true);
                    Outcome::Cancelled
                }
            }
            Err(error) if error.is_stopping() => Outcome::Stopping,
            Err(_) if self.models.is_cancelled(name) => {
                // A half-started model server was stopped if one was started.
                self.models.cancelled(name, self.models.has_server(name));
                Outcome::Cancelled
            }
            Err(error) => {
                let reason = error.to_string();
                self.fail(name, &reason);
                Outcome::Failed(reason)
            }
        }
    }

    /// Restores the kept saved conversations if they belong to this start
    /// of `name`, before it is marked ready, and records how its
    /// model server was started.
    pub(in crate::llama) fn restore_and_record(
        &self,
        name: &str,
        launched: Launched,
        (port, key): (u16, &str),
    ) {
        let (file, program, options) = launched.run();
        self.saves.restore_blocking(
            (name, file, program, options.args()),
            (port, key),
            self.models.helper_layers(name).is_some(),
        );
        self.models.launched_as(name, launched);
    }

    /// What a load's options are worked out from with the build's `help`,
    /// kept with the model to compare later loads with this one.
    fn inputs(
        &self,
        help: std::sync::Arc<help::Help>,
        kind: ModelKind,
        name: &str,
    ) -> options::Inputs {
        options::Inputs {
            slots: help::slots_folder(&help, &self.slots_dir),
            help,
            hold: self.hold_now(),
            home: self.home.clone(),
            templates: self.templates_dir.clone(),
            embedding: kind == ModelKind::Embedding,
            rerank: kind == ModelKind::Classifier,
            helper_layers: self.models.helper_layers(name),
        }
    }

    /// `[local] pin_in_memory` and `reserve_ram` now.
    pub(crate) fn hold_now(&self) -> crate::settings::Hold {
        *self
            .hold
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Logs `reason` at error level and leaves `name` `failed` with it,
    /// forgetting a processor fallback it kept.
    pub(crate) fn fail(&self, name: &str, reason: &str) {
        tracing::error!("{reason}");
        self.models.failed(name, reason);
        self.models.forget_fallback(name);
    }
}

/// Watches the ready model server `server` of `name` on a thread of its
/// own until it exits or is stopped. An exit the Gateway did not ask for is
/// logged with its last output and leaves the model `failed`.
fn watch(models: Models, name: String, server: Arc<Server>) {
    let watched = name.clone();
    let watching = thread::Builder::new()
        .name("llama-watch".to_owned())
        .spawn(move || {
            loop {
                thread::sleep(WATCH_EVERY);
                if models.is_stopping() || server.was_stopped() {
                    return;
                }
                if let Some(status) = server.exited() {
                    // A stop that came after the check above is not a crash.
                    if models.is_stopping() || server.was_stopped() {
                        return;
                    }
                    noticed(&models, &name, &server, status);
                    return;
                }
            }
        });
    if let Err(error) = watching {
        tracing::warn!("cannot watch the model server of \"{watched}\": {error}");
    }
}

/// The ready model server `server` of `name` exited with `status` without
/// being stopped: its chat template file is deleted at once, before a new
/// start of the model could write it again; unless that was
/// noticed already, it is logged with its last 10 output lines and the
/// model is `failed`. Letting go of it removes its record
/// entry.
fn noticed(models: &Models, name: &str, server: &Arc<Server>, status: ExitStatus) {
    server.remove_template();
    let mut text =
        format!("model \"{name}\": llama-server exited unexpectedly ({status}). Last output:");
    for line in server.last_output(DIED_LINES) {
        text.push('\n');
        text.push_str(&line);
    }
    if models.died(name, server) {
        tracing::warn!("{text}");
    }
}

/// Checks, before the ready model `name` is used, that its model server
/// still runs, and notices it if it has exited.
pub(crate) fn notice_if_exited(models: &Models, name: &str) {
    if let Some(server) = models.unnoticed_exit(name)
        && let Some(status) = server.exited()
    {
        noticed(models, name, &server, status);
    }
}

#[cfg(test)]
#[path = "load-tests.rs"]
mod tests;
