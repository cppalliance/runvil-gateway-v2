//! Unified typed error enum and cause-chain formatting for `gateway-platform`.

use std::error::Error;
use std::io;
use std::path::PathBuf;
use std::time::Duration;

/// Formats `limit` in words: whole seconds as `N s`, anything else as `N ms`.
pub(crate) fn format_span(limit: Duration) -> String {
    if limit.subsec_nanos() == 0 {
        format!("{} s", limit.as_secs())
    } else {
        format!("{} ms", limit.as_millis())
    }
}

fn format_scan_private(setting_and_path: Option<&(String, String)>) -> String {
    const REASON: &str =
        "is inside another app's private folder, which the Gateway never reads or writes.";
    match setting_and_path {
        Some((setting, path)) => format!("{setting} ({path}) {REASON}"),
        None => REASON.to_owned(),
    }
}

/// Errors produced by `gateway-platform` operations.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum PlatformError {
    /// A boot instant precedes the Unix epoch.
    #[error("the boot time cannot be written: {0}")]
    BootTimeBeforeEpoch(#[source] std::time::SystemTimeError),
    /// A boot instant in seconds overflows `i64`.
    #[error("the boot time cannot be written: {0}")]
    BootTimeOutOfRange(#[source] std::num::TryFromIntError),
    /// A boot instant lies outside RFC 3339's representable calendar range.
    #[error("the boot time cannot be written: {0}")]
    BootTimeRange(#[source] time::error::ComponentRange),
    /// Formatting a boot instant as RFC 3339 failed.
    #[error("the boot time cannot be written: {0}")]
    BootTimeFormat(#[source] time::error::Format),
    /// A named file operation failed.
    #[error("cannot {action} {}", path.display())]
    FileIo {
        /// The operation attempted (`read`, `write`, `replace`, `remove`).
        action: &'static str,
        /// The path involved.
        path: PathBuf,
        /// Underlying OS I/O error.
        #[source]
        source: io::Error,
    },
    /// An I/O error occurred.
    #[error(transparent)]
    Io(#[from] io::Error),
    /// Removing an existing staging or download directory failed.
    #[error("cannot empty {} ({source})", path.display())]
    EmptyDir {
        /// Directory being emptied.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },
    /// Creating a directory failed.
    #[error("cannot make {} ({source})", path.display())]
    CreateDir {
        /// Directory being created.
        path: PathBuf,
        /// Underlying OS error.
        #[source]
        source: io::Error,
    },
    /// A child process could not be started.
    #[error("{0}")]
    SpawnStart(#[source] io::Error),
    /// Creating a dedicated process-tree job object failed.
    #[error("could not resume it: {0}")]
    SpawnJob(#[source] io::Error),
    /// Placing a suspended child into its dedicated job object failed.
    #[error("could not resume it: could not place it in a job: {0}")]
    SpawnPlaceJob(#[source] io::Error),
    /// Resuming a suspended child's main thread failed via the OS API.
    #[error("could not resume it: {0}")]
    SpawnResumeIo(#[source] io::Error),
    /// No thread belonging to a newly created suspended process was found.
    #[error("could not resume it: no thread of process {pid} was found")]
    SpawnNoThread {
        /// Process identifier.
        pid: u32,
    },
    /// A bounded subprocess exceeded its allowed runtime `limit`.
    #[error("no answer within {}", format_span(*.limit))]
    ProcessTimedOut {
        /// Allowed runtime before termination.
        limit: Duration,
        /// Partial output collected before the post-stop grace period elapsed.
        output: String,
    },
    /// Starting or waiting on a bounded subprocess failed.
    #[error("{source}")]
    ProcessFailed {
        /// Underlying spawn or wait failure.
        #[source]
        source: Box<Self>,
        /// Partial output collected before failure, if any.
        output: String,
    },
    /// Spawning a detached process failed.
    #[error("{0}")]
    DetachedSpawn(#[source] io::Error),
    /// Browser launch rejected a URL that is not a plain graphic ASCII `http://` address.
    #[error("the address is not a plain http:// address")]
    InvalidBrowserUrl,
    /// Browser launch was requested on an unsupported operating system.
    #[error("opening a browser is not built for this system")]
    BrowserUnsupportedOs,
    /// The browser-opening program was not found in a trusted system folder.
    #[error("cannot find {name} in a trusted system folder")]
    BrowserProgramMissing {
        /// The program looked for (`xdg-open` or `open`).
        name: &'static str,
    },
    /// Querying Windows' `System32` directory failed.
    #[error("cannot find the System32 folder: {0}")]
    System32Io(#[source] io::Error),
    /// Windows' `GetSystemDirectoryW` kept reporting a growing buffer length.
    #[error("cannot find the System32 folder: its name keeps growing")]
    System32Growing,
    /// An archive path has no `.zip`, `.tar.gz` or `.tgz` extension.
    #[error("unpacking {archive} failed (only .zip, .tar.gz and .tgz files can be unpacked)")]
    ArchiveUnsupportedFormat {
        /// Archive file name.
        archive: String,
    },
    /// An archive entry name would escape the target folder.
    #[error(
        "unpacking {archive} failed (the entry {entry:?} would land outside the staging folder)"
    )]
    ArchiveEntryOutside {
        /// Archive file name.
        archive: String,
        /// Raw entry name.
        entry: String,
    },
    /// A tar link entry has an empty link target.
    #[error("unpacking {archive} failed (the link {link:?} names nothing)")]
    ArchiveEmptyLink {
        /// Archive file name.
        archive: String,
        /// Link entry path.
        link: String,
    },
    /// A tar link entry points outside the target folder.
    #[error(
        "unpacking {archive} failed (the link {link:?} names {target:?}, which is outside the staging folder)"
    )]
    ArchiveLinkOutside {
        /// Archive file name.
        archive: String,
        /// Link entry path.
        link: String,
        /// Link target path.
        target: String,
    },
    /// A tar entry is not a regular file, directory, or link.
    #[error("unpacking {archive} failed (the entry {entry:?} is not a file, folder or link)")]
    ArchiveEntryKind {
        /// Archive file name.
        archive: String,
        /// Entry path.
        entry: String,
    },
    /// A tar link entry names a target not present as a file in the archive.
    #[error(
        "unpacking {archive} failed (the link {:?} names {:?}, which the archive does not hold as a file)",
        link.display().to_string(),
        target.display().to_string()
    )]
    ArchiveLinkMissingTarget {
        /// Archive file name.
        archive: String,
        /// Link entry path.
        link: PathBuf,
        /// Resolved relative target path.
        target: PathBuf,
    },
    /// Reading a `.zip` archive failed.
    #[error("unpacking {archive} failed ({source})")]
    ArchiveZip {
        /// Archive file name.
        archive: String,
        /// Underlying zip parser error.
        #[source]
        source: zip::result::ZipError,
    },
    /// An I/O error occurred while unpacking an archive.
    #[error("unpacking {archive} failed ({source})")]
    ArchiveIo {
        /// Archive file name.
        archive: String,
        /// Underlying OS I/O error.
        #[source]
        source: io::Error,
    },
    /// A release asset listed in GitHub's release metadata answered 404 or 410.
    #[error("release {tag} lists {name} but doesn't have it")]
    GitHubDownloadMissing {
        /// Release tag.
        tag: String,
        /// Asset file name.
        name: String,
    },
    /// Downloading a GitHub release asset failed with a non-200 HTTP status.
    #[error("downloading {name} failed (the server answered {status})")]
    GitHubDownloadStatus {
        /// Asset file name.
        name: String,
        /// HTTP status code.
        status: reqwest::StatusCode,
    },
    /// A GitHub release asset body exceeded the byte length declared by GitHub.
    #[error("downloading {name} failed (the file is longer than the {total} bytes GitHub lists)")]
    GitHubDownloadTooLong {
        /// Asset file name.
        name: String,
        /// Declared asset size in bytes.
        total: u64,
    },
    /// Sending or streaming a GitHub release asset download failed.
    #[error("downloading {name} failed ({})", causes(.source))]
    GitHubDownloadRequest {
        /// Asset file name.
        name: String,
        /// Underlying HTTP transport error.
        #[source]
        source: reqwest::Error,
    },
    /// Writing or syncing a downloaded GitHub release asset failed.
    #[error("downloading {name} failed ({source})")]
    GitHubDownloadIo {
        /// Asset file name.
        name: String,
        /// Underlying OS I/O error.
        #[source]
        source: io::Error,
    },
    /// A downloaded GitHub release asset failed SHA-256 verification twice.
    #[error("{name} checksum mismatch after retry: expected={expected} actual={actual}")]
    GitHubChecksumMismatch {
        /// Asset file name.
        name: String,
        /// Expected lower-case hex SHA-256.
        expected: String,
        /// Actual lower-case hex SHA-256.
        actual: String,
    },
    /// Scan folder path is empty after trimming.
    #[error("Path cannot be empty")]
    ScanDirEmpty,
    /// Scan folder path names a network share, remote drive, or NT device.
    #[error(
        "A network or device path can't be a scan folder: only folders on this computer's drives may be named (Windows would contact the computer it names)."
    )]
    ScanDirNetwork,
    /// Scan folder path lies inside another application's private folder.
    #[error("{}", format_scan_private(.setting_and_path.as_ref()))]
    ScanDirPrivate {
        /// `(setting_name, raw_path)` when the prefix is included (`--scan-dir`), or `None` for bare reason.
        setting_and_path: Option<(String, String)>,
    },
    /// Scan folder path does not exist or lies on an unattached drive letter.
    #[error("Path does not exist")]
    ScanDirMissing,
    /// Scan folder path cannot be canonicalized or listed.
    #[error("Path is not readable")]
    ScanDirUnreadable,
    /// Scan folder path resolves to a file rather than a directory.
    #[error("Path must be a directory, not a file")]
    ScanDirNotDirectory,
    /// Scan folder path resolves to a filesystem root or bare drive.
    #[error("The filesystem root cannot be registered")]
    ScanDirRoot,
    /// Scan folder path contains a credential or configuration directory segment.
    #[error("Credential or configuration directories are not allowed")]
    ScanDirCredential,
    /// Scan folder path lies at or under a protected OS system directory.
    #[error("Path under {} is not allowed", system.display())]
    ScanDirSystem {
        /// Matched system directory.
        system: PathBuf,
    },
    /// A blocking log-source list or read task exceeded its time limit.
    #[error("the log task took too long")]
    LogTaskTimedOut,
    /// A blocking log task panicked on its worker thread.
    #[error("the log task panicked")]
    LogTaskPanicked,
    /// A blocking log task was cancelled before finishing.
    #[error("the log task was cancelled")]
    LogTaskCancelled,
    /// Another log export is already running.
    #[error("another log export is already running")]
    LogExportBusy,
    /// Building a log export exceeded its time limit.
    #[error("the log export took too long")]
    LogExportTimedOut,
    /// Writing a member to the log export ZIP archive failed.
    #[error("{0}")]
    LogExportZip(#[source] zip::result::ZipError),
    /// Reading or writing bytes during log export failed.
    #[error("{0}")]
    LogExportIo(#[source] io::Error),
    /// Generating random bytes from the OS CSPRNG failed.
    #[error("{reason}")]
    Random {
        /// Underlying RNG error description.
        reason: String,
    },
    /// Locating the Windows directory (`explorer.exe`) failed.
    #[error("cannot find the Windows folder: {0}")]
    WindowsDirIo(#[source] io::Error),
    /// Windows' `GetSystemWindowsDirectoryW` kept reporting a growing buffer length.
    #[error("cannot find the Windows folder: its name keeps growing")]
    WindowsDirGrowing,
    /// Windows Explorer was requested on a non-Windows platform.
    #[error("Explorer is only on Windows")]
    ExplorerUnsupportedOs,
}

impl PlatformError {
    /// Partial output captured from a bounded subprocess before it timed out or
    /// failed, or `""` for other error kinds.
    #[must_use]
    pub fn process_output(&self) -> &str {
        match self {
            Self::ProcessTimedOut { output, .. } | Self::ProcessFailed { output, .. } => output,
            _ => "",
        }
    }

    /// Returns `true` when this error is [`PlatformError::LogExportBusy`].
    #[must_use]
    pub fn is_log_export_busy(&self) -> bool {
        matches!(self, Self::LogExportBusy)
    }

    /// Converts this error into an [`io::Error`], unwrapping [`Self::Io`]
    /// directly so OS `ErrorKind` and `raw_os_error` are preserved.
    #[must_use]
    pub fn into_io(self) -> io::Error {
        match self {
            Self::Io(error) => error,
            other => io::Error::other(other),
        }
    }
}

/// `error` and each of its `.source()` causes in order, joined by `": "`.
pub fn causes(error: &dyn Error) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}
