//! Fake outside services for the Gateway's tests (REQUIREMENTS R-46).
//!
//! Small programs, each reached by the Gateway only through settings a
//! user could set:
//!
//! - `fake-llama-server` ([`llama`]): started by the Gateway exactly as it
//!   starts the real llama-server (`[local] llama_server_path`,
//!   `RUNVIL_LLAMA_SERVER`, or unpacked from a zip the fake GitHub serves). A
//!   test steers it with files in a state folder named by a pointer file
//!   beside the program, and reads what it received from record files there.
//! - `fake-hf` ([`hf`]): Hugging Face's file list and file downloads at
//!   `[hf] base_url`.
//! - `fake-github` ([`github`]): llama.cpp's official releases at
//!   `RUNVIL_GITHUB_API_URL`.
//! - `fake-cloudflared` ([`cloudflared`]): Cloudflare's `cloudflared`, put where
//!   the Gateway keeps its own copy or served as the fake GitHub's release
//!   file, so no test runs a real tunnel.
//! - `fake-gpu-tool` ([`gpu_tool`]): `nvidia-smi`, `hipinfo` or `rocminfo`,
//!   copied into a test folder under that name and reached through
//!   `RUNVIL_NVIDIA_SMI` or `PATH`.
//!
//! The library holds the programs' code and what tests need to use them: the
//! settings types (written as JSON files), [`FakeServer`] to start and stop
//! the two web fakes, [`TestDir`] for a temporary folder per test, and
//! the request records ([`record`]), and stand-in folders of other apps
//! with a check that they were left untouched ([`apps`]). This crate never depends on the
//! `gateway` crate.

pub mod apps;
pub mod cloudflared;
pub mod github;
pub mod gpu_tool;
pub mod hf;
mod http;
pub mod llama;
mod process;
pub mod provider;
pub mod record;
mod rerank;
pub mod rule;
mod testdir;

use std::io;
use std::path::PathBuf;

pub use process::{FakeProcess, FakeServer, START_TIMEOUT};
pub use testdir::TestDir;

/// Something a fake, or a test using one, could not do.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum FakeError {
    /// A file or process operation failed.
    #[error("cannot {action} {}: {source}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// Where.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// A settings or record file is not the JSON expected.
    #[error("cannot read {}: {source}", path.display())]
    Json {
        /// The file.
        path: PathBuf,
        /// What is wrong with it.
        source: serde_json::Error,
    },
    /// A fake did not start, answer or stop as expected.
    #[error("{0}")]
    Process(String),
}

/// The lower-case hexadecimal SHA-256 of `bytes`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    use std::fmt::Write as _;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Reads and parses the JSON file at `path`; a missing file gives the
/// default value.
fn read_json_or_default<T: serde::de::DeserializeOwned + Default>(
    path: &std::path::Path,
) -> Result<T, FakeError> {
    match std::fs::read(path) {
        Ok(bytes) => serde_json::from_slice(&bytes).map_err(|source| FakeError::Json {
            path: path.to_path_buf(),
            source,
        }),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(T::default()),
        Err(source) => Err(FakeError::Io {
            action: "read",
            path: path.to_path_buf(),
            source,
        }),
    }
}

/// Writes `value` as JSON to `path`, through a sibling temporary file renamed
/// over it, so a fake never reads half a file.
fn write_json(path: &std::path::Path, value: &impl serde::Serialize) -> Result<(), FakeError> {
    let text = serde_json::to_vec_pretty(value).map_err(|source| FakeError::Json {
        path: path.to_path_buf(),
        source,
    })?;
    let mut temporary = path.as_os_str().to_owned();
    temporary.push(".tmp");
    let temporary = PathBuf::from(temporary);
    std::fs::write(&temporary, text).map_err(|source| FakeError::Io {
        action: "write",
        path: temporary.clone(),
        source,
    })?;
    // On Windows a reader (or a virus scanner) can hold the file for a
    // moment, so the rename is tried again for a little while.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        match std::fs::rename(&temporary, path) {
            Ok(()) => return Ok(()),
            Err(source) if std::time::Instant::now() >= deadline => {
                return Err(FakeError::Io {
                    action: "replace",
                    path: path.to_path_buf(),
                    source,
                });
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(20)),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn sha256_is_lower_case_hex() {
        assert_eq!(
            super::sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
