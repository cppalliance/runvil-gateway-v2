use super::Mover;
use super::SystemRename;
use super::create_new;
use super::replace;
use super::replace_with;
use super::temp_beside;
use crate::llama::scratch::Scratch;
use std::cell::Cell;
use std::fs;
use std::io;
use std::path::Path;
use std::path::PathBuf;
/// The names in `folder`, sorted.
fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// A file `name` holding `text` in `scratch`.
fn file(scratch: &Scratch, name: &str, text: &str) -> PathBuf {
    let path = scratch.join(name);
    fs::write(&path, text).unwrap();
    path
}

/// A rename that fails every time.
struct Failing;

impl Mover for Failing {
    fn rename(&self, _: &Path, _: &Path) -> io::Result<()> {
        Err(io::Error::other("the rename fails"))
    }

    fn replaces(&self) -> bool {
        true
    }
}

/// A rename that never replaces a file (as on a system whose rename
/// cannot), and fails the move of the new file into place when told to.
struct NoReplace {
    fail_new: bool,
    calls: Cell<usize>,
}

impl Mover for NoReplace {
    fn rename(&self, from: &Path, to: &Path) -> io::Result<()> {
        self.calls.set(self.calls.get() + 1);
        if to.exists() {
            return Err(io::Error::from(io::ErrorKind::AlreadyExists));
        }
        let new_into_place = from.to_string_lossy().ends_with(".rv-tmp");
        if new_into_place && self.fail_new {
            return Err(io::Error::other("the new file cannot be put in place"));
        }
        fs::rename(from, to)
    }

    fn replaces(&self) -> bool {
        false
    }
}

#[test]
fn s2_33_a_new_file_replaces_the_old_one_whole_and_leaves_no_temp_file() {
    let scratch = Scratch::new("safe-write-replace");
    let path = file(&scratch, "gateway.state.toml", "old\n");
    replace(&path, b"new\n").unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new\n");
    assert_eq!(names(scratch.path()), ["gateway.state.toml"]);
    // A file that was not there is written too.
    let fresh = scratch.join("gateway.secrets.toml");
    replace(&fresh, b"fresh\n").unwrap();
    assert_eq!(fs::read_to_string(&fresh).unwrap(), "fresh\n");
    assert_eq!(
        names(scratch.path()),
        ["gateway.secrets.toml", "gateway.state.toml"]
    );
}

#[test]
fn s2_33_a_failed_write_leaves_the_old_file_and_no_temp_file() {
    let scratch = Scratch::new("safe-write-failed");
    let path = file(&scratch, "gateway.state.toml", "old\n");
    // The temporary file cannot be written: a folder is in its place.
    let blocked = scratch.join("blocked.rv-tmp");
    fs::create_dir(&blocked).unwrap();
    assert!(replace_with(&path, &blocked, b"new\n", &SystemRename).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    fs::remove_dir(&blocked).unwrap();
    assert_eq!(names(scratch.path()), ["gateway.state.toml"]);
    // The rename fails.
    let temp = temp_beside(&path).unwrap();
    assert!(replace_with(&path, &temp, b"new\n", &Failing).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(names(scratch.path()), ["gateway.state.toml"]);
}

#[test]
fn s2_33_where_a_rename_cannot_replace_the_old_file_is_put_back() {
    let scratch = Scratch::new("safe-write-put-back");
    let path = file(&scratch, "gateway.toml", "old\n");
    let refusing = NoReplace {
        fail_new: true,
        calls: Cell::new(0),
    };
    assert!(replace_with(&path, &temp_beside(&path).unwrap(), b"new\n", &refusing).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(names(scratch.path()), ["gateway.toml"]);
    // Moved aside, the new one put in place, the old one put back.
    assert_eq!(refusing.calls.get(), 3);
    // When the new one can be put in place, the backup goes.
    let working = NoReplace {
        fail_new: false,
        calls: Cell::new(0),
    };
    replace_with(&path, &temp_beside(&path).unwrap(), b"new\n", &working).unwrap();
    assert_eq!(fs::read_to_string(&path).unwrap(), "new\n");
    assert_eq!(names(scratch.path()), ["gateway.toml"]);
    // With no old file there is nothing to move aside.
    let fresh = scratch.join("fresh.toml");
    let counted = NoReplace {
        fail_new: false,
        calls: Cell::new(0),
    };
    replace_with(&fresh, &temp_beside(&fresh).unwrap(), b"fresh\n", &counted).unwrap();
    assert_eq!(counted.calls.get(), 1);
    assert!(SystemRename.replaces());
}

#[test]
fn s2_33_c12_1_a_first_run_file_never_replaces_one_that_is_there() {
    let scratch = Scratch::new("safe-write-create-new");
    let path = scratch.join("gateway.toml");
    assert!(create_new(&path, &temp_beside(&path).unwrap(), b"first\n").unwrap());
    assert!(!create_new(&path, &temp_beside(&path).unwrap(), b"second\n").unwrap());
    assert_eq!(fs::read_to_string(&path).unwrap(), "first\n");
    assert_eq!(names(scratch.path()), ["gateway.toml"]);
}

#[test]
fn s2_33_temporary_names_are_random_and_sit_beside_the_file() {
    let path = Path::new("folder").join("gateway.toml");
    let (one, two) = (temp_beside(&path).unwrap(), temp_beside(&path).unwrap());
    assert_ne!(one, two);
    assert_eq!(one.parent(), path.parent());
    let name = one.file_name().unwrap().to_string_lossy().into_owned();
    let middle = name
        .strip_prefix("gateway.toml.")
        .and_then(|rest| rest.strip_suffix(".rv-tmp"))
        .unwrap_or_else(|| panic!("{name}"));
    // 16 random hexadecimal digits from the system's random source, not
    // the process id: a name no other program can guess ahead.
    assert_eq!(middle.len(), 16, "{name}");
    assert!(
        middle.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{name}"
    );
    assert!(!middle.contains(&std::process::id().to_string()), "{name}");
}

#[test]
fn s2_33_a_file_planted_at_the_temporary_name_fails_the_write_untouched() {
    let scratch = Scratch::new("safe-write-planted");
    let path = file(&scratch, "gateway.secrets.toml", "old\n");
    let temp = temp_beside(&path).unwrap();
    fs::write(&temp, "planted\n").unwrap();
    assert!(replace_with(&path, &temp, b"new\n", &SystemRename).is_err());
    assert_eq!(fs::read_to_string(&path).unwrap(), "old\n");
    assert_eq!(fs::read_to_string(&temp).unwrap(), "planted\n");
}
