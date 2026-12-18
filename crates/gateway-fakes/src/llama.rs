//! The fake llama-server (`fake-llama-server`).
//!
//! The Gateway starts it exactly as it starts the real program, so a test
//! cannot steer it through its command line or environment. Instead:
//!
//! - **The pointer file.** Beside the program sits `fake-llama-server.json`,
//!   `{"state_dir": "<folder>"}`, naming the test's state folder. Without
//!   it the program refuses to start (exit code 2), so it never writes
//!   beside itself (in `target`, say). [`install`] copies the
//!   program into a folder as `llama-server.exe` (`llama-server` elsewhere)
//!   with its pointer file; [`llama_zip`] packs both into a deflated zip shaped
//!   like llama.cpp's builds, for the fake GitHub to serve
//!   ([`llama_zip_with_libraries`] adds empty library stand-ins). A
//!   processor-only copy holds the program and its libraries but
//!   no pointer file: without one beside it, the program reads the state
//!   folder from the variable [`STATE_DIR_VARIABLE`], which a test gives
//!   the Gateway (its model servers inherit its environment).
//! - **The control file**, `control.json` in the state folder ([`Control`]),
//!   is read once at each start: how that start behaves (crash at start,
//!   load slowly, never become ready, exit while ready) and how it answers
//!   chats (canned text,
//!   held until released, crash or error part-way). [`write_control`] writes
//!   it.
//! - **Releasing a held reply:** the test creates the file `release` in the
//!   state folder ([`release`]); every held reply then goes on. A start told
//!   to stay loading ([`Start::load_until_released`]) stays so until the file
//!   `release-load` appears ([`release_load`]).
//! - **The records:** each start appends a line to `runs.jsonl`
//!   ([`RunRecord`]: its arguments, unknown options, port, `LLAMA_API_KEY`);
//!   each request, before it is answered, a line to `requests.jsonl`
//!   ([`crate::record::RequestRecord`]). Read them with [`runs`] and
//!   [`requests`].
//!
//! It serves what the MVP's Gateway asks of llama-server: `GET /health`
//! (503 while loading, then 200; no key needed), `GET /props`,
//! `GET /v1/models`, `POST /v1/chat/completions`, `/v1/completions` and
//! `/v1/responses` (`llama/formats.rs`), plain and streamed, and
//! `POST /apply-template`, `/tokenize` and `/detokenize` (`llama/routes.rs`). Every
//! other route needs `Authorization: Bearer <LLAMA_API_KEY>` when that
//! variable is set, as the real program does. `--help` prints an option list
//! and `--version` a version, as the Gateway reads them;
//! `--list-devices` prints a device list ([`DEVICES`] unless the control
//! file says otherwise, S-12.6).

mod args;
mod chat;
mod control;
mod formats;
mod routes;
mod run;
mod server;

use std::ffi::OsString;
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub use args::{Args, HELP, Mode};
pub use control::{
    BackendError, Control, DEVICES, Hold, PLAIN_TEMPLATE, Reply, RunRecord, Start, StreamError,
    THINKING_TEMPLATE, ToolCallReply,
};
pub use run::Ending;

use crate::FakeError;
use crate::record::{RequestRecord, read_lines};

/// The pointer file's name, beside the program.
pub const POINTER_FILE: &str = "fake-llama-server.json";
/// The control file's name, in the state folder.
pub const CONTROL_FILE: &str = "control.json";
/// The record of starts, in the state folder.
pub const RUNS_FILE: &str = "runs.jsonl";
/// The file whose presence in the state folder releases held replies.
pub const RELEASE_FILE: &str = "release";
/// The variable naming the state folder when no pointer file is beside the
/// program.
pub const STATE_DIR_VARIABLE: &str = "FAKE_LLAMA_SERVER_STATE_DIR";
/// The exit code of a crash in the middle of a reply.
pub const CRASH_CODE: u8 = 3;

/// The name the Gateway looks for: `llama-server.exe` on Windows,
/// `llama-server` elsewhere.
#[must_use]
pub fn program_name() -> &'static str {
    if cfg!(windows) {
        "llama-server.exe"
    } else {
        "llama-server"
    }
}

