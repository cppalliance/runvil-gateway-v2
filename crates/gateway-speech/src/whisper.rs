//! The binding to whisper.cpp, the speech runtime: it opens
//! the downloaded library ([`WhisperLibrary`]) and calls it safely: loading
//! a speech model ([`WhisperContext`]), one decoding pass over 16 kHz audio
//! ([`WhisperState`], [`FullParams`]), the Silero voice-activity detector
//! ([`VadContext`]), and whisper's own log lines into the Gateway's log.
//! Ported from Vinnie's `whisper-ffi` (spec R-95).
//!
//! This is the only place in `speech` with `unsafe`. Its rules:
//! - Raw whisper pointers live only behind the types that free them on drop
//!   (`ContextInner`, [`WhisperState`], [`VadContext`]); no raw pointer
//!   leaves the safe types, and none is freed or copied outside those drops.
//!   Each keeps the library loaded while it lives.
//! - The C layout is pinned to whisper.cpp b4938 on 64-bit systems: the
//!   structures' sizes, the symbols, and the offset of every member of
//!   `whisper_full_params` the binding writes (checked at compile time in
//!   `raw`). Moving to another whisper.cpp release updates the pin and those
//!   checks together; writing a member with no offset check first adds one.
//! - Every symbol is resolved when the library opens: a library without one
//!   is refused. The voice-activity symbols are
//!   `whisper_vad_default_context_params`,
//!   `whisper_vad_init_from_file_with_params`,
//!   `whisper_vad_detect_speech_no_reset`, `whisper_vad_reset_state`,
//!   `whisper_vad_n_probs`, `whisper_vad_probs` and `whisper_vad_free`;
//!   `whisper_vad_context_params` is 12 bytes, aligned to 4, with members at
//!   0, 4 and 8.
//! - The voice-activity detector never uses the graphics card: it computes
//!   on one processor thread, since detection runs on the processor anyway
//!   and asking for the card aborted CUDA builds
//!   (<https://github.com/ggml-org/whisper.cpp/issues/3508>). whisper reads a
//!   model file without checking it, so a file is checked against its
//!   SHA-256 pin before it is opened.
//! - The detector writes four INFO lines on every 32 ms chunk (it is only
//!   ever given whole chunks); the log bridge drops them to trace by their b4938
//!   text, so another release rechecks those lines.
//! - The callbacks handed to whisper (the log bridge, the abort check) never
//!   panic, since unwinding across C ends the process.
//! - Opening a library, loading a model and a decoding pass block their
//!   thread: they run on the speech workers (`speech::engine`), never on the
//!   Gateway's one runtime thread.

#![expect(
    unsafe_code,
    reason = "opening whisper.cpp at run time and calling its C functions needs unsafe"
)]

mod context;
mod raw;

