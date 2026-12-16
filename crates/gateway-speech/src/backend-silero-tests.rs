//! The Silero detector's decisions (S-23.7's silences). Running the model
//! itself needs the real runtime (milestone 20.13).

use super::*;
fn decisions(probabilities: &[f32]) -> Vec<bool> {
    let mut hysteresis = Hysteresis::default();
    probabilities
        .iter()
        .map(|&probability| hysteresis.decide(probability))
        .collect()
}

#[test]
fn s23_7_speech_starts_at_one_half() {
    assert_eq!(decisions(&[0.0, 0.49, 0.5]), [false, false, true]);
}

#[test]
fn s23_7_speech_holds_down_to_0_35_and_ends_below_it() {
    assert_eq!(
        decisions(&[0.9, 0.49, 0.36, 0.35, 0.34, 0.49]),
        [true, true, true, true, false, false],
        "0.49 does not start it again"
    );
}

#[test]
fn s23_7_the_decision_does_not_flicker_between_the_two_thresholds() {
    let between = [0.4, 0.45, 0.36, 0.49, 0.4, 0.45];
    assert!(decisions(&between).iter().all(|speech| !speech));
    let mut speaking = vec![0.6];
    speaking.extend(between);
    assert!(decisions(&speaking).iter().all(|speech| *speech));
}

#[test]
fn s23_7_a_probability_outside_zero_to_one_is_a_detector_failure() {
    for probability in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.01, 1.01] {
        let error = validated(probability).unwrap_err();
        assert!(
            matches!(error, SpeechError::DetectorClassify { .. }),
            "{probability}: {error}"
        );
    }
    for probability in [0.0, 0.35, 1.0] {
        assert_eq!(validated(probability).ok(), Some(probability));
    }
}
