use super::Backend;
use super::Role;
use super::parse;
use std::path::Path;
const MINIMAL: &str = "config-version = 0\n[server]\napi_key = \"k\"\n";

/// Two speech models and a local one, and profiles naming them.
const SPEECH: &str = "[[local_model]]\nname = \"m\"\nsource = \"o/r:Q\"\n\
     [[stt_model]]\nname = \"fast\"\nrole = \"interim\"\nsource = \"https://h/fast.bin\"\n\
     sha256 = \"  A03779C86DF3323075F5E796CB2CE5029F00EC8869EEE3FDFB897AFE36C6D002 \"\nvram_gb = 1.0\n\
     [[stt_model]]\nname = \"slow\"\nrole = \"final\"\nsource = \"https://h/slow.bin\"\n\
     [[profile]]\nname = \"both\"\nmodels = [\"slow\", \"m\", \"fast\"]\n\
     [[profile]]\nname = \"plain\"\nmodels = [\"m\"]\n";

#[test]
fn s23_2_stt_takes_its_defaults_when_left_out() {
    let settings = parse(Path::new("s.toml"), MINIMAL).unwrap();
    let stt = &settings.stt;
    assert_eq!(stt.window_seconds, 15);
    assert_eq!(stt.interval_ms, 500);
    assert!(stt.vocabulary.is_empty());
    assert_eq!(stt.backend, Backend::Auto);
}

#[test]
fn s23_2_stt_values_are_read_as_written() {
    let text = format!(
        "{MINIMAL}[stt]\nwindow_seconds = 7\ninterval_ms = 250\nvocabulary = [\"Runvil\", \"Vinnie\"]\nwhisper_backend = \"cuda\"\n"
    );
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    let stt = &settings.stt;
    assert_eq!(stt.window_seconds, 7);
    assert_eq!(stt.interval_ms, 250);
    assert_eq!(stt.vocabulary, ["Runvil", "Vinnie"]);
    assert_eq!(stt.backend, Backend::Cuda);
    let text = format!("{MINIMAL}[stt]\nwhisper_backend = \"cpu\"\n");
    let settings = parse(Path::new("s.toml"), &text).unwrap();
    assert_eq!(settings.stt.backend, Backend::Cpu);
}

#[test]
fn s23_3_the_running_profile_s_speech_models_in_its_order() {
    let settings = parse(Path::new("s.toml"), &format!("{MINIMAL}{SPEECH}")).unwrap();
    let models = settings.speech_models(Some("both"));
    let names: Vec<&str> = models.iter().map(|model| model.name.as_str()).collect();
    assert_eq!(names, ["slow", "fast"]);
    let (slow, fast) = (&models[0], &models[1]);
    assert_eq!(slow.role, Role::Final);
    assert_eq!(slow.source, "https://h/slow.bin");
    assert_eq!(slow.sha256, None);
    assert_eq!(fast.role, Role::Interim);
    assert_eq!(fast.source, "https://h/fast.bin");
    // The pin without the spaces around it (as S-18.37).
    assert_eq!(
        fast.sha256.as_deref(),
        Some("A03779C86DF3323075F5E796CB2CE5029F00EC8869EEE3FDFB897AFE36C6D002")
    );
    assert!(settings.speech_models(Some("plain")).is_empty());
    assert!(settings.speech_models(Some("nowhere")).is_empty());
    assert!(settings.speech_models(None).is_empty());
}

#[test]
fn s23_3_s1_2_start_up_local_loads_still_leave_speech_models_out() {
    let settings = parse(Path::new("s.toml"), &format!("{MINIMAL}{SPEECH}")).unwrap();
    assert_eq!(settings.start_up_models(Some("both")), ["m"]);
}
