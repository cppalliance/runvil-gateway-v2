//! The binding's checks that need no whisper.cpp runtime (S-23.5). The
//! checks with a real runtime are in `real-tests.rs` (milestone 20.13).

use super::FullParams;
use super::SamplingStrategy;
use super::VadContext;
use super::WhisperError;
use super::WhisperLibrary;
use super::context::TokenSpan;
use super::system_info_has_gpu;
use crate::scratch::Scratch;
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

#[cfg(unix)]
#[test]
fn s23_4_companion_libraries_load_in_dependency_order_from_the_runtime_folder() {
    use super::companion_libraries;
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("s23_4_companion_order");
    let runtime = scratch.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    // Compare canonical paths: on macOS the temporary folder's path goes
    // through the /var symlink, so `runtime` itself is canonicalized.
    let runtime = runtime.canonicalize().unwrap();
    let main = runtime.join("libwhisper.so");
    for name in [
        "libwhisper.so",
        "libggml-base.so.0",
        "libggml-cpu.so.1",
        "libggml-cuda.so.1",
        "libggml.so.0",
        "libcudart.so.12",
        "libcublasLt.so.12",
        "libcublas.so.12",
        "unrelated.so",
    ] {
        std::fs::write(runtime.join(name), b"x").unwrap();
    }
    // A symlink inside the folder is one canonical library, unless its
    // target is not a companion library; links leaving the folder are
    // skipped.
    symlink("libggml-base.so.0", runtime.join("libggml-base.so")).unwrap();
    std::fs::write(runtime.join("notes.txt"), b"x").unwrap();
    symlink("notes.txt", runtime.join("libggml-alias.so")).unwrap();
    let outside = scratch.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    let outside = outside.canonicalize().unwrap();
    let outside_lib = outside.join("libggml-evil.so");
    std::fs::write(&outside_lib, b"x").unwrap();
    symlink(&outside_lib, runtime.join("libggml-evil.so")).unwrap();

    let (canonical, companions) = companion_libraries(&main).unwrap();
    assert_eq!(canonical, main.canonicalize().unwrap());
    assert_eq!(
        companions,
        [
            runtime.join("libggml-base.so.0"),
            runtime.join("libcudart.so.12"),
            runtime.join("libcublasLt.so.12"),
            runtime.join("libcublas.so.12"),
            runtime.join("libggml-cpu.so.1"),
            runtime.join("libggml-cuda.so.1"),
            runtime.join("libggml.so.0"),
        ]
    );
    assert!(companion_libraries(&runtime.join("missing.so")).is_err());
}

#[cfg(unix)]
#[test]
fn s23_4_a_main_library_symlink_outside_the_runtime_folder_is_refused() {
    use super::companion_libraries;
    use std::os::unix::fs::symlink;
    let scratch = Scratch::new("s23_4_main_symlink_outside");
    let runtime = scratch.join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let outside = scratch.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("libwhisper.so"), b"x").unwrap();
    std::fs::write(outside.join("libggml-evil.so"), b"x").unwrap();
    let linked = runtime.join("libwhisper.so");
    symlink(outside.join("libwhisper.so"), &linked).unwrap();
    let error = companion_libraries(&linked).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);
    assert!(error.to_string().contains("outside"), "{error}");
}

#[test]
fn s23_4_companions_unload_last_loaded_first() {
    use super::Companions;
    use std::cell::RefCell;
    struct Probe<'a>(&'a str, &'a RefCell<Vec<&'a str>>);
    impl Drop for Probe<'_> {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }
    let dropped = RefCell::new(Vec::new());
    drop(Companions(vec![
        Probe("libggml-base.so.0", &dropped),
        Probe("libcudart.so.12", &dropped),
        Probe("libcublasLt.so.12", &dropped),
        Probe("libcublas.so.12", &dropped),
        Probe("libggml-cpu.so.1", &dropped),
        Probe("libggml-cuda.so.1", &dropped),
        Probe("libggml.so.0", &dropped),
    ]));
    assert_eq!(
        dropped.borrow().as_slice(),
        [
            "libggml.so.0",
            "libggml-cuda.so.1",
            "libggml-cpu.so.1",
            "libcublas.so.12",
            "libcublasLt.so.12",
            "libcudart.so.12",
            "libggml-base.so.0",
        ]
    );
}

#[cfg(not(windows))]
#[test]
fn s23_4_a_failed_companion_load_unloads_the_loaded_ones_last_loaded_first() {
    use super::Companions;
    use super::load_in_order;
    use std::cell::RefCell;
    struct Probe<'a>(u32, &'a RefCell<Vec<u32>>);
    impl Drop for Probe<'_> {
        fn drop(&mut self) {
            self.1.borrow_mut().push(self.0);
        }
    }
    let dropped = RefCell::new(Vec::new());
    let result: Result<Companions<Probe<'_>>, u32> = load_in_order([1, 2, 3].into_iter(), |n| {
        if n == 3 {
            return Err(n);
        }
        Ok(Probe(n, &dropped))
    });
    assert!(matches!(result, Err(3)));
    assert_eq!(dropped.borrow().as_slice(), [2, 1]);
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