pub(crate) use self::context::WhisperContext;
pub(crate) use self::context::WhisperState;
/// The log capture of the log bridge's tests, shared with the speech tests.
#[cfg(test)]
pub(crate) use self::log_tests::logged;
/// The checks on the real runtime (the real suite only).
use std::ffi::NulError;
use std::ffi::c_int;
use std::io;
use std::path::PathBuf;
/// A failure to open or call whisper.cpp b4938.
#[derive(Debug, thiserror::Error)]
pub(crate) enum WhisperError {
    /// The library could not be opened.
    #[error("open whisper library {}", path.display())]
    OpenLibrary {
        /// The library's path.
        path: PathBuf,
        /// The system's refusal.
        #[source]
        source: io::Error,
    },
    /// The library lacks a function the binding needs.
    #[error("load whisper symbol {symbol}")]
    LoadSymbol {
        /// The missing function's name.
        symbol: &'static str,
        /// The system's refusal.
        #[source]
        source: io::Error,
    },
    /// A path whisper's narrow C text cannot carry.
    #[error("whisper model path is not valid UTF-8: {}", path.display())]
    NonUtf8ModelPath {
        /// The path.
        path: PathBuf,
    },
    /// Text for whisper holds a null byte.
    #[error("{value} contains an interior null byte")]
    InteriorNull {
        /// What the text was.
        value: &'static str,
        /// Where the null byte is.
        #[source]
        source: NulError,
    },
    /// whisper refused a speech model.
    #[error("whisper rejected model {}", path.display())]
    NullContext {
        /// The model's path.
        path: PathBuf,
    },
    /// whisper could not make a decoding state.
    #[error("whisper could not create a decoding state")]
    NullState,
    /// A count beyond C's `int`.
    #[error("{value} count exceeds the whisper C API limit")]
    CountOverflow {
        /// What was counted.
        value: &'static str,
    },
    /// The token list was too short for whisper's answer.
    #[error("whisper token buffer needs {required} entries")]
    TokenBufferTooSmall {
        /// The entries whisper needs.
        required: usize,
    },
    /// whisper could not split text into tokens.
    #[error("whisper tokenization failed with code {code}")]
    Tokenize {
        /// whisper's answer.
        code: c_int,
    },
    /// A decoding pass failed or was stopped.
    #[error("whisper inference failed with code {code}")]
    Inference {
        /// whisper's answer.
        code: c_int,
    },
    /// whisper gave no text for a segment.
    #[error("whisper returned no text for segment {segment}")]
    NullSegmentText {
        /// The segment.
        segment: c_int,
    },
    /// whisper gave no text for a token.
    #[error("whisper returned no text for token {token} in segment {segment}")]
    NullTokenText {
        /// The segment.
        segment: c_int,
        /// The token.
        token: c_int,
    },
    /// A segment the last pass does not have.
    #[error("whisper segment {segment} is outside 0..{count}")]
    InvalidSegment {
        /// The segment asked for.
        segment: c_int,
        /// The segments there are.
        count: c_int,
    },
    /// A token its segment does not have.
    #[error("whisper token {token} is outside 0..{count} in segment {segment}")]
    InvalidToken {
        /// The segment.
        segment: c_int,
        /// The token asked for.
        token: c_int,
        /// The tokens the segment has.
        count: c_int,
    },
    /// whisper gave no system line.
    #[error("whisper returned no system information")]
    NullSystemInfo,
    /// whisper refused the voice-activity model.
    #[error("whisper rejected VAD model {}", path.display())]
    NullVadContext {
        /// The model's path.
        path: PathBuf,
    },
    /// whisper could not run the voice-activity detector.
    #[error("whisper speech detection failed")]
    VadDetect,
    /// whisper gave other than one probability for one chunk.
    #[error("whisper reported {actual} speech probabilities for one window")]
    VadProbabilityCount {
        /// The probabilities whisper reported.
        actual: c_int,
    },
    /// A chunk for the detector was not one 512-sample window.
    #[error("a speech-detection chunk needs 512 samples, got {samples}")]
    VadChunkLength {
        /// The samples given.
        samples: usize,
    },
}

use self as log;
use std::ffi::CStr;
use std::fmt;
use std::path::Path;
use std::ptr::NonNull;
use std::sync::Arc;
/// The whisper.cpp functions the binding calls.
#[derive(Clone, Copy)]
pub(crate) struct Functions {
    pub(crate) context_default_params: raw::ContextDefaultParams,
    pub(crate) init_from_file_with_params: raw::InitFromFileWithParams,
    pub(crate) init_state: raw::InitState,
    pub(crate) tokenize: raw::Tokenize,
    pub(crate) full_default_params: raw::FullDefaultParams,
    pub(crate) full_with_state: raw::FullWithState,
    pub(crate) full_n_segments_from_state: raw::FullNSegmentsFromState,
    pub(crate) full_get_segment_text_from_state: raw::FullGetSegmentTextFromState,
    pub(crate) full_get_segment_no_speech_prob_from_state: raw::FullGetSegmentNoSpeechProbFromState,
    pub(crate) full_n_tokens_from_state: raw::FullNTokensFromState,
    pub(crate) full_get_token_text_from_state: raw::FullGetTokenTextFromState,
    pub(crate) full_get_token_data_from_state: raw::FullGetTokenDataFromState,
    print_system_info: raw::PrintSystemInfo,
    pub(crate) free: raw::Free,
    pub(crate) free_state: raw::FreeState,
    log_set: raw::LogSet,
    pub(crate) vad_default_context_params: raw::VadDefaultContextParams,
    pub(crate) vad_init_from_file_with_params: raw::VadInitFromFileWithParams,
    pub(crate) vad_detect_speech_no_reset: raw::VadDetectSpeechNoReset,
    pub(crate) vad_reset_state: raw::VadResetState,
    pub(crate) vad_n_probs: raw::VadNProbs,
    pub(crate) vad_probs: raw::VadProbs,
    pub(crate) vad_free: raw::VadFree,
}

