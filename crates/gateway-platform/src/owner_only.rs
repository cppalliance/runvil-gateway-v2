//! A new file only its owner may read (S-2.13: `secret.key`, and the saved
//! keys' file and its temporary copies). On Linux and macOS it is made with
//! mode 0600. On Windows (the owner's answer, OVERNIGHT-DECISIONS.md 358)
//! it is made with its own access list from the start: one entry giving
//! the account that runs the Gateway full access, nothing inherited from
//! its folder, and no sharing while it is open, so another account never
//! has a moment to open it. Only that file is affected; no Windows setting,
//! account or policy is touched, and nobody is signed in.
//!
//! The file must not exist: a file or link already at that name makes the
//! creation fail rather than be followed.

use crate::error::PlatformError;
use std::fs::File;
use std::io;
use std::path::Path;

/// Makes the new file `path` (it must not exist), readable and writable by
/// its owner only, open for writing.
///
/// # Errors
/// Returns [`PlatformError::Io`] if `path` already exists or cannot be created
/// with owner-only permissions.
pub fn create_owner_only(path: &Path) -> Result<File, PlatformError> {
    create_io(path).map_err(PlatformError::from)
}

pub(crate) fn create_io(path: &Path) -> io::Result<File> {
    #[cfg(windows)]
    {
        windows::create(path)
    }
    #[cfg(not(windows))]
    {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        options.open(path)
    }
}

/// Returns `true` on Unix when `path` is an existing regular file with no
/// group or other permission bits (`0o077 == 0`).
#[cfg(unix)]
#[expect(
    clippy::verbose_bit_mask,
    reason = "Unix mode bits read clearly as & 0o077 == 0"
)]
pub(crate) fn existing_is_owner_only_unix(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::symlink_metadata(path)
        .is_ok_and(|meta| meta.file_type().is_file() && meta.permissions().mode() & 0o077 == 0)
}

/// Whether only the owner may read `path`: on Windows, a protected access
/// list with one entry, for the account running this process; elsewhere,
/// no permission for the group or others.
#[cfg(any(test, feature = "test-support"))]
#[doc(hidden)]
#[cfg_attr(
    unix,
    expect(
        clippy::verbose_bit_mask,
        reason = "Unix mode bits read clearly as & 0o077 == 0"
    )
)]
pub fn only_owner(path: &Path) -> Result<bool, PlatformError> {
    #[cfg(windows)]
    {
        windows::only_owner(path).map_err(PlatformError::from)
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        Ok(std::fs::metadata(path)?.permissions().mode() & 0o077 == 0)
    }
}

/// Test helper on Windows verifying an open file handle's DACL.
#[cfg(all(any(test, feature = "test-support"), windows))]
#[doc(hidden)]
pub use windows::only_owner_file;

#[cfg(windows)]
#[path = "owner_only_windows.rs"]
mod windows;
