//! The swap installer's tests.
//! Every test makes a made-up Runvil install in its own temporary folder and
//! removes it afterwards; installers carry small stand-in files in place of
//! the real Gateway. The spec does not describe the installer, so no test
//! names a spec ID.
//!
//! Helpers unwrap like the tests do, so every module is a test module,
//! where clippy allows it.

#[cfg(test)]
#[cfg(windows)]
#[path = "swap/finding.rs"]
mod finding;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/payload.rs"]
mod payload;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/program.rs"]
mod program;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/putting_in.rs"]
mod putting_in;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/questions.rs"]
mod questions;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/running.rs"]
mod running;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/runvil_copy.rs"]
mod runvil_copy;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/safeguard.rs"]
mod safeguard;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/support.rs"]
mod support;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/switcher.rs"]
mod switcher;
#[cfg(test)]
#[cfg(windows)]
#[path = "swap/switching_back.rs"]
mod switching_back;