impl Functions {
    fn load(library: &libloading::Library) -> Result<Self, WhisperError> {
        Ok(Self {
            context_default_params: symbol(library, "whisper_context_default_params")?,
            init_from_file_with_params: symbol(library, "whisper_init_from_file_with_params")?,
            init_state: symbol(library, "whisper_init_state")?,
            tokenize: symbol(library, "whisper_tokenize")?,
            full_default_params: symbol(library, "whisper_full_default_params")?,
            full_with_state: symbol(library, "whisper_full_with_state")?,
            full_n_segments_from_state: symbol(library, "whisper_full_n_segments_from_state")?,
            full_get_segment_text_from_state: symbol(
                library,
                "whisper_full_get_segment_text_from_state",
            )?,
            full_get_segment_no_speech_prob_from_state: symbol(
                library,
                "whisper_full_get_segment_no_speech_prob_from_state",
            )?,
            full_n_tokens_from_state: symbol(library, "whisper_full_n_tokens_from_state")?,
            full_get_token_text_from_state: symbol(
                library,
                "whisper_full_get_token_text_from_state",
            )?,
            full_get_token_data_from_state: symbol(
                library,
                "whisper_full_get_token_data_from_state",
            )?,
            print_system_info: symbol(library, "whisper_print_system_info")?,
            free: symbol(library, "whisper_free")?,
            free_state: symbol(library, "whisper_free_state")?,
            log_set: symbol(library, "whisper_log_set")?,
            vad_default_context_params: symbol(library, "whisper_vad_default_context_params")?,
            vad_init_from_file_with_params: symbol(
                library,
                "whisper_vad_init_from_file_with_params",
            )?,
            vad_detect_speech_no_reset: symbol(library, "whisper_vad_detect_speech_no_reset")?,
            vad_reset_state: symbol(library, "whisper_vad_reset_state")?,
            vad_n_probs: symbol(library, "whisper_vad_n_probs")?,
            vad_probs: symbol(library, "whisper_vad_probs")?,
            vad_free: symbol(library, "whisper_vad_free")?,
        })
    }
}

/// The function `name` of `library`, as the declaration `T`.
fn symbol<T: Copy>(library: &libloading::Library, name: &'static str) -> Result<T, WhisperError> {
    // SAFETY: T is b4938's function-pointer declaration for `name` (the
    // table above pairs them), and the pointer is copied while `library`
    // stays open in `LibraryInner`, which every user of it keeps alive.
    let found = unsafe { library.get::<T>(name.as_bytes()) };
    found
        .map(|function| *function)
        .map_err(|source| WhisperError::LoadSymbol {
            symbol: name,
            source: io::Error::other(source),
        })
}

/// Libraries loaded before the main library, kept in load order. They
/// unload last-loaded first, so each library goes away before the
/// libraries it depends on.
struct Companions<T>(Vec<T>);

impl<T> Drop for Companions<T> {
    fn drop(&mut self) {
        while let Some(item) = self.0.pop() {
            drop(item);
        }
    }
}

/// The main library and the companion libraries loaded before it.
///
/// Field order matters: Rust drops struct fields in declaration order, so
/// `library` (libwhisper) unloads before `companions` (the ggml and bundled
/// CUDA runtime libraries it depends on). Keep `library` first.
struct Opened {
    library: libloading::Library,
    companions: Companions<libloading::Library>,
}

/// The open library and its functions.
pub(crate) struct LibraryInner {
    pub(crate) functions: Functions,
    // Fields drop in order: the main library unloads first, then the
    // companion libraries unload last-loaded first, so every library goes
    // away before the libraries it depends on. All stay loaded while any
    // context, state or detector keeps an `Arc` of this.
    _library: libloading::Library,
    _companions: Companions<libloading::Library>,
}

impl fmt::Debug for LibraryInner {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LibraryInner").finish_non_exhaustive()
    }
}

/// One opened whisper.cpp library. Copies share it; every model, state and
/// detector keeps a copy, so the library stays loaded while any of them
/// lives.
#[derive(Clone, Debug)]
pub(crate) struct WhisperLibrary {
    pub(crate) inner: Arc<LibraryInner>,
}

impl WhisperLibrary {
    /// Opens the library at `path` and finds every function the binding
    /// calls. Blocks its thread.
    ///
    /// # Errors
    /// [`WhisperError::OpenLibrary`] when the system cannot open it,
    /// [`WhisperError::LoadSymbol`] when it is not whisper.cpp b4938.
    pub(crate) fn load(path: &Path) -> Result<Self, WhisperError> {
        let opened = open(path).map_err(|source| WhisperError::OpenLibrary {
            path: path.to_path_buf(),
            source,
        })?;
        let functions = Functions::load(&opened.library)?;
        // Destructure only after the symbol lookup succeeds: if it fails,
        // `opened` drops whole in field order (libwhisper before its
        // companions), not in reverse local declaration order as separate
        // destructured bindings would.
        let Opened {
            library,
            companions,
        } = opened;
        Ok(Self {
            inner: Arc::new(LibraryInner {
                functions,
                _library: library,
                _companions: companions,
            }),
        })
    }

