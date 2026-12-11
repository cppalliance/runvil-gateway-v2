use super::Step;
use super::cuda_message;
use super::failure_line;
use crate::llama::scratch::Scratch;
use crate::settings::Backend;
use crate::speech::Speech;
use crate::speech::engine::EnginePolicy;
use crate::speech::runtime::Silero;
use crate::speech::runtime::SpeechRuntime;
use crate::speech::stand_in::Loudness;
use crate::speech::stand_in::StandInFactory;
use std::fs;
use std::sync::Arc;
use std::time::Duration;
use std::time::Instant;
#[test]
fn s23_5_a_failure_line_names_the_step_that_failed() {
    let lines = [
        (Step::Opening, "opening the program's files"),
        (Step::Runtime, "getting the speech runtime"),
        (
            Step::Model("fast-ears".to_owned()),
            "getting the speech model \"fast-ears\"",
        ),
        (Step::Engine, "loading the speech engine"),
    ];
    for (step, words) in lines {
        assert_eq!(
            failure_line(&step, "the reason"),
            format!("speech failed to load while {words}: the reason")
        );
    }
}

#[test]
fn s23_4_d121_an_explicit_cuda_that_cannot_start_says_what_to_set() {
    assert_eq!(
        cuda_message(Backend::Cuda, "no CUDA device".to_owned()),
        "The CUDA build of the speech runtime could not start on this computer (no CUDA device). Set [stt] whisper_backend to \"auto\" or \"cpu\"."
    );
    for backend in [Backend::Auto, Backend::Cpu] {
        assert_eq!(cuda_message(backend, "why".to_owned()), "why");
    }
}

#[tokio::test]
async fn s1_24_s23_5_the_stop_ends_speech_within_its_limit_with_nothing_loaded() {
    let speech = Arc::new(Speech::new(vec!["fast-ears".to_owned()]));
    let started = Instant::now();
    speech.stop(Duration::from_secs(5)).await;
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(*speech.stopping.watch().borrow());
    assert!(!speech.ready());
}

/// A stand-in runtime from scripts in `scratch`.
fn stand_in_runtime(scratch: &Scratch) -> SpeechRuntime {
    let (script, vad) = (scratch.join("fast.json"), scratch.join("vad.bin"));
    fs::write(&script, br#"{"words": ["ask"]}"#).unwrap();
    fs::write(&vad, b"stand-in").unwrap();
    SpeechRuntime::build(
        StandInFactory::new(script, None),
        EnginePolicy::new(15, 500, false).unwrap(),
        Vec::new(),
        Silero::new(vad, Arc::new(Loudness)),
    )
    .unwrap()
}

#[test]
fn s23_5_s23_6_a_finished_load_makes_speech_ready() {
    let scratch = Scratch::new("speech_publish_ready");
    let speech = Speech::new(vec!["fast-ears".to_owned()]);
    speech.publish(stand_in_runtime(&scratch));
    assert!(speech.ready());
    assert_eq!(speech.listed(), ["fast-ears"]);
    speech.runtime.shutdown();
}

#[test]
fn s1_24_s23_5_a_load_ending_after_the_stop_never_makes_speech_ready() {
    let scratch = Scratch::new("speech_publish_after_stop");
    let speech = Speech::new(vec!["fast-ears".to_owned()]);
    speech.stopping.request();
    speech.publish(stand_in_runtime(&scratch));
    assert!(!speech.ready());
    assert!(speech.listed().is_empty());
    // Its workers were ended, not left published.
    assert!(speech.runtime.active().is_none());
}

#[test]
fn s1_24_the_stops_first_step_ends_open_sessions_and_admits_no_new_one() {
    let scratch = Scratch::new("speech_end_sessions");
    let speech = Speech::new(vec!["fast-ears".to_owned()]);
    speech.publish(stand_in_runtime(&scratch));
    let open = speech.lease().expect("a session is admitted once ready");
    speech.end_sessions();
    assert!(open.epoch().is_cancelled(), "the open session ends at once");
    assert!(speech.lease().is_none(), "no new session");
    assert!(*speech.stopping.watch().borrow(), "the load is told too");
    drop(open);
    speech.runtime.shutdown();
}
