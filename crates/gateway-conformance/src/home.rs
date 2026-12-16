//! A temporary folder per test.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::HarnessError;

/// How long removing a test folder keeps retrying: on Windows a process that
/// has just exited, or a virus scanner, can hold its files for a moment.
const REMOVE_DEADLINE: Duration = Duration::from_secs(10);

/// A test's own folder inside the computer's temporary folder, named from the
/// test, the process id and a counter. It holds the Gateway's home folder
/// (`home`) and serves as its temporary folder. Call [`TestHome::remove`] at
/// the end of the test; dropping it without that removes it too, but cannot
/// fail the test.
#[derive(Debug)]
pub struct TestHome {
    root: PathBuf,
    removed: bool,
}

impl TestHome {
    /// Makes a fresh folder for the test `test_name`.
    ///
    /// # Errors
    ///
    /// When the folder or its `home` folder cannot be made (a folder of the
    /// same name already exists, for one).
    pub fn new(test_name: &str) -> Result<Self, HarnessError> {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let count = COUNTER.fetch_add(1, Ordering::Relaxed);
        let name: String = test_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let root = std::env::temp_dir().join(format!("rgw-{name}-{}-{count}", std::process::id()));
        fs::create_dir(&root).map_err(|source| HarnessError::Io {
            action: "make the test folder",
            path: root.clone(),
            source,
        })?;
        let home = Self {
            root,
            removed: false,
        };
        fs::create_dir(home.home()).map_err(|source| HarnessError::Io {
            action: "make the home folder",
            path: home.home(),
            source,
        })?;
        Ok(home)
    }

    /// The test folder; the Gateway's temporary folder.
    #[must_use]
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The Gateway's home folder, `<root>/home`.
    #[must_use]
    pub fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    /// Removes the folder and checks it is gone.
    ///
    /// # Errors
    ///
    /// When it cannot be removed, or is still there afterwards.
    pub fn remove(mut self) -> Result<(), HarnessError> {
        self.removed = true;
        remove_tree(&self.root)
    }
}

impl Drop for TestHome {
    fn drop(&mut self) {
        if !self.removed
            && let Err(error) = remove_tree(&self.root)
        {
            eprintln!("{error}");
        }
    }
}

/// Runs `step` until it succeeds, retrying for [`REMOVE_DEADLINE`]: on
/// Windows a process that has just exited, or a virus scanner, can hold a
/// folder's files for a moment.
fn with_retries(
    action: &'static str,
    path: &Path,
    mut step: impl FnMut() -> std::io::Result<()>,
) -> Result<(), HarnessError> {
    let deadline = Instant::now() + REMOVE_DEADLINE;
    loop {
        match step() {
            Ok(()) => return Ok(()),
            Err(source) if Instant::now() >= deadline => {
                return Err(HarnessError::Io {
                    action,
                    path: path.to_path_buf(),
                    source,
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

/// Removes `path`, retrying until [`REMOVE_DEADLINE`], and checks it is gone.
fn remove_tree(path: &Path) -> Result<(), HarnessError> {
    with_retries(
        "remove the test folder",
        path,
        || match fs::remove_dir_all(path) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            other => other,
        },
    )?;
    if path.exists() {
        return Err(HarnessError::NotRemoved(path.to_path_buf()));
    }
    Ok(())
}

/// Renames the folder `from` to `to` inside a test folder, retrying for as
/// long as removing a test folder does (10 seconds), for the same reason.
///
/// # Errors
///
/// When it still cannot be renamed after that.
pub fn rename_folder(from: &Path, to: &Path) -> Result<(), HarnessError> {
    with_retries("rename the folder", from, || fs::rename(from, to))
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::time::Duration;

    use super::{TestHome, rename_folder};

    #[test]
    fn a_folder_held_open_for_a_moment_is_still_renamed() {
        let home = TestHome::new("a_folder_held_open_for_a_moment_is_still_renamed").unwrap();
        let from = home.root().join("from");
        let to = home.root().join("to");
        fs::create_dir(&from).unwrap();
        fs::write(from.join("file"), "x").unwrap();
        let held = hold_open(&from.join("file"));
        assert!(
            cfg!(not(windows)) || fs::rename(&from, &to).is_err(),
            "the open file did not stop a plain rename, so this test shows nothing"
        );
        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        rename_folder(&from, &to).unwrap();
        release.join().unwrap();
        assert!(!from.exists() && to.join("file").is_file());
        home.remove().unwrap();
    }

    /// Opens `path` so that, on Windows, nothing may delete or move it
    /// while it is open.
    fn hold_open(path: &std::path::Path) -> fs::File {
        let mut options = fs::OpenOptions::new();
        options.read(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            options.share_mode(0x1);
        }
        options.open(path).unwrap()
    }
}