    /// Whether the library runs on a graphics card (a CUDA or Metal build),
    /// from its system line.
    ///
    /// # Errors
    /// [`WhisperError::NullSystemInfo`] when whisper gives no system line.
    pub(crate) fn gpu_available(&self) -> Result<bool, WhisperError> {
        // SAFETY: the function takes nothing and gives a null-terminated
        // string the library owns, copied before this call returns.
        let text = unsafe { (self.inner.functions.print_system_info)() };
        let Some(text) = NonNull::new(text.cast_mut()) else {
            return Err(WhisperError::NullSystemInfo);
        };
        // SAFETY: whisper_print_system_info gives a null-terminated string
        // that lives as long as the library; it is not null (checked above).
        let text = unsafe { CStr::from_ptr(text.as_ptr()) };
        Ok(system_info_has_gpu(&text.to_string_lossy()))
    }

    /// Sends whisper's and ggml's log lines into the Gateway's log (target
    /// `whisper_cpp`) instead of the standard error. whisper keeps one
    /// callback for the whole process, so calling this again changes
    /// nothing.
    pub(crate) fn set_log_callback(&self) {
        // SAFETY: the bridge is an `extern "C" fn` with b4938's
        // `ggml_log_callback` signature; it never unwinds and reads no
        // user data, so a null user data is valid.
        unsafe {
            (self.inner.functions.log_set)(log::TRACING_BRIDGE, std::ptr::null_mut());
        }
    }
}

/// On Windows the library's own dependencies are looked for only beside it
/// and in System32.
#[cfg(windows)]
fn open(path: &Path) -> Result<Opened, io::Error> {
    use libloading::os::windows::{
        LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32, Library,
    };

    let absolute = path.canonicalize()?;
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    // SAFETY: the absolute path is what LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR
    // needs; LibraryInner keeps the handle open for every copied function
    // and every whisper object made with them.
    let library =
        unsafe { Library::load_with_flags(&absolute, flags) }.map_err(io::Error::other)?;
    Ok(Opened {
        library: library.into(),
        companions: Companions(Vec::new()),
    })
}

/// On Unix, `libwhisper`'s companion ggml libraries are loaded first, by
/// their full canonical paths, from the same canonicalized runtime folder,
/// so they resolve even when `DT_RUNPATH` lacks `$ORIGIN`. The system
/// loader is never asked to search `PATH`.
#[cfg(not(windows))]
fn open(path: &Path) -> Result<Opened, io::Error> {
    let (canonical, companions) = companion_libraries(path)?;
    let companions = load_in_order(companions.iter(), |companion| {
        // SAFETY: each companion is a canonical absolute path inside
        // libwhisper's own runtime folder; LibraryInner keeps the handle
        // open after the main library, so it stays loaded as long as
        // libwhisper does.
        unsafe { libloading::Library::new(companion) }.map_err(io::Error::other)
    })?;
    // SAFETY: the main library is opened from its canonical absolute path;
    // LibraryInner keeps its handle and its companions open for every
    // copied function and every whisper object made with them.
    let library = unsafe { libloading::Library::new(&canonical) }.map_err(io::Error::other)?;
    Ok(Opened {
        library,
        companions,
    })
}

/// Loads each item of `items` in order, keeping the loaded values in a
/// [`Companions`] from the first one so an error partway through drops the
/// already-loaded companions last-loaded first.
#[cfg(not(windows))]
fn load_in_order<I, T, E>(
    items: I,
    mut load: impl FnMut(I::Item) -> Result<T, E>,
) -> Result<Companions<T>, E>
where
    I: ExactSizeIterator,
{
    let mut loaded = Companions(Vec::with_capacity(items.len()));
    for item in items {
        loaded.0.push(load(item)?);
    }
    Ok(loaded)
}

/// The canonical path of the whisper library at `path` and the companion
/// libraries (ggml and any bundled NVIDIA CUDA runtime) in its runtime
/// folder, in load order: the base library and CUDA runtime libraries
/// first, backend libraries next, then the main `libggml` library.
/// Symlinks leading outside that folder are skipped, each canonical file is
/// listed once, and `path` itself must resolve inside the folder of
/// `path.parent()` or it is refused.
#[cfg(not(windows))]
fn companion_libraries(path: &Path) -> io::Result<(PathBuf, Vec<PathBuf>)> {
    use std::collections::HashSet;
    use std::fs;

    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let expected_folder = parent.canonicalize()?;
    let canonical = path.canonicalize()?;
    if canonical.parent() != Some(expected_folder.as_path()) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "whisper library {} is outside its runtime folder {}",
                path.display(),
                expected_folder.display()
            ),
        ));
    }
    let folder = expected_folder.as_path();
    let mut seen = HashSet::new();
    seen.insert(canonical.clone());
    let mut found: Vec<(u8, String, PathBuf)> = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_companion_library(name) {
            continue;
        }
        let Ok(real) = entry.path().canonicalize() else {
            continue;
        };
        if real.parent() != Some(folder) || !real.is_file() {
            continue;
        }
        let Some(real_name) = real.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        // The target's name must also be a companion library: an in-folder
        // link named like one must not pull in an unrelated file.
        if !is_companion_library(real_name) {
            continue;
        }
        if !seen.insert(real.clone()) {
            continue;
        }
        found.push((
            companion_rank(real_name),
            real_name.to_owned(),
            real.clone(),
        ));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    Ok((
        canonical,
        found.into_iter().map(|(_, _, path)| path).collect(),
    ))
}

