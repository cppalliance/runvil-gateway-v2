//! Layer 1 `llama.cpp` server supervision, Vulkan-to-CPU crash fallback,
//! `--help` flag prober, CLI argument and environment builder, `minijinja` AST
//! chat-template validator, and digest-verified GitHub release installer for
//! `runvil-gateway`.
//!
//! Depends only on `gateway-platform` in the workspace and exposes a single
//! flat facade over private internal modules.

mod children;
mod error;
mod extra_args;
mod fallback;
mod find;
mod github;
mod help;
mod hold;
mod install;
mod options;
mod output;
mod place;
mod server;
mod speed;
mod template_check;

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

pub use self::children::Record as ChildrenRecord;
pub use self::error::LlamaError;
pub use self::extra_args::{
    MANAGED as MANAGED_FLAGS, WINDOWS_COMMAND_BUDGET, budget_problem, check as validate_extra_args,
    check_files as validate_extra_arg_files, max_bytes as max_extra_args_bytes,
};
pub use self::fallback::{
    Fallback, Reason as FallbackReason, SharedSource, remove as remove_leftover_copies,
};
pub use self::find::{
    AUTO as AUTO_BACKEND, BACKENDS, Backend, Found, Lookup, NOTHING_FOUND, Platform, Record,
    Source as ProgramSource, automatic_backend, automatic_release_backend,
    check_name as check_backend_name, find as find_binary, read as read_install_record,
    utc_seconds, write as write_install_record,
};
pub use self::github::{GitHub, REPO as LLAMA_GITHUB_REPO, Release, is_build_tag, tag_allowed};
pub use self::help::{
    Cache as HelpCache, HELP_LIMIT, Help, default_parallel_slots, probe as probe_help, slots_folder,
};
pub use self::hold::{Hold, hold_text};
pub use self::install::{
    COMMAND_OPTION as CONFIRM_LARGE_FLAG, Environment as InstallEnv, Request as InstallRequest,
    blocking as install_release_blocking, check_switch_release_build, downloading_progress,
    github_for, percent, release_backend_build, release_backend_size,
};
pub use self::options::{
    GpuLayers, Hold as MemoryHold, Inputs as OptionInputs, LoadOptions, ModelArgsSpec,
    TemplateSource, effective_chat_template, template_path,
};
pub use self::place::{Folders, repair_install};
pub use self::server::{
    CANCELLED, LaunchObserver, LaunchSpec, Limits as LoadLimits, Ports, STOPPING, Server,
    StartPermit, Started, model_bytes_total, server_name, start as start_server,
};
pub use self::speed::Speed;
pub use self::template_check::{
    Kind as TemplateKind, LEVELS as THINKING_LEVELS, Template, Thinking, takes_tools,
    validate as validate_chat_template, validate_for_model as validate_model_template,
};

#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    pub const INSTALL_RECORD_FILE: &str = crate::find::RECORD_FILE;
    pub use crate::find::RecordFields;
    pub use crate::server::{
        StopGate, TestTemplateHandle, has_template_override, put_template_for_test,
    };
}
