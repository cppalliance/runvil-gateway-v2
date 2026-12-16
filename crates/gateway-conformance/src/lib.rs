//! Outside-only tests of the built `runvil-gateway` executable.
//!
//! The library is the harness the tests use: [`TestHome`] makes a temporary
//! folder per test (REQUIREMENTS R-40), [`GatewayCommand`] starts the built
//! executable in it with every folder variable pointed inside and the
//! variables of R-42 cleared, after checking that every folder the Gateway
//! would use is inside the test folder, and [`RunningGateway`] stops only the
//! process it started, by its handle. [`gateway_exe`] finds an
//! up-to-date executable, and [`GatewayCommand::like_workshop`] starts it as
//! Workshop does. [`http`] speaks raw HTTP over a socket as
//! Workshop's discovery code does, [`events`] reads an event stream block
//! by block, and [`discovery`] reads `gateway.json` and waits for it to go
//! live. [`process`] reads when a process started. This crate never
//! depends on the `gateway` crate.

pub mod discovery;
mod env;
pub mod events;
mod exe;
mod home;
pub mod http;
mod launch;
mod places;
pub mod process;
mod settings;

use std::io;
use std::path::PathBuf;
use std::time::Duration;

pub use env::{CLEARED, NO_GITHUB, NO_NVIDIA_SMI, NO_SHEET, gateway_environment, github_is_local};
pub use exe::{fake_exe, gateway_exe};
pub use home::{TestHome, rename_folder};
pub use launch::{Finished, GatewayCommand, NETWORK_VARIABLE, RunningGateway, run_program};
pub use places::{Place, gateway_places};
pub use settings::{NO_HF, hf_is_local, select_profile, state_file_beside, test_settings_text};

/// Something the harness could not do.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum HarnessError {
    /// A file operation failed.
    #[error("cannot {action} {}: {source}", path.display())]
    Io {
        /// What was being done.
        action: &'static str,
        /// Where.
        path: PathBuf,
        /// What went wrong.
        source: io::Error,
    },
    /// A test folder is still there after it was removed.
    #[error("the test folder {} is still there after it was removed", .0.display())]
    NotRemoved(PathBuf),
    /// A folder the Gateway would use is outside the test folder, so it was
    /// not started.
    #[error(
        "refusing to start a Gateway: the {name} {} is not inside the test folder {}",
        path.display(),
        root.display()
    )]
    Outside {
        /// What the place is.
        name: &'static str,
        /// Where it is.
        path: PathBuf,
        /// The test folder.
        root: PathBuf,
    },
    /// The Gateway's `RUNVIL_GITHUB_API_URL` is missing, empty or off this
    /// computer, so it was not started.
    #[error(
        "refusing to start a Gateway: its RUNVIL_GITHUB_API_URL ({0:?}) is not an address on this computer, so it could reach the real GitHub"
    )]
    GithubOffThisComputer(String),
    /// The Gateway's `RUNVIL_MODELS_SHEET_URL` is missing, empty or off
    /// this computer, so it was not started.
    #[error(
        "refusing to start a Gateway: its RUNVIL_MODELS_SHEET_URL ({0:?}) is not an address on this computer, so it could download the real cloud model sheet"
    )]
    SheetOffThisComputer(String),
    /// The Gateway's `[hf] base_url` is unset, empty or off this computer,
    /// so it was not started.
    #[error(
        "refusing to start a Gateway: its Hugging Face address ({0}) is not an address on this computer, so it could reach the real Hugging Face"
    )]
    HfOffThisComputer(String),
    /// A test asked for the real network
    /// ([`crate::GatewayCommand::real_network`]), but the test runner does
    /// not allow it.
    #[error(
        "refusing to start a Gateway on the real network: set RUNVIL_GATEWAY_TEST_NETWORK=1 on the test runner to allow it"
    )]
    NetworkNotAllowed,
    /// A test asked for the real network and for skipping the place check
    /// together, which is never allowed.
    #[error(
        "refusing to start a Gateway on the real network without checking its folders: real_network and skip_place_check_for_safeguard_test do not go together"
    )]
    NetworkWithoutPlaceCheck,
    /// The executable could not be built or found, or has no safeguard.
    #[error("{0}")]
    Executable(String),
    /// The Gateway did not finish in time; it was stopped by its handle.
    #[error("runvil-gateway did not finish within {0:?}; it was stopped")]
    Timeout(Duration),
    /// A response broke the HTTP framing Workshop relies on.
    #[error("bad response: {0}")]
    Protocol(String),
    /// The Gateway's `gateway.json` did not go live.
    #[error("{0}")]
    NotLive(String),
}