/// Whether the file name `name` is a companion shared library: a ggml
/// library or a bundled NVIDIA CUDA runtime library.
#[cfg(not(windows))]
fn is_companion_library(name: &str) -> bool {
    let companion = name.starts_with("libggml")
        || name.starts_with("libcudart")
        || name.starts_with("libcublas");
    companion
        && (name.contains(".so")
            || Path::new(name)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("dylib")))
}

/// The load rank of a companion library: `libggml-base` first, then the
/// bundled NVIDIA CUDA runtime libraries (a library before the ones that
/// depend on it), backend libraries next, and the main `libggml` library
/// after them.
#[cfg(not(windows))]
fn companion_rank(name: &str) -> u8 {
    if name.starts_with("libggml-base") {
        0
    } else if name.starts_with("libcudart") {
        1
    } else if name.starts_with("libcublasLt") {
        2
    } else if name.starts_with("libcublas") {
        3
    } else if name.starts_with("libggml.") || name == "libggml" {
        5
    } else {
        4
    }
}

/// Whether a system line names a CUDA or Metal build.
pub(crate) fn system_info_has_gpu(info: &str) -> bool {
    let info = info.to_ascii_uppercase();
    ["CUDA = 1", "CUDA :", "METAL = 1", "METAL :"]
        .iter()
        .any(|marker| info.contains(marker))
}

use std::borrow::Cow;
use std::ffi::c_char;
use std::ffi::c_void;
/// The log target of whisper's lines.
const TARGET: &str = "whisper_cpp";

/// b4938's `ggml_log_callback`, installed for the whole process by
/// `WhisperLibrary::set_log_callback`. Never panics (unwinding across C
/// ends the process): no locks, no indexing, no unwrap.
extern "C" fn tracing_bridge(level: c_int, text: *const c_char, _user_data: *mut c_void) {
    if text.is_null() {
        return;
    }
    // SAFETY: ggml_log_callback passes a valid null-terminated string for
    // the length of the call; null returned above.
    let bytes = unsafe { CStr::from_ptr(text) }.to_bytes();
    let message = render_text(bytes);
    // The macros need a fixed level per call site, so the level picks one.
    let level = bridged_level(level, &message);
    if level == tracing::Level::ERROR {
        tracing::error!(target: TARGET, "{message}");
    } else if level == tracing::Level::WARN {
        tracing::warn!(target: TARGET, "{message}");
    } else if level == tracing::Level::INFO {
        tracing::info!(target: TARGET, "{message}");
    } else if level == tracing::Level::DEBUG {
        tracing::debug!(target: TARGET, "{message}");
    } else {
        tracing::trace!(target: TARGET, "{message}");
    }
}

/// The bridge, as `whisper_log_set` takes it.
pub(crate) const TRACING_BRIDGE: self::raw::LogCallback = Some(tracing_bridge);

/// How the INFO lines `whisper_vad_detect_speech_no_reset` writes on every
/// call begin in b4938 (about 31 calls a second while listening); its
/// failure lines begin with the same name and keep their level.
const VAD_PER_CALL_LINES: [&str; 4] = [
    "whisper_vad_detect_speech_no_reset: detecting speech in ",
    "whisper_vad_detect_speech_no_reset: n_chunks: ",
    "whisper_vad_detect_speech_no_reset: props size: ",
    "whisper_vad_detect_speech_no_reset: vad time = ",
];

/// A line's log level: the detector's lines on every chunk drop to trace;
/// every other line keeps its own.
fn bridged_level(level: c_int, message: &str) -> tracing::Level {
    if VAD_PER_CALL_LINES
        .iter()
        .any(|line| message.starts_with(line))
    {
        tracing::Level::TRACE
    } else {
        tracing_level(level)
    }
}

