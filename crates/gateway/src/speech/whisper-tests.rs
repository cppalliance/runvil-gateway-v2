//! The binding's checks that need no whisper.cpp runtime (S-23.5). The
//! checks with a real runtime are in `real-tests.rs` (milestone 20.13).

use super::FullParams;
use super::SamplingStrategy;
use super::VadContext;
use super::WhisperError;
use super::WhisperLibrary;
use super::context::TokenSpan;
use super::system_info_has_gpu;
use crate::llama::scratch::Scratch;
use std::time::Duration;
#[test]
fn s23_5_a_runtime_on_a_graphics_card_is_read_from_its_system_line() {
    assert!(system_info_has_gpu("CUDA = 1 | CPU = 1"));
    assert!(system_info_has_gpu("METAL : EMBED_LIBRARY = 1"));
    assert!(!system_info_has_gpu("CUDA = 0 | METAL = 0 | CPU = 1"));
}

#[test]
fn s23_5_token_times_are_read_from_centiseconds_and_unset_ones_are_none() {
    assert_eq!(
        TokenSpan::from_centiseconds(150, 320),
        Some(TokenSpan {
            start: Duration::from_millis(1_500),
            end: Duration::from_millis(3_200),
        })
    );
    assert_eq!(TokenSpan::from_centiseconds(-1, -1), None);
    assert_eq!(TokenSpan::from_centiseconds(150, -1), None);
}

#[test]
fn s23_5_the_loaded_runtime_and_the_detector_can_move_to_a_worker_thread() {
    fn send_and_sync<T: Send + Sync>() {}
    fn send<T: Send>() {}
    send_and_sync::<WhisperLibrary>();
    send::<VadContext>();
}

#[test]
fn s23_5_a_missing_library_is_refused_naming_its_path() {
    let scratch = Scratch::new("s23_5_a_missing_library_is_refused_naming_its_path");
    let missing = scratch.join("whisper.dll");
    let error = WhisperLibrary::load(&missing).unwrap_err();
    assert!(
        matches!(error, WhisperError::OpenLibrary { .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!("open whisper library {}", missing.display())
    );
}

#[test]
fn s23_5_text_with_a_null_byte_is_refused_before_it_reaches_whisper() {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    let error = params.set_language("e\0n").unwrap_err();
    assert_eq!(
        error.to_string(),
        "whisper language contains an interior null byte"
    );
    let error = params.set_initial_prompt("hello\0world").unwrap_err();
    assert_eq!(
        error.to_string(),
        "whisper initial prompt contains an interior null byte"
    );
}
