use super::Applies;
use super::SETTINGS;
use crate::settings::keys::shape;
use crate::settings::schema::Rule;
use crate::settings::schema::Shape;
/// The keys of E-1.23 and E-3.1, which S-2.6 does not list (ENHANCEMENTS.md;
/// their entries come with those enhancements; the log level's came with
/// 37a-e).
const LATER: &[&str] = &["server.mcp_server"];

/// Every key of the sections S-2.6 lists, as `<section>.<key>`, and
/// whether it has an effect.
fn section_keys() -> Vec<(String, bool)> {
    let mut found = Vec::new();
    for section in [
        "server",
        "timeouts",
        "local",
        "downloads",
        "hf",
        "ui",
        "stt",
        "tools",
    ] {
        let Some(Shape::Section(keys)) = shape(section) else {
            panic!("{section} is a section");
        };
        for key in keys {
            match key.rule {
                Rule::Table(inner) => {
                    for inner in inner {
                        found.push((format!("{section}.{}.{}", key.name, inner.name), inner.used));
                    }
                }
                _ => found.push((format!("{section}.{}", key.name), key.used)),
            }
        }
    }
    found
}

#[test]
fn s2_6_every_setting_has_one_entry_and_no_effect_keys_none() {
    for (name, used) in section_keys() {
        let entries = SETTINGS
            .iter()
            .filter(|setting| setting.name == name)
            .count();
        if !used || LATER.contains(&name.as_str()) {
            assert_eq!(entries, 0, "{name} has no entry");
        } else {
            assert_eq!(entries, 1, "{name} has one entry");
        }
    }
    let known: Vec<String> = section_keys().into_iter().map(|(name, _)| name).collect();
    for setting in SETTINGS {
        assert!(
            known.iter().any(|name| name == setting.name),
            "{}",
            setting.name
        );
    }
    assert!(
        SETTINGS
            .iter()
            .all(|setting| setting.name != "local.llama_backend")
    );
}

#[test]
fn s2_6_each_takes_effect_wording_maps_to_one_applies_value() {
    for (words, applies) in [
        ("Apply", Applies::Apply),
        ("at apply", Applies::Apply),
        (
            "Apply: the next listing or download uses it",
            Applies::Apply,
        ),
        ("Next request", Applies::NextRequest),
        ("Next request (to Hugging Face)", Applies::NextRequest),
        ("Next load", Applies::NextLoad),
        ("Next download", Applies::NextDownload),
        (
            "Next download; running ones keep their speed",
            Applies::NextDownload,
        ),
        (
            "Next download (`next_download`); listings and Remove from disk use it from then on",
            Applies::NextDownload,
        ),
        ("Next start", Applies::NextStart),
        ("Next start; hand edit only (S-2.11)", Applies::NextStart),
    ] {
        assert_eq!(Applies::from_words(words), Some(applies), "{words}");
    }
    for words in ["None", "Applying", "Next loading", ""] {
        assert_eq!(Applies::from_words(words), None, "{words}");
    }
    for setting in SETTINGS {
        assert!(
            Applies::from_words(setting.takes_effect).is_some(),
            "{}",
            setting.name
        );
    }
}

#[test]
fn s2_11_the_six_hand_edit_settings_are_the_spec_list() {
    let mut by_hand: Vec<&str> = SETTINGS
        .iter()
        .filter(|setting| setting.hand_edit)
        .map(|setting| setting.name)
        .collect();
    by_hand.sort_unstable();
    assert_eq!(
        by_hand,
        [
            "hf.base_url",
            "local.cache_dir",
            "local.llama_server_path",
            "server.api_key",
            "server.bind",
            "server.trust_loopback",
        ]
    );
    for setting in SETTINGS.iter().filter(|setting| setting.hand_edit) {
        assert_eq!(setting.applies(), Applies::NextStart, "{}", setting.name);
    }
}

#[test]
fn s2_12_the_secret_settings_are_the_spec_list() {
    let secrets: Vec<&str> = SETTINGS
        .iter()
        .filter(|setting| setting.secret)
        .map(|setting| setting.name)
        .collect();
    assert_eq!(
        secrets,
        ["server.api_key", "hf.token", "tools.web_search.api_key"]
    );
}