/// b4938's `enum ggml_log_level` as a log level. Continuation pieces,
/// "none" and unknown values go to debug, so they cannot flood the log.
fn tracing_level(level: c_int) -> tracing::Level {
    const GGML_LOG_LEVEL_INFO: c_int = 2;
    const GGML_LOG_LEVEL_WARN: c_int = 3;
    const GGML_LOG_LEVEL_ERROR: c_int = 4;
    match level {
        GGML_LOG_LEVEL_ERROR => tracing::Level::ERROR,
        GGML_LOG_LEVEL_WARN => tracing::Level::WARN,
        GGML_LOG_LEVEL_INFO => tracing::Level::INFO,
        _ => tracing::Level::DEBUG,
    }
}

/// One line as text, bad bytes replaced and whisper's line end removed.
fn render_text(bytes: &[u8]) -> Cow<'_, str> {
    match String::from_utf8_lossy(bytes) {
        Cow::Borrowed(text) => Cow::Borrowed(text.trim_end_matches(['\r', '\n'])),
        Cow::Owned(mut text) => {
            let kept = text.trim_end_matches(['\r', '\n']).len();
            text.truncate(kept);
            Cow::Owned(text)
        }
    }
}

use std::ffi::CString;
use std::ptr;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
/// How a pass picks its words.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SamplingStrategy {
    /// Greedy decoding, weighing `best_of` candidates.
    Greedy {
        /// The candidates weighed at each step.
        best_of: c_int,
    },
}

impl SamplingStrategy {
    pub(crate) fn native_value(self) -> c_int {
        match self {
            Self::Greedy { .. } => 0,
        }
    }
}

/// The settings of one decoding pass; anything not set keeps whisper's
/// default.
#[derive(Debug)]
pub(crate) struct FullParams {
    pub(crate) strategy: SamplingStrategy,
    language: Option<CString>,
    initial_prompt: Option<CString>,
    translate: Option<bool>,
    no_context: Option<bool>,
    single_segment: Option<bool>,
    no_timestamps: Option<bool>,
    print_special: Option<bool>,
    print_progress: Option<bool>,
    print_realtime: Option<bool>,
    print_timestamps: Option<bool>,
    suppress_blank: Option<bool>,
    suppress_nst: Option<bool>,
    temperature_inc: Option<f32>,
    audio_ctx: Option<c_int>,
    max_tokens: Option<c_int>,
    n_threads: Option<c_int>,
    token_timestamps: Option<bool>,
    abort_flag: Option<Arc<AtomicBool>>,
}

impl FullParams {
    /// whisper's defaults for `strategy`.
    pub(crate) fn new(strategy: SamplingStrategy) -> Self {
        Self {
            strategy,
            language: None,
            initial_prompt: None,
            translate: None,
            no_context: None,
            single_segment: None,
            no_timestamps: None,
            print_special: None,
            print_progress: None,
            print_realtime: None,
            print_timestamps: None,
            suppress_blank: None,
            suppress_nst: None,
            temperature_inc: None,
            audio_ctx: None,
            max_tokens: None,
            n_threads: None,
            token_timestamps: None,
            abort_flag: None,
        }
    }

    /// The spoken language (English only, S-23.1); never detected.
    ///
    /// # Errors
    /// [`WhisperError::InteriorNull`] for a null byte.
    pub(crate) fn set_language(&mut self, language: &str) -> Result<(), WhisperError> {
        self.language =
            Some(
                CString::new(language).map_err(|source| WhisperError::InteriorNull {
                    value: "whisper language",
                    source,
                })?,
            );
        Ok(())
    }

    /// The prompt that guides the pass (the vocabulary and the text so far).
    ///
    /// # Errors
    /// [`WhisperError::InteriorNull`] for a null byte.
    pub(crate) fn set_initial_prompt(&mut self, prompt: &str) -> Result<(), WhisperError> {
        self.initial_prompt =
            Some(
                CString::new(prompt).map_err(|source| WhisperError::InteriorNull {
                    value: "whisper initial prompt",
                    source,
                })?,
            );
        Ok(())
    }

    /// Whether whisper translates into English.
    pub(crate) fn set_translate(&mut self, value: bool) {
        self.translate = Some(value);
    }

    /// Whether whisper forgets the last pass's text.
    pub(crate) fn set_no_context(&mut self, value: bool) {
        self.no_context = Some(value);
    }

    /// Whether the whole pass gives one segment.
    pub(crate) fn set_single_segment(&mut self, value: bool) {
        self.single_segment = Some(value);
    }

    /// Whether time tokens are left out.
    pub(crate) fn set_no_timestamps(&mut self, value: bool) {
        self.no_timestamps = Some(value);
    }

    /// Whether whisper prints special tokens itself.
    pub(crate) fn set_print_special(&mut self, value: bool) {
        self.print_special = Some(value);
    }

    /// Whether whisper prints its progress itself.
    pub(crate) fn set_print_progress(&mut self, value: bool) {
        self.print_progress = Some(value);
    }