/// The pointer file's contents.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pointer {
    /// The test's state folder.
    pub state_dir: PathBuf,
}

/// The program's entry point; `args` is its command line without its name.
pub fn main(args: impl Iterator<Item = OsString>) -> Ending {
    run::main(args)
}

/// The state folder named by the pointer file beside the program at
/// `program`, else by [`STATE_DIR_VARIABLE`]; `None` when neither names
/// one.
fn state_dir(program: &Path) -> Option<PathBuf> {
    beside(program).or_else(|| {
        std::env::var_os(STATE_DIR_VARIABLE)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    })
}

/// The state folder named by the pointer file beside the program at
/// `program`; `None` when there is no readable pointer file.
fn beside(program: &Path) -> Option<PathBuf> {
    let bytes = std::fs::read(program.parent()?.join(POINTER_FILE)).ok()?;
    serde_json::from_slice::<Pointer>(&bytes)
        .ok()
        .map(|pointer| pointer.state_dir)
}

/// Copies the built fake `exe` into `dir` under the name the Gateway looks
/// for, with a pointer file naming `state_dir`, and returns the copy's path.
///
/// # Errors
///
/// When a file cannot be copied or written.
pub fn install(exe: &Path, dir: &Path, state_dir: &Path) -> Result<PathBuf, FakeError> {
    let program = dir.join(program_name());
    std::fs::copy(exe, &program).map_err(|source| FakeError::Io {
        action: "copy the fake llama-server to",
        path: program.clone(),
        source,
    })?;
    crate::write_json(
        &dir.join(POINTER_FILE),
        &Pointer {
            state_dir: state_dir.to_path_buf(),
        },
    )?;
    Ok(program)
}

/// A zip shaped like llama.cpp's Windows builds (the program at the top
/// level), holding the built fake `exe` as `llama-server.exe` and a pointer
/// file naming `state_dir`, deflated as llama.cpp's are.
///
/// # Errors
///
/// When the program cannot be read or the zip written.
pub fn llama_zip(exe: &Path, state_dir: &Path) -> Result<Vec<u8>, FakeError> {
    llama_zip_packed(exe, state_dir, Packing::Deflated)
}

/// [`llama_zip`] with the entries packed as `packing` says.
///
/// # Errors
///
/// When the program cannot be read or the zip written.
pub fn llama_zip_packed(
    exe: &Path,
    state_dir: &Path,
    packing: Packing,
) -> Result<Vec<u8>, FakeError> {
    zip_with(exe, state_dir, packing, &[])
}

/// [`llama_zip`] with an empty file beside the program for each of
/// `libraries`, such as `ggml-vulkan.dll` and `ggml-cpu.dll` (stand-ins
/// for llama.cpp's libraries, S-12.1, S-13.38).
///
/// # Errors
///
/// When the program cannot be read or the zip written.
pub fn llama_zip_with_libraries(
    exe: &Path,
    state_dir: &Path,
    libraries: &[&str],
) -> Result<Vec<u8>, FakeError> {
    zip_with(exe, state_dir, Packing::Deflated, libraries)
}

/// The zip of [`llama_zip_packed`] with empty `libraries` added.
fn zip_with(
    exe: &Path,
    state_dir: &Path,
    packing: Packing,
    libraries: &[&str],
) -> Result<Vec<u8>, FakeError> {
    let program = std::fs::read(exe).map_err(|source| FakeError::Io {
        action: "read",
        path: exe.to_path_buf(),
        source,
    })?;
    let pointer = serde_json::to_vec(&Pointer {
        state_dir: state_dir.to_path_buf(),
    })
    .map_err(|source| FakeError::Json {
        path: PathBuf::from(POINTER_FILE),
        source,
    })?;
    let zip_error = |error: zip::result::ZipError| FakeError::Process(format!("zip: {error}"));
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(match packing {
            Packing::Deflated => zip::CompressionMethod::Deflated,
            Packing::Stored => zip::CompressionMethod::Stored,
        })
        .unix_permissions(0o755);
    let empty = Vec::new();
    let files = [(program_name(), &program), (POINTER_FILE, &pointer)]
        .into_iter()
        .chain(libraries.iter().map(|name| (*name, &empty)));
    for (name, bytes) in files {
        writer.start_file(name, options).map_err(zip_error)?;
        writer.write_all(bytes).map_err(|source| FakeError::Io {
            action: "write the zip entry",
            path: PathBuf::from(name),
            source,
        })?;
    }
    Ok(writer.finish().map_err(zip_error)?.into_inner())
}

