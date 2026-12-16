use super::FullParams;
use super::SamplingStrategy;
use super::abort_requested;
use super::raw;
use std::ffi::CStr;
use std::ffi::c_void;
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::sync::atomic::Ordering;
fn flag_data(flag: &Arc<AtomicBool>) -> *mut c_void {
    Arc::as_ptr(flag).cast_mut().cast()
}

/// Native parameters with every member zero, as whisper's null defaults.
fn null_native() -> raw::FullParams {
    // SAFETY: every raw::FullParams member is an integer, float, bool, raw
    // pointer, nullable function pointer, or a struct of those, and all-zero
    // bytes are a valid value of each.
    unsafe { std::mem::zeroed() }
}

/// Native parameters with the decode members at whisper b4938's defaults.
fn default_native() -> raw::FullParams {
    let mut native = null_native();
    native.n_threads = 4;
    native.temperature_inc = 0.2;
    native.suppress_blank = true;
    native
}

fn greedy() -> FullParams {
    FullParams::new(SamplingStrategy::Greedy { best_of: 1 })
}

#[test]
fn s23_5_each_setting_lands_in_its_native_member() {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 3 });
    params.set_language("en").unwrap();
    params.set_initial_prompt("Runvil, Gateway").unwrap();
    params.set_translate(true);
    params.set_no_context(true);
    params.set_single_segment(true);
    params.set_no_timestamps(true);
    params.set_print_special(true);
    params.set_print_progress(true);
    params.set_print_realtime(true);
    params.set_print_timestamps(true);
    params.set_suppress_blank(false);
    params.set_suppress_nst(true);
    params.set_temperature_inc(0.0);
    params.set_audio_ctx(768);
    params.set_max_tokens(44);
    params.set_n_threads(2);
    params.set_token_timestamps(true);
    let mut native = default_native();
    params.apply(&mut native);
    assert_eq!(native.greedy.best_of, 3);
    // SAFETY: apply pointed both members at C strings `params` owns, alive
    // for this test.
    let (language, prompt) = unsafe {
        (
            CStr::from_ptr(native.language),
            CStr::from_ptr(native.initial_prompt),
        )
    };
    assert_eq!(language.to_str().unwrap(), "en");
    assert!(!native.detect_language, "English only, never detected");
    assert_eq!(prompt.to_str().unwrap(), "Runvil, Gateway");
    assert!(native.translate && native.no_context && native.single_segment);
    assert!(native.no_timestamps && native.print_special && native.print_progress);
    assert!(native.print_realtime && native.print_timestamps && native.suppress_nst);
    assert!(!native.suppress_blank);
    assert_eq!(native.temperature_inc.to_bits(), 0.0_f32.to_bits());
    assert_eq!(native.audio_ctx, 768);
    assert_eq!(native.max_tokens, 44);
    assert_eq!(native.n_threads, 2);
    assert!(native.token_timestamps);
}

#[test]
fn s23_5_unset_settings_keep_whispers_defaults() {
    let mut native = default_native();
    greedy().apply(&mut native);
    let defaults = default_native();
    assert_eq!(native.n_threads, defaults.n_threads);
    assert_eq!(
        native.temperature_inc.to_bits(),
        defaults.temperature_inc.to_bits()
    );
    assert_eq!(native.suppress_blank, defaults.suppress_blank);
    assert_eq!(native.audio_ctx, defaults.audio_ctx);
    assert_eq!(native.max_tokens, defaults.max_tokens);
    assert!(native.language.is_null() && native.initial_prompt.is_null());
}

#[test]
fn s23_5_the_abort_callback_reads_the_flag_at_its_address() {
    assert!(!abort_requested(ptr::null_mut()), "no address never aborts");
    let flag = Arc::new(AtomicBool::new(false));
    assert!(!abort_requested(flag_data(&flag)));
    flag.store(true, Ordering::Release);
    assert!(abort_requested(flag_data(&flag)), "a set flag aborts");
}

#[test]
fn s23_5_the_abort_callback_is_installed_only_with_a_flag() {
    let mut native = null_native();
    greedy().apply(&mut native);
    assert!(native.abort_callback.is_none());
    assert!(native.abort_callback_user_data.is_null());

    let flag = Arc::new(AtomicBool::new(false));
    let mut params = greedy();
    params.set_abort_flag(Arc::clone(&flag));
    let mut native = null_native();
    params.apply(&mut native);
    assert!(ptr::eq(native.abort_callback_user_data, flag_data(&flag)));
    let callback = native.abort_callback.unwrap();
    assert!(!callback(native.abort_callback_user_data));
    flag.store(true, Ordering::Release);
    assert!(
        callback(native.abort_callback_user_data),
        "it reads the flag"
    );
}
