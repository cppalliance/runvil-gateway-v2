//! A temporary folder per test.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use crate::FakeError;

/// How long removing keeps retrying: on Windows a process that has just
/// exited, or a virus scanner, can hold its files for a moment.
const REMOVE_DEADLINE: Duration = Duration::from_secs(10);

/// A test's own folder inside the computer's temporary folder, named from the
/// test, the process id and a counter. Call [`TestDir::remove`] at the
/// end of the test; dropping it without that removes it too, but cannot fail
/// the test.
#[derive(Debug)]
pub struct TestDir {
    root: PathBuf,
    removed: bool,
}

impl TestDir {
    /// Makes a fresh, empty folder for the test `test_name`.
    ///
    /// # Errors
    ///
    /// When the folder cannot be made (one of the same name exists, for one).
    pub fn new(test_name: &str) -> Result<Self, FakeError> {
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
        let root =
            std::env::temp_dir().join(format!("rgw-fakes-{name}-{}-{count}", std::process::id()));
        fs::create_dir(&root).map_err(|source| FakeError::Io {
            action: "make the test folder",
            path: root.clone(),
            source,
        })?;
        Ok(Self {
            root,
            removed: false,
        })
    }

    /// The folder.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.root
    }

    /// A path inside the folder.
    #[must_use]
    pub fn join(&self, relative: impl AsRef<Path>) -> PathBuf {
        self.root.join(relative)
    }

    /// Makes the folder `relative` (and its parents) inside, and returns it.
    ///
    /// # Errors
    ///
    /// When it cannot be made.
    pub fn make_dir(&self, relative: impl AsRef<Path>) -> Result<PathBuf, FakeError> {
        let path = self.root.join(relative);
        fs::create_dir_all(&path).map_err(|source| FakeError::Io {
            action: "make",
            path: path.clone(),
            source,
        })?;
        Ok(path)
    }

    /// Removes the folder and checks it is gone.
    ///
    /// # Errors
    ///
    /// When it cannot be removed, or is still there afterwards.
    pub fn remove(mut self) -> Result<(), FakeError> {
        self.removed = true;
        remove_tree(&self.root)
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        if !self.removed
            && let Err(error) = remove_tree(&self.root)
        {
            eprintln!("{error}");
        }
    }
}

/// Removes `path`, retrying until [`REMOVE_DEADLINE`], and checks it is gone.
fn remove_tree(path: &Path) -> Result<(), FakeError> {
    let deadline = Instant::now() + REMOVE_DEADLINE;
    loop {
        match fs::remove_dir_all(path) {
            Ok(()) => break,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => break,
            Err(source) if Instant::now() >= deadline => {
                return Err(FakeError::Io {
                    action: "remove the test folder",
                    path: path.to_path_buf(),
                    source,
                });
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
    if path.exists() {
        return Err(FakeError::Process(format!(
            "the test folder {} is still there after it was removed",
            path.display()
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::TestDir;

    #[test]
    fn test_dirs_are_separate_and_removed() {
        let first = TestDir::new("separate").unwrap();
        let second = TestDir::new("separate").unwrap();
        assert_ne!(first.path(), second.path());
        assert!(first.path().starts_with(std::env::temp_dir()));
        std::fs::write(first.make_dir("a/b").unwrap().join("f"), b"x").unwrap();
        let path = first.path().to_path_buf();
        first.remove().unwrap();
        assert!(!path.exists());
        second.remove().unwrap();
    }
}