/// A deflated zip holding `entries` (name and bytes), such as the stand-in
/// for a release's NVIDIA libraries file.
///
/// # Errors
///
/// When the zip cannot be written.
pub fn zip_of(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, FakeError> {
    let zip_error = |error: zip::result::ZipError| FakeError::Process(format!("zip: {error}"));
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default();
    for (name, bytes) in entries {
        writer.start_file(*name, options).map_err(zip_error)?;
        writer.write_all(bytes).map_err(|source| FakeError::Io {
            action: "write the zip entry",
            path: PathBuf::from(name),
            source,
        })?;
    }
    Ok(writer.finish().map_err(zip_error)?.into_inner())
}

/// The program placed in a release archive for `exe` and `state_dir`: the
/// built executable's bytes on Windows, and on Unix a small shell script
/// that exports `FAKE_LLAMA_SERVER_STATE_DIR` for `state_dir` and runs `exe`
/// (keeping test archives small and fast there).
///
/// # Errors
///
/// When the executable cannot be read.
pub fn packed_program(exe: &Path, state_dir: &Path) -> Result<Vec<u8>, FakeError> {
    if cfg!(windows) {
        return std::fs::read(exe).map_err(|source| FakeError::Io {
            action: "read",
            path: exe.to_path_buf(),
            source,
        });
    }
    let quote = |text: &str| format!("'{}'", text.replace('\'', "'\\''"));
    let script = format!(
        "#!/bin/sh\nexport {}={}\nexec {} \"$@\"\n",
        STATE_DIR_VARIABLE,
        quote(&state_dir.to_string_lossy()),
        quote(&exe.to_string_lossy()),
    );
    Ok(script.into_bytes())
}

/// A release archive in this computer's format: a deflated zip on Windows,
/// a `.tar.gz` elsewhere, holding the built fake `exe` as the platform's
/// program name and a pointer file naming `state_dir`.
///
/// # Errors
///
/// When the program cannot be read or the archive written.
pub fn llama_archive(exe: &Path, state_dir: &Path) -> Result<Vec<u8>, FakeError> {
    llama_archive_with_libraries(exe, state_dir, &[])
}

/// [`llama_archive`] with an empty file beside the program for each of
/// `libraries`.
///
/// # Errors
///
/// When the program cannot be read or the archive written.
pub fn llama_archive_with_libraries(
    exe: &Path,
    state_dir: &Path,
    libraries: &[&str],
) -> Result<Vec<u8>, FakeError> {
    if cfg!(windows) {
        return zip_with(exe, state_dir, Packing::Deflated, libraries);
    }
    let program = packed_program(exe, state_dir)?;
    let pointer = serde_json::to_vec(&Pointer {
        state_dir: state_dir.to_path_buf(),
    })
    .map_err(|source| FakeError::Json {
        path: PathBuf::from(POINTER_FILE),
        source,
    })?;
    let empty = Vec::new();
    let files: Vec<(&str, &[u8])> = std::iter::once((program_name(), program.as_slice()))
        .chain(std::iter::once((POINTER_FILE, pointer.as_slice())))
        .chain(libraries.iter().map(|name| (*name, empty.as_slice())))
        .collect();
    archive_of(&files)
}

/// An archive in this computer's format (deflated zip on Windows, `.tar.gz`
/// elsewhere) holding `entries` (name and bytes), such as the stand-in for
/// a release's NVIDIA libraries file or a build with nested folders. Tar
/// entries are given mode `0755`, so a program unpacked from them can run.
///
/// # Errors
///
/// When the archive cannot be written.
pub fn archive_of(entries: &[(&str, &[u8])]) -> Result<Vec<u8>, FakeError> {
    use flate2::Compression;
    use flate2::write::GzEncoder;
    use std::io::Cursor;
    if cfg!(windows) {
        return zip_of(entries);
    }
    let archive_error = |error: io::Error| FakeError::Process(format!("tar.gz: {error}"));
    let encoder = GzEncoder::new(Vec::new(), Compression::default());
    let mut builder = tar::Builder::new(encoder);
    for (name, bytes) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(
            u64::try_from(bytes.len())
                .map_err(|_| FakeError::Process(format!("tar.gz entry {name} is too large")))?,
        );
        header.set_mode(0o755);
        header.set_mtime(0);
        builder
            .append_data(&mut header, *name, Cursor::new(*bytes))
            .map_err(archive_error)?;
    }
    let encoder = builder.into_inner().map_err(archive_error)?;
    encoder.finish().map_err(archive_error)
}

