//! Layer 0 OS, filesystem, subprocess, network, hardware, progress, and
//! logging primitives for `runvil-gateway`.
//!
//! This crate has zero dependencies on other workspace crates and exposes a
//! single flat facade with private internal modules.

mod archive;
mod atomic_write;
mod digest;
mod discovery;
mod error;
mod log;
mod net;
mod owner_only;
mod path_safety;
mod process;
mod progress;
mod shared;
mod system;

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

pub use self::archive::{unpack, unpack_beside};
pub use self::atomic_write::{
    WriteOptions, atomic_create_new, atomic_link_new, atomic_replace, atomic_replace_private,
    atomic_save, sweep_orphans, temp_beside, write_atomic,
};
pub use self::digest::{
    hex_decode, hex_encode, sha256, sha256_file, sha256_file_unless, sha256_hex,
};
pub use self::discovery::{
    InstanceGuard, InstanceLock, Live, Published, live_elsewhere, publish, take_instance_lock,
    withdraw,
};
pub use self::error::{PlatformError, causes};
pub use self::log::mask::{REDACTED, hide_values as hide_secret_values, mask};
pub use self::log::sources::{
    Listed as LogSources, LogRead, Logs, file_name as log_export_file_name,
};
pub use self::log::{KEPT_LOGS, Level, Secrets, Sink, plain_lines, set_by_environment};
pub use self::net::{
    DEFAULT_GITHUB_API, GitHubAsset, download_github_asset, github_redirect_policy,
    github_token_allowed, is_loopback_url, outside_client, trusted_github_file_url, user_agent,
};
pub use self::owner_only::create_owner_only;
pub use self::path_safety::{DrivePlace, Drives, PathPolicy};
pub use self::process::{
    Tree, browser_command, empty_dir, open_url_detached, retried_io, run_stdout_with_limit,
    run_with_limit, spawn_tied, spawn_tree, start_detached, start_detached_with,
};
pub use self::progress::{HEARTBEAT, Progress, Summary, Task, Voice};
pub use self::shared::{Outcome, Shared};
pub use self::system::{
    Card, Hardware, HardwareTools, NvidiaCard, NvidiaMigSlice, Report, System, drive_space,
    free_space, ggml_backend,
};

/// Test-only stand-ins and permission inspectors, compiled only for unit tests
/// or when the `test-support` Cargo feature is enabled.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
pub mod test_support {
    pub use crate::owner_only::only_owner;
    #[cfg(windows)]
    pub use crate::owner_only::only_owner_file;
    pub use crate::path_safety::{FakeDrives, FakeDrivesProbe, StandIn};
}