    /// Whether whisper prints text as it decodes.
    pub(crate) fn set_print_realtime(&mut self, value: bool) {
        self.print_realtime = Some(value);
    }

    /// Whether whisper prints times beside its text.
    pub(crate) fn set_print_timestamps(&mut self, value: bool) {
        self.print_timestamps = Some(value);
    }

    /// Whether blank tokens are held back.
    pub(crate) fn set_suppress_blank(&mut self, value: bool) {
        self.suppress_blank = Some(value);
    }

    /// Whether non-speech tokens are held back.
    pub(crate) fn set_suppress_nst(&mut self, value: bool) {
        self.suppress_nst = Some(value);
    }

    /// The temperature step of retries; zero or less turns retries off.
    pub(crate) fn set_temperature_inc(&mut self, value: f32) {
        self.temperature_inc = Some(value);
    }

    /// The encoder's audio context in frames; zero keeps the model's whole
    /// 1500, and more fails the pass.
    pub(crate) fn set_audio_ctx(&mut self, value: c_int) {
        self.audio_ctx = Some(value);
    }

    /// The most text tokens per segment; zero is no limit.
    pub(crate) fn set_max_tokens(&mut self, value: c_int) {
        self.max_tokens = Some(value);
    }

    /// The processor threads of the pass.
    pub(crate) fn set_n_threads(&mut self, value: c_int) {
        self.n_threads = Some(value);
    }

    /// Whether whisper works out each token's time.
    pub(crate) fn set_token_timestamps(&mut self, value: bool) {
        self.token_timestamps = Some(value);
    }

    /// Ends the pass early once `flag` reads true. whisper reads it after
    /// each encoder pass and decoder step, never inside one, and a stopped
    /// pass fails with [`WhisperError::Inference`].
    pub(crate) fn set_abort_flag(&mut self, flag: Arc<AtomicBool>) {
        self.abort_flag = Some(flag);
    }

    /// Writes the settings into whisper's defaults; the pointers written
    /// point into `self`, which must outlive the pass.
    pub(crate) fn apply(&self, native: &mut raw::FullParams) {
        let SamplingStrategy::Greedy { best_of } = self.strategy;
        native.greedy.best_of = best_of;
        if let Some(language) = &self.language {
            native.language = language.as_ptr();
            native.detect_language = false;
        }
        native.initial_prompt = self
            .initial_prompt
            .as_ref()
            .map_or(ptr::null(), |value| value.as_ptr());
        set(&mut native.translate, self.translate);
        set(&mut native.no_context, self.no_context);
        set(&mut native.single_segment, self.single_segment);
        set(&mut native.no_timestamps, self.no_timestamps);
        set(&mut native.print_special, self.print_special);
        set(&mut native.print_progress, self.print_progress);
        set(&mut native.print_realtime, self.print_realtime);
        set(&mut native.print_timestamps, self.print_timestamps);
        set(&mut native.suppress_blank, self.suppress_blank);
        set(&mut native.suppress_nst, self.suppress_nst);
        set(&mut native.temperature_inc, self.temperature_inc);
        set(&mut native.audio_ctx, self.audio_ctx);
        set(&mut native.max_tokens, self.max_tokens);
        set(&mut native.n_threads, self.n_threads);
        set(&mut native.token_timestamps, self.token_timestamps);
        if let Some(flag) = &self.abort_flag {
            native.abort_callback = Some(abort_requested);
            native.abort_callback_user_data = Arc::as_ptr(flag).cast_mut().cast();
        }
    }
}

/// b4938's `ggml_abort_callback` installed for an abort flag: `data` is
/// the flag's address, and `true` ends the pass. Never panics (unwinding
/// across C ends the process): no locks, no unwrap.
extern "C" fn abort_requested(data: *mut c_void) -> bool {
    if data.is_null() {
        return false;
    }
    // SAFETY: `FullParams::apply` passes `Arc::as_ptr` of the flag its
    // params own, and `WhisperState::full` borrows those params for the
    // whole whisper call that calls this, so `data` is a live `AtomicBool`;
    // null returned above.
    let flag = unsafe { &*data.cast::<AtomicBool>() };
    flag.load(Ordering::Acquire)
}

fn set<T: Copy>(target: &mut T, value: Option<T>) {
    if let Some(value) = value {
        *target = value;
    }
}

/// A loaded Silero model and its running state: each chunk carries on from
/// the last, so one detector follows one stream of audio.
pub(crate) struct VadContext {
    pointer: NonNull<raw::VadContext>,
    library: Arc<LibraryInner>,
}

impl fmt::Debug for VadContext {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VadContext")
            .field("pointer", &self.pointer)
            .finish_non_exhaustive()
    }
}

