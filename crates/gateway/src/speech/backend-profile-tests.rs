//! Each role's decoding settings (S-23.2's window, S-23.7's passes).

use super::*;
use crate::speech::whisper::SamplingStrategy;
use std::ffi::c_int;
fn greedy() -> FullParams {
    FullParams::new(SamplingStrategy::Greedy { best_of: 1 })
}

fn seconds(seconds: usize) -> usize {
    seconds * EnginePolicy::SAMPLE_RATE
}

/// What an interim profile on 8 cores with `max_tokens` sets for a pass
/// whose encoder context is `audio_ctx` (whisper's own when `None`).
fn interim_params(audio_ctx: Option<c_int>, max_tokens: c_int) -> FullParams {
    let mut expected = greedy();
    expected.set_single_segment(true);
    expected.set_n_threads(4);
    expected.set_temperature_inc(0.0);
    if let Some(frames) = audio_ctx {
        expected.set_audio_ctx(frames);
    }
    expected.set_max_tokens(max_tokens);
    expected.set_token_timestamps(true);
    expected.set_no_timestamps(false);
    expected
}

/// `FullParams` keeps its members private: its `Debug` text is the view.
fn assert_applies_as(profile: RoleProfile, samples: usize, expected: &FullParams) {
    let mut applied = greedy();
    profile.apply(&mut applied, samples);
    let applied = format!("{applied:?}");
    assert_ne!(applied, format!("{:?}", greedy()));
    assert_eq!(applied, format!("{expected:?}"), "{samples} samples");
}

#[test]
fn s23_2_the_interim_role_sets_every_member_on_the_pass() {
    assert_applies_as(
        RoleProfile::interim(15, 8),
        seconds(15),
        &interim_params(Some(896), 60),
    );
}

#[test]
fn s23_2_the_encoder_context_fits_each_pass_rather_than_the_window() {
    let profile = RoleProfile::interim(10, 8);
    assert_applies_as(profile, seconds(3), &interim_params(Some(512), 40));
    assert_applies_as(profile, seconds(10), &interim_params(Some(640), 40));
    assert_applies_as(profile, seconds(12), &interim_params(Some(768), 40));
    assert_applies_as(profile, seconds(27), &interim_params(None, 40));
}

#[test]
fn s23_7_the_final_role_sets_segments_and_threads_and_keeps_whispers_defaults() {
    let mut expected = greedy();
    expected.set_single_segment(false);
    expected.set_n_threads(4);
    assert_applies_as(RoleProfile::final_pass(8), seconds(3), &expected);
    assert_applies_as(RoleProfile::final_pass(8), seconds(12), &expected);
    assert!(!RoleProfile::final_pass(8).token_timestamps);
}

#[test]
fn s23_7_the_encoder_context_covers_the_pass_and_a_margin_in_64_frame_blocks() {
    assert_eq!(interim_audio_ctx(seconds(8)), Some(576));
    assert_eq!(interim_audio_ctx(seconds(12)), Some(768));
    assert_eq!(interim_audio_ctx(seconds(15)), Some(896));
    assert_eq!(interim_audio_ctx(seconds(26)), Some(1472));
    assert_eq!(interim_audio_ctx(163_840), Some(640), "512 frames");
    assert_eq!(interim_audio_ctx(163_841), Some(704), "a part frame counts");
}

#[test]
fn s23_7_the_encoder_context_stays_between_512_frames_and_whispers_full_one() {
    assert_eq!(interim_audio_ctx(0), Some(512));
    assert_eq!(interim_audio_ctx(40_000), Some(512));
    assert_eq!(interim_audio_ctx(seconds(7)), Some(512));
    assert_eq!(interim_audio_ctx(seconds(27)), None, "past 1500 frames");
    assert_eq!(interim_audio_ctx(usize::MAX), None);
}

#[test]
fn s23_7_each_role_takes_half_the_cores_between_one_and_four() {
    assert_eq!(decode_threads(0), 1);
    assert_eq!(decode_threads(2), 1);
    assert_eq!(decode_threads(6), 3);
    assert_eq!(decode_threads(8), 4);
    assert_eq!(decode_threads(32), 4);
    assert_eq!(RoleProfile::interim(12, 2).n_threads, 1);
    assert_eq!(RoleProfile::final_pass(1).n_threads, 1);
}

#[test]
fn s23_2_the_interim_role_allows_four_tokens_per_window_second() {
    assert_eq!(RoleProfile::interim(1, 8).max_tokens, Some(4));
    assert_eq!(RoleProfile::interim(8, 8).max_tokens, Some(32));
    assert_eq!(
        RoleProfile::interim(u64::MAX, 8).max_tokens,
        Some(c_int::MAX)
    );
    assert!(RoleProfile::interim(15, 8).token_timestamps);
}