/// How the zip's entries are packed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Packing {
    /// Deflate-compressed, as llama.cpp's own builds are.
    #[default]
    Deflated,
    /// Stored without compression.
    Stored,
}

/// The file whose presence in the state folder ends a load held by
/// [`Start::load_until_released`].
pub const LOAD_RELEASE_FILE: &str = "release-load";

/// Ends every load held by [`Start::load_until_released`] by creating the
/// file `release-load` in `state_dir`.
///
/// # Errors
///
/// When it cannot be written.
pub fn release_load(state_dir: &Path) -> Result<(), FakeError> {
    let path = state_dir.join(LOAD_RELEASE_FILE);
    std::fs::write(&path, b"").map_err(|source| FakeError::Io {
        action: "write",
        path,
        source,
    })
}

/// Writes the control file in `state_dir`.
///
/// # Errors
///
/// When it cannot be written.
pub fn write_control(state_dir: &Path, control: &Control) -> Result<(), FakeError> {
    crate::write_json(&state_dir.join(CONTROL_FILE), control)
}

/// Releases every held reply (and every later one, until the file is
/// removed) by creating the file `release` in `state_dir`.
///
/// # Errors
///
/// When it cannot be written.
pub fn release(state_dir: &Path) -> Result<(), FakeError> {
    let path = state_dir.join(RELEASE_FILE);
    std::fs::write(&path, b"").map_err(|source| FakeError::Io {
        action: "write",
        path,
        source,
    })
}

/// Every start recorded in `state_dir`.
///
/// # Errors
///
/// When the record cannot be read.
pub fn runs(state_dir: &Path) -> Result<Vec<RunRecord>, FakeError> {
    read_lines(&state_dir.join(RUNS_FILE))
}

/// Every request recorded in `state_dir`.
///
/// # Errors
///
/// When the record cannot be read.
pub fn requests(state_dir: &Path) -> Result<Vec<RequestRecord>, FakeError> {
    crate::record::requests(state_dir)
}

/// A port on `127.0.0.1` that was free a moment ago (bind port 0, read it,
/// release it), as the Gateway picks one.
///
/// # Errors
///
/// When no port can be bound.
pub fn free_port() -> Result<u16, FakeError> {
    let listener =
        std::net::TcpListener::bind(("127.0.0.1", 0)).map_err(|source| FakeError::Io {
            action: "bind",
            path: PathBuf::from("127.0.0.1:0"),
            source,
        })?;
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|source| FakeError::Io {
            action: "read the address of",
            path: PathBuf::from("127.0.0.1:0"),
            source,
        })
}

#[cfg(test)]
mod tests {
    use super::{POINTER_FILE, Pointer, state_dir};
    use crate::TestDir;

    #[test]
    fn the_pointer_file_names_the_state_folder() {
        let dir = TestDir::new("pointer").unwrap();
        let program = dir.join("llama-server.exe");
        assert_eq!(state_dir(&program), None);
        let elsewhere = dir.make_dir("state").unwrap();
        crate::write_json(
            &dir.join(POINTER_FILE),
            &Pointer {
                state_dir: elsewhere.clone(),
            },
        )
        .unwrap();
        assert_eq!(state_dir(&program), Some(elsewhere));
        dir.remove().unwrap();
    }
}
