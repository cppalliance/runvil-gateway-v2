//! S-18.37's problems with a `sha256` pin and the `source` it pins, for a
//! `[[local_model]]` entry, its projector and its helper model.

use crate::settings::Settings;
use crate::settings::SettingsError;
use crate::settings::parse_with;
use crate::settings::unsaved_key;
use std::path::Path;
/// A valid pin.
const PIN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The settings of one `[[local_model]]` named `m` with the lines `entry`.
fn read(entry: &str) -> Result<Settings, SettingsError> {
    let text = format!(
        "config-version = 0\n[server]\napi_key = \"k\"\n[[local_model]]\nname = \"m\"\n{entry}"
    );
    parse_with(
        Path::new("s.toml"),
        &text,
        &|_| None,
        Vec::new(),
        &mut unsaved_key,
    )
}

/// The problems of the entry `entry`.
fn problems(entry: &str) -> Vec<String> {
    match read(entry) {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        other => panic!("expected problems, got {other:?}"),
    }
}

#[test]
fn s18_37_each_config_problem_has_its_message() {
    assert_eq!(
        problems(&format!(
            "source = \"http://h.example/m.gguf\"\nsha256 = \"{PIN}\"\n"
        )),
        [
            "local_model \"m\": http://h.example/m.gguf is plain http; only https links with a sha256 pin may be downloaded"
        ]
    );
    assert_eq!(
        problems("source = \"HTTP://h.example/m.gguf\"\n"),
        [
            "local_model \"m\": HTTP://h.example/m.gguf is plain http; only https links with a sha256 pin may be downloaded"
        ]
    );
    assert_eq!(
        problems("source = \"https://h.example/m.gguf\"\n"),
        ["local_model \"m\": an https source needs a sha256 pin"]
    );
    assert_eq!(
        problems("source = \"https://h.example/m.gguf\"\nsha256 = \"abc\"\n"),
        ["local_model \"m\": sha256 must be 64 hexadecimal digits"]
    );
    let too_long = format!("{PIN}0");
    assert_eq!(
        problems(&format!(
            "source = \"C:/models/m.gguf\"\nsha256 = \"{too_long}\"\n"
        )),
        ["local_model \"m\": sha256 must be 64 hexadecimal digits"]
    );
    assert_eq!(
        problems(&format!(
            "source = \"org/repo:Q4_K_M\"\nsha256 = \"{PIN}\"\n"
        )),
        [
            "local_model \"m\": sha256 pins a link or a file; an org/repo:QUANT source is checked against Hugging Face's own checksums"
        ]
    );
}

#[test]
fn s18_37_the_projector_and_helper_model_tables_are_checked_too() {
    let entry = format!(
        "source = \"https://h.example/m.gguf\"\nsha256 = \"{PIN}\"\n\
         [local_model.multimodal_projector]\nsource = \"https://h.example/p.gguf\"\n\
         [local_model.speculative]\nsource = \"http://h.example/d.gguf\"\nsha256 = \"xyz\"\n"
    );
    assert_eq!(
        problems(&entry),
        [
            "local_model \"m\": multimodal_projector: an https source needs a sha256 pin",
            "local_model \"m\": speculative: http://h.example/d.gguf is plain http; only https links with a sha256 pin may be downloaded",
            "local_model \"m\": speculative: sha256 must be 64 hexadecimal digits",
        ]
    );
}

#[test]
fn s18_37_pinned_links_and_files_are_accepted_and_the_pin_is_read() {
    let upper = PIN.to_ascii_uppercase();
    let settings = read(&format!(
        "source = \"https://h.example/m.gguf\"\nsha256 = \"{upper}\"\n\
         [local_model.multimodal_projector]\nsource = \"https://h.example/p.gguf\"\nsha256 = \"{PIN}\"\n"
    ))
    .unwrap();
    assert_eq!(
        settings.local_models[0].sha256.as_deref(),
        Some(upper.as_str())
    );
    // A file on this computer may carry a pin, and a Hugging Face model
    // without one is untouched; its projector's "auto" may carry one (the
    // spec names no problem for it).
    let settings = read(&format!(
        "source = \"C:/models/m.gguf\"\nsha256 = \"{PIN}\"\n"
    ))
    .unwrap();
    assert_eq!(settings.local_models[0].sha256.as_deref(), Some(PIN));
    let settings = read(&format!(
        "source = \"org/repo:Q4_K_M\"\n\
         [local_model.multimodal_projector]\nsource = \"auto\"\nsha256 = \"{PIN}\"\n"
    ))
    .unwrap();
    assert_eq!(settings.local_models[0].sha256, None);
}

#[test]
fn s18_37_spaces_around_a_pin_are_ignored_and_the_pin_is_read_trimmed() {
    // D-144: as the existing format accepts them, in every table.
    let upper = PIN.to_ascii_uppercase();
    let settings = read(&format!(
        "source = \"https://h.example/m.gguf\"\nsha256 = \"  {upper} \"\n\
         [local_model.multimodal_projector]\nsource = \"https://h.example/p.gguf\"\nsha256 = \" {PIN}\"\n\
         [local_model.speculative]\nsource = \"C:/models/d.gguf\"\nsha256 = \"\\t{PIN}\\n\"\n"
    ))
    .unwrap();
    assert_eq!(
        settings.local_models[0].sha256.as_deref(),
        Some(upper.as_str())
    );
    // Spaces alone, or inside the digits, are still not a pin.
    assert_eq!(
        problems("source = \"https://h.example/m.gguf\"\nsha256 = \"   \"\n"),
        ["local_model \"m\": sha256 must be 64 hexadecimal digits"]
    );
    let (head, tail) = PIN.split_at(32);
    assert_eq!(
        problems(&format!(
            "source = \"https://h.example/m.gguf\"\nsha256 = \"{head} {tail}\"\n"
        )),
        ["local_model \"m\": sha256 must be 64 hexadecimal digits"]
    );
}