// SAFETY: the detector is a heap object on the processor with no tie to a
// thread, and every call goes through `&mut self` or Drop, so moving it
// hands it whole to the other thread. It is not Sync: whisper rewrites its
// graph, buffer and state on every call.
unsafe impl Send for VadContext {}

impl VadContext {
    /// Samples in one Silero chunk of 16 kHz audio (32 ms).
    pub(crate) const CHUNK_SAMPLES: usize = 512;

    /// Loads the Silero model at `model` on one processor thread, never the
    /// graphics card. whisper reads the file without checking it, so the
    /// caller checks its SHA-256 pin first. Blocks its thread.
    ///
    /// # Errors
    /// [`WhisperError::NonUtf8ModelPath`] or [`WhisperError::InteriorNull`]
    /// when the path cannot cross to C, [`WhisperError::NullVadContext`]
    /// when whisper refuses the file.
    pub(crate) fn new(library: &WhisperLibrary, model: &Path) -> Result<Self, WhisperError> {
        let Some(model_text) = model.to_str() else {
            return Err(WhisperError::NonUtf8ModelPath {
                path: model.to_path_buf(),
            });
        };
        let model_text = CString::new(model_text).map_err(|source| WhisperError::InteriorNull {
            value: "VAD model path",
            source,
        })?;
        let functions = &library.inner.functions;
        // SAFETY: the function matches b4938 and takes nothing.
        let mut native = unsafe { (functions.vad_default_context_params)() };
        // The detector runs on the processor anyway, and asking for the
        // card aborts CUDA builds (whisper.cpp issue 3508).
        native.use_gpu = false;
        native.n_threads = 1;
        // SAFETY: the function matches b4938, model_text is a live
        // null-terminated path, and native came from the same library.
        let pointer =
            unsafe { (functions.vad_init_from_file_with_params)(model_text.as_ptr(), native) };
        let Some(pointer) = NonNull::new(pointer) else {
            return Err(WhisperError::NullVadContext {
                path: model.to_path_buf(),
            });
        };
        // SAFETY: the pointer is live and not shared; whisper makes the
        // running state without clearing it.
        unsafe { (functions.vad_reset_state)(pointer.as_ptr()) };
        Ok(Self {
            pointer,
            library: Arc::clone(&library.inner),
        })
    }

    /// The chance that one [`Self::CHUNK_SAMPLES`] chunk of 16 kHz audio is
    /// speech, carrying on from the chunks before.
    ///
    /// # Errors
    /// [`WhisperError::VadChunkLength`] unless `chunk` is one chunk,
    /// [`WhisperError::VadDetect`] when whisper cannot run the detector,
    /// [`WhisperError::VadProbabilityCount`] when it gives other than one
    /// probability.
    pub(crate) fn detect_chunk(&mut self, chunk: &[f32]) -> Result<f32, WhisperError> {
        if chunk.len() != Self::CHUNK_SAMPLES {
            return Err(WhisperError::VadChunkLength {
                samples: chunk.len(),
            });
        }
        let functions = &self.library.functions;
        // SAFETY: the pointer is live and borrowed alone; chunk holds 512
        // readable values for the whole call (512 fits a C int).
        let detected = unsafe {
            (functions.vad_detect_speech_no_reset)(self.pointer.as_ptr(), chunk.as_ptr(), 512)
        };
        if !detected {
            return Err(WhisperError::VadDetect);
        }
        // SAFETY: the pointer is live; the call only reads the count.
        let actual: c_int = unsafe { (functions.vad_n_probs)(self.pointer.as_ptr()) };
        if actual != 1 {
            return Err(WhisperError::VadProbabilityCount { actual });
        }
        // SAFETY: the pointer is live; the call only reads the buffer's
        // address.
        let probabilities = unsafe { (functions.vad_probs)(self.pointer.as_ptr()) };
        let Some(probabilities) = NonNull::new(probabilities) else {
            return Err(WhisperError::VadDetect);
        };
        // SAFETY: whisper holds one written float there until the next
        // call, which cannot run while `self` is borrowed here.
        Ok(unsafe { probabilities.as_ptr().read() })
    }
}

impl Drop for VadContext {
    fn drop(&mut self) {
        // SAFETY: the pointer came from whisper_vad_init_from_file_with_params,
        // is freed only here, and self.library keeps the library loaded.
        unsafe {
            (self.library.functions.vad_free)(self.pointer.as_ptr());
        }
    }
}

#[cfg(test)]
#[path = "whisper-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "whisper/real-tests.rs"]
mod real;

#[cfg(test)]
#[path = "whisper-log-tests.rs"]
mod log_tests;

#[cfg(test)]
#[path = "whisper-params-tests.rs"]
mod params_tests;
