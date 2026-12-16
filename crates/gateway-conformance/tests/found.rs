//! Models already on the computer (SPEC section 19), checked
//! from outside, one module per part. In `found/protected.rs` (part 22a):
//! other apps' folders are places the test safeguard checks at start
//! (R-41.3), and a folder setting inside another app's private folder stops
//! start-up (S-2.16, S-2.19). In `found/hf_cache.rs` (part 22b): the models
//! in the Hugging Face cache are listed, and the cache is only read (S-19.6).
//! In `found/models_folder.rs` and `found/loads.rs` (part 22c): files put
//! into the models folder, hidden models, the default cache when another is
//! set, and a cache model loading from the cache (S-19.8, S-19.5, S-19.40,
//! S-19.4). In `found/others.rs` (part 22d): LM Studio's, Ollama's and
//! Hermes' models, an Ollama tag loading through a link, not a copy, and a
//! tag pulled again loading its new file (S-19.10 to S-19.14, S-19.46). In
//! `found/scan.rs` (part 22e): scan folders from `[local] scan_dirs` and
//! `--scan-dir` (S-1.5, S-19.15 to S-19.17). In `found/remove.rs` (part
//! 22f): Remove from disk refuses each kind found outside the Gateway's own
//! files with its words and deletes a file put into the models folder by
//! hand (S-19.24 to S-19.28, S-19.43), and the unused companion files are
//! always none (S-19.27). In `found/browse.rs` (part 22h): suggested folders
//! and the folder browser, inside the test's own folder only (S-19.20 to
//! S-19.23). In `found/caches.rs` (part 22i): cache sizes and the Hugging
//! Face cache's breakdown, only read (S-19.33 to S-19.37). In
//! `found/clear.rs` (part 22j): clearing the Gateway's own caches in the
//! test's own home, every other cache refused and untouched (S-19.38).
//!
//! In part 22a's tests other apps' folders are only ever named as text: a
//! place outside the temporary folder is a folder at its drive's root that
//! no test makes or looks at ([`tests::outside`]), and a private folder is
//! named inside the test's own folder and never made. Part 22b's Hugging
//! Face caches, and part 22d's LM Studio, Ollama and Hermes folders, are
//! stand-ins made inside the test's own folder, checked untouched at the
//! end. Nothing reads the real LM Studio, Ollama, Hermes or Hugging Face
//! folders, and no Ollama or LM Studio server is ever asked anything.

// Helpers unwrap like the tests do, so they sit in a test module, where
// clippy allows it.
#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use gateway_conformance::{Finished, GatewayCommand, TestHome};

    /// For a Gateway expected to stop by itself.
    pub(super) const EXIT_TIMEOUT: Duration = Duration::from_secs(30);
    /// For a Gateway the safeguard must stop at once.
    pub(super) const REFUSAL_DEADLINE: Duration = Duration::from_secs(5);

    /// Compare native paths, allowing Windows separator and case variants.
    pub(super) fn same_path(shown: &str, path: &std::path::Path) -> bool {
        let shown = std::path::Path::new(shown);
        if cfg!(windows) {
            shown
                .components()
                .map(|part| part.as_os_str().to_ascii_lowercase())
                .eq(path
                    .components()
                    .map(|part| part.as_os_str().to_ascii_lowercase()))
        } else {
            shown == path
        }
    }

    /// `<drive root>/gateway-v2-outside/<name>` on the temporary folder's
    /// drive: outside the temporary folder, worked out as text only, never
    /// made or looked at.
    pub(super) fn outside(name: &str) -> PathBuf {
        let temp = std::env::temp_dir();
        let root = temp.ancestors().last().unwrap().to_path_buf();
        root.join("gateway-v2-outside").join(name)
    }

    /// Runs the Gateway with the harness's own place check skipped, so the
    /// Gateway judges the places itself, and expects the safeguard to refuse
    /// before it touches its temporary home. Gives standard error.
    pub(super) fn expect_refusal(home: &TestHome, command: GatewayCommand<'_>) -> String {
        let Finished { status, stderr, .. } = command
            .skip_place_check_for_safeguard_test()
            .run(REFUSAL_DEADLINE)
            .unwrap();
        assert!(!status.success(), "the Gateway started: {stderr}");
        assert!(!stderr.trim().is_empty(), "no message");
        for line in stderr.lines() {
            assert!(line.starts_with("test safeguard: "), "{line}");
        }
        assert!(
            !home.home().join(".runvil").exists(),
            "the Gateway touched its temporary home before refusing"
        );
        stderr
    }
}

#[cfg(test)]
#[path = "found/protected.rs"]
mod protected;

#[cfg(test)]
#[path = "found/hf_cache.rs"]
mod hf_cache;

#[cfg(test)]
#[path = "found/models_folder.rs"]
mod models_folder;

#[cfg(test)]
#[path = "found/loads.rs"]
mod loads;

#[cfg(test)]
#[path = "found/others.rs"]
mod others;

#[cfg(test)]
#[path = "found/scan.rs"]
mod scan;

#[cfg(test)]
#[path = "found/reveal.rs"]
mod reveal;

#[cfg(test)]
#[path = "found/remove.rs"]
mod remove;

#[cfg(test)]
#[path = "found/browse.rs"]
mod browse;

#[cfg(test)]
#[path = "found/caches.rs"]
mod caches;

#[cfg(test)]
#[path = "found/clear.rs"]
mod clear;

#[cfg(test)]
#[path = "found/scan_apply.rs"]
mod scan_apply;
