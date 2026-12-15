use super::RECOMMENDED_SPEECH_MODELS;
use super::Speech;
use super::default_profile_models;
use super::first_run_text;
use crate::llama::scratch::Scratch;
use crate::settings::FIRST_RUN_MODEL;
use crate::settings::load_or_create;
use crate::settings::parse;
use crate::settings::unsaved_key;
use std::cell::Cell;
use std::fs;
use std::path::Path;
const KEY: &str = "abababababababababababababababababababababababababababababababab";

/// The recommended speech models exactly as S-23.3 writes them, in S-2.1's
/// place (after `[[local_model]]`, before `[[profile]]`).
const SPEECH_ENTRIES: &str = "[[stt_model]]\n\
     name = \"whisper-base-en\"\n\
     role = \"interim\"\n\
     source = \"https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin\"\n\
     sha256 = \"a03779c86df3323075f5e796cb2ce5029f00ec8869eee3fdfb897afe36c6d002\"\n\
     vram_gb = 1.0\n\
     \n\
     [[stt_model]]\n\
     name = \"whisper-small-en\"\n\
     role = \"final\"\n\
     source = \"https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en.bin\"\n\
     sha256 = \"c6138d6d58ecc8322097e0f987c32f1be8bb0a18532a3f88f734d1bbf9c41e5d\"\n\
     vram_gb = 2.0\n\
     \n\
     [[profile]]\n";

#[test]
fn s23_3_c12_1_the_first_run_file_holds_the_recommended_speech_models() {
    let text = first_run_text(KEY, Speech::Included);
    assert!(text.contains(SPEECH_ENTRIES), "{text}");
    assert!(
        text.find("[[local_model]]") < text.find("[[stt_model]]"),
        "{text}"
    );
    assert!(
        text.ends_with(&format!(
            "[[profile]]\nname = \"default\"\nmodels = [\"{FIRST_RUN_MODEL}\", \"whisper-base-en\", \"whisper-small-en\"]\n"
        )),
        "{text}"
    );
    // It passes every check, and the speech models are not local models:
    // the start-up loads only the local one (S-23.3, decision 98).
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(settings.start_up_models(Some("default")), [FIRST_RUN_MODEL]);
    assert_eq!(settings.local_models.len(), 1);
    // S-23.3's `vram_gb` is kept, with S-2.5's note (decision 124).
    for name in ["whisper-base-en", "whisper-small-en"] {
        let note =
            format!("stt_model \"{name}\".vram_gb is accepted but has no effect in this Gateway");
        assert!(settings.notes.contains(&note), "{:?}", settings.notes);
    }
    let names: Vec<_> = RECOMMENDED_SPEECH_MODELS.iter().map(|m| m.name).collect();
    assert_eq!(names, ["whisper-base-en", "whisper-small-en"]);
}

#[test]
fn c3_11_s23_3_declined_speech_leaves_out_the_speech_models() {
    let text = first_run_text(KEY, Speech::Declined);
    assert!(!text.contains("stt_model"), "{text}");
    assert!(!text.contains("whisper"), "{text}");
    // The local model's entry stays, and `default` still names it
    // (the owner's answer, 2026-11-21: A; OVERNIGHT-DECISIONS.md 120).
    assert!(text.contains("[[local_model]]\n"), "{text}");
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(settings.start_up_models(Some("default")), [FIRST_RUN_MODEL]);
}

#[test]
fn c3_11_s23_3_declined_speech_keeps_the_local_model_in_default() {
    // The owner's answer, 2026-11-21: A (OVERNIGHT-DECISIONS.md 120):
    // only the speech models are dropped.
    let text = first_run_text(KEY, Speech::Declined);
    assert!(
        text.ends_with(&format!(
            "[[profile]]\nname = \"default\"\nmodels = [\"{FIRST_RUN_MODEL}\"]\n"
        )),
        "{text}"
    );
}

#[test]
fn c3_11_the_other_answer_stays_one_switch_away() {
    assert_eq!(
        default_profile_models(Speech::Declined, false),
        Vec::<&str>::new()
    );
    assert_eq!(
        default_profile_models(Speech::Declined, true),
        [FIRST_RUN_MODEL]
    );
    for keep in [false, true] {
        assert_eq!(
            default_profile_models(Speech::Included, keep),
            [FIRST_RUN_MODEL, "whisper-base-en", "whisper-small-en"]
        );
    }
}

#[test]
fn c3_11_the_installers_choice_is_read_only_when_the_first_run_file_is_written() {
    let scratch = Scratch::new("c3_11_read_once");
    let path = scratch.join("gateway.toml");
    let temp = scratch.join("gateway.toml.1.rv-tmp");
    let asked = Cell::new(0);
    let declined = || {
        asked.set(asked.get() + 1);
        Speech::Declined
    };
    let (settings, created) =
        load_or_create(&path, &temp, true, &[], &declined, &mut unsaved_key).unwrap();
    assert!(created);
    assert_eq!(asked.get(), 1);
    assert!(!fs::read_to_string(&path).unwrap().contains("stt_model"));
    assert_eq!(settings.profiles.len(), 1);
    // A later start, and a file that is not the default one, never ask.
    let (_, created) =
        load_or_create(&path, &temp, true, &[], &declined, &mut unsaved_key).unwrap();
    assert!(!created);
    let other = scratch.join("other.toml");
    assert!(load_or_create(&other, &temp, false, &[], &declined, &mut unsaved_key).is_err());
    assert_eq!(asked.get(), 1);
}

#[test]
fn c3_11_c12_1_an_included_choice_writes_the_speech_models() {
    let scratch = Scratch::new("c3_11_included");
    let path = scratch.join("gateway.toml");
    let temp = scratch.join("gateway.toml.1.rv-tmp");
    let (settings, created) = load_or_create(
        &path,
        &temp,
        true,
        &[],
        &|| Speech::Included,
        &mut unsaved_key,
    )
    .unwrap();
    assert!(created);
    assert!(gateway_platform::test_support::only_owner(&path).unwrap());
    assert_eq!(
        settings.profiles[0].models,
        [FIRST_RUN_MODEL, "whisper-base-en", "whisper-small-en"]
    );
    assert!(fs::read_to_string(&path).unwrap().contains(SPEECH_ENTRIES));
}
