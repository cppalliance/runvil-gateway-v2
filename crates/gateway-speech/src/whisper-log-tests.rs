use super::bridged_level;
use super::render_text;
use super::tracing_bridge;
use super::tracing_level;
use std::sync::Arc;
use std::sync::Mutex;
/// What the log gets while `run` runs, as the log writes it.
pub(crate) fn logged(run: impl FnOnce()) -> String {
    #[derive(Clone, Default)]
    struct Captured(Arc<Mutex<Vec<u8>>>);
    impl std::io::Write for Captured {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    tracing::subscriber::with_default(subscriber, run);
    let bytes = captured.0.lock().unwrap().clone();
    String::from_utf8(bytes).unwrap()
}

#[test]
fn s23_5_whispers_levels_map_to_the_logs() {
    // Values of `enum ggml_log_level` in the pinned b4938 ggml.h.
    assert_eq!(tracing_level(4), tracing::Level::ERROR);
    assert_eq!(tracing_level(3), tracing::Level::WARN);
    assert_eq!(tracing_level(2), tracing::Level::INFO);
    assert_eq!(tracing_level(1), tracing::Level::DEBUG);
    assert_eq!(tracing_level(5), tracing::Level::DEBUG, "continuations");
    assert_eq!(tracing_level(0), tracing::Level::DEBUG, "none");
    assert_eq!(tracing_level(99), tracing::Level::DEBUG, "unknown");
    assert_eq!(tracing_level(-1), tracing::Level::DEBUG, "negative");
}

#[test]
fn s23_5_whispers_lines_lose_their_line_end_and_bad_bytes() {
    assert_eq!(render_text(b"ggml_cuda_init: ok\n"), "ggml_cuda_init: ok");
    assert_eq!(render_text(b"carriage return\r\n"), "carriage return");
    assert_eq!(render_text(b"\n"), "");
    assert_eq!(render_text(b"no line end"), "no line end");
    assert_eq!(render_text(b"bad \xFF byte\n"), "bad \u{FFFD} byte");
}

#[test]
fn s23_5_whispers_lines_reach_the_log_at_their_level() {
    let log = logged(|| {
        tracing_bridge(
            2,
            c"whisper_init: loaded model\n".as_ptr(),
            std::ptr::null_mut(),
        );
        tracing_bridge(4, c"whisper: failed\n".as_ptr(), std::ptr::null_mut());
        tracing_bridge(2, std::ptr::null(), std::ptr::null_mut());
    });
    let lines = log.lines().collect::<Vec<_>>();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines[0].contains(" INFO ") && lines[0].ends_with("whisper_init: loaded model"));
    assert!(lines[0].contains("whisper_cpp"), "its own target: {log}");
    assert!(lines[1].contains("ERROR ") && lines[1].ends_with("whisper: failed"));
}

#[test]
fn s23_5_the_detectors_lines_on_every_chunk_drop_out_of_the_log() {
    // Rendered from the format strings of
    // `whisper_vad_detect_speech_no_reset` in the pinned b4938 whisper.cpp.
    for line in [
        "whisper_vad_detect_speech_no_reset: detecting speech in 512 samples",
        "whisper_vad_detect_speech_no_reset: n_chunks: 1",
        "whisper_vad_detect_speech_no_reset: props size: 1",
        "whisper_vad_detect_speech_no_reset: vad time = 0.31 ms processing 512 samples",
    ] {
        assert_eq!(bridged_level(2, line), tracing::Level::TRACE, "{line}");
    }
    let log = logged(|| {
        tracing_bridge(
            2,
            c"whisper_vad_detect_speech_no_reset: n_chunks: 1\n".as_ptr(),
            std::ptr::null_mut(),
        );
    });
    assert_eq!(log, "", "trace is below the log's level");
}

#[test]
fn s23_5_the_detectors_failures_and_other_lines_keep_their_level() {
    assert_eq!(
        bridged_level(
            4,
            "whisper_vad_detect_speech_no_reset: failed to allocate the compute buffer"
        ),
        tracing::Level::ERROR
    );
    assert_eq!(
        bridged_level(2, "whisper_vad_init_with_params: model type: silero-16k"),
        tracing::Level::INFO
    );
    assert_eq!(
        bridged_level(2, "whisper_full_with_state: n_chunks: 1"),
        tracing::Level::INFO,
        "only the detector's lines drop"
    );
}
