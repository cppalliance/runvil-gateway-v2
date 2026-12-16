//! The binding on the real speech runtime:
//! the processor build of whisper.cpp b4938 opens, its log goes into the
//! Gateway's, its system line names no graphics card, and its own defaults
//! read back through the pinned layout.
//!
//! Real suite only (`cargo nextest run --profile real`); passes quietly
//! unless `RUNVIL_GATEWAY_TEST_SPEECH_FILES` names a folder holding this
//! computer's processor build (`whisper-b4938-<build>.zip`). The zip is
//! unpacked into the test's own temporary folder, removed afterwards.

use super::WhisperLibrary;
use crate::scratch::Scratch;
use gateway_platform::unpack;
use std::ffi::CStr;
use std::path::PathBuf;
/// This computer's processor build `(build_name, library_file)`.
fn cpu_build() -> (&'static str, &'static str) {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("windows", _) => ("windows-x86_64", "whisper.dll"),
        ("macos", "aarch64") => ("macos-aarch64-metal", "libwhisper.dylib"),
        ("macos", _) => ("macos-x86_64", "libwhisper.dylib"),
        (_, "aarch64") => ("linux-aarch64", "libwhisper.so"),
        _ => ("linux-x86_64", "libwhisper.so"),
    }
}

#[test]
fn s23_4_s23_5_the_processor_build_opens_reports_no_graphics_card_and_matches_the_layout() {
    let Some(folder) = std::env::var_os("RUNVIL_GATEWAY_TEST_SPEECH_FILES") else {
        eprintln!("skipped: set RUNVIL_GATEWAY_TEST_SPEECH_FILES to run it");
        return;
    };
    let (build_name, library_file) = cpu_build();
    let zip = PathBuf::from(folder).join(format!("whisper-b4938-{build_name}.zip"));
    let scratch = Scratch::new("s23_5_real_binding");
    let unpacked = scratch.join("runtime");
    unpack(&zip, &unpacked).unwrap();
    {
        let library = WhisperLibrary::load(&unpacked.join(library_file)).unwrap();
        library.set_log_callback();
        assert!(!library.gpu_available().unwrap());

        let functions = &library.inner.functions;
        // SAFETY: b4938's `whisper_full_default_params` takes a strategy
        // (0, greedy) and returns the structure by value; it holds no
        // pointer the library frees.
        let full = unsafe { (functions.full_default_params)(0) };
        assert!(!full.language.is_null());
        // SAFETY: the default language is a static null-terminated string
        // of the library, not null (checked above).
        let language = unsafe { CStr::from_ptr(full.language) };
        assert_eq!(language.to_str().unwrap(), "en");
        assert!(full.initial_prompt.is_null());
        assert!(full.abort_callback.is_none());
        assert!(full.abort_callback_user_data.is_null());
        assert!(full.n_threads >= 1, "{}", full.n_threads);
        assert!(full.greedy.best_of >= 1, "{}", full.greedy.best_of);
        assert!(!full.translate);
        assert!(!full.detect_language);
        assert!(
            (full.temperature_inc - 0.2).abs() < 1e-6,
            "{}",
            full.temperature_inc
        );
        // SAFETY: the function takes nothing and returns the structure by
        // value.
        let vad = unsafe { (functions.vad_default_context_params)() };
        assert!(vad.n_threads >= 1, "{}", vad.n_threads);
        eprintln!(
            "defaults: n_threads {}, best_of {}, vad n_threads {}, vad use_gpu {}",
            full.n_threads, full.greedy.best_of, vad.n_threads, vad.use_gpu
        );
    }
    drop(scratch);
}
