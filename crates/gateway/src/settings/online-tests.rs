use super::*;
use crate::settings::SettingsError;
use crate::settings::parse;
use std::path::Path;
/// The problems the settings `text` gives.
fn problems(text: &str) -> Vec<String> {
    match parse(Path::new("gateway.toml"), text) {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        Ok(_) => Vec::new(),
        Err(other) => vec![other.to_string()],
    }
}

const KEY: &str = "config-version = 0\n[server]\napi_key = \"k\"\n";

#[test]
fn s16_24_file_addresses_are_checked() {
    let cases = [
        (
            "not a url",
            "endpoint \"e\".base_url: not a url is not a URL",
        ),
        (
            "ftp://x/v1",
            "endpoint \"e\".base_url: ftp://x/v1 must start with http:// or https://",
        ),
        ("http://", "endpoint \"e\".base_url: http:// has no host"),
        (
            "http://169.254.169.254/v1",
            "endpoint \"e\".base_url: http://169.254.169.254/v1 points at a cloud metadata address, which is not allowed",
        ),
        (
            "http://Metadata.Google.Internal./v1",
            "endpoint \"e\".base_url: http://Metadata.Google.Internal./v1 points at a cloud metadata address, which is not allowed",
        ),
        (
            "http://[fe80::1]/v1",
            "endpoint \"e\".base_url: http://[fe80::1]/v1 points at a cloud metadata address, which is not allowed",
        ),
        (
            "http://100.100.100.200/",
            "endpoint \"e\".base_url: http://100.100.100.200/ points at a cloud metadata address, which is not allowed",
        ),
    ];
    for (url, message) in cases {
        let text = format!("{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"{url}\"\n");
        assert_eq!(problems(&text), vec![message.to_owned()], "{url}");
    }
    // This computer and the home network are allowed by hand (S-16.24).
    for url in ["http://localhost:11434/v1", "http://192.168.1.10:1234/v1"] {
        let text = format!("{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"{url}\"\n");
        assert!(problems(&text).is_empty(), "{url}");
    }
}

#[test]
fn s16_2_rules_inside_one_model() {
    let text = format!(
        "{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"https://x/v1\"\n\
         [[model]]\nname = \"a\"\nkind = \"embedding\"\nthinking = \"always\"\nendpoints = [\"e\"]\n\
         [[model]]\nname = \"b\"\ndefault_effort = \"high\"\nthinking = \"always\"\nendpoints = [\"e\"]\n\
         [[model]]\nname = \"c\"\neffort_levels = [\"low\"]\ndefault_effort = \"high\"\nthinking = \"always\"\nendpoints = [\"e\"]\n\
         [[model]]\nname = \"d\"\neffort_levels = [\"low\"]\nendpoints = [\"e\"]\n\
         [[model]]\nname = \"f\"\ncontext = 10\nmax_output = 11\nendpoints = [\"e\"]\n\
         [[model]]\nname = \"g\"\nendpoints = [\"e\"]\n[model.capabilities]\nvoices = [\"x\"]\n"
    );
    assert_eq!(
        problems(&text),
        vec![
            "model \"a\".thinking: only chat models have it",
            "model \"b\".default_effort: needs effort_levels",
            "model \"c\".default_effort: must be one of effort_levels",
            "model \"d\": effort fields need thinking other than never",
            "model \"f\".max_output: not above context",
            "model \"g\".voices: only speech models have it",
        ]
    );
}

#[test]
fn s16_1_s16_2_entries_in_effect() {
    let text = format!(
        "{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"https://x/v1/\"\napi_key = \"sk-1\"\nheaders = {{ \"X-A\" = \"b\" }}\n\
         [[endpoint]]\nid = \"g\"\nprotocol = \"gemini\"\nbase_url = \"https://y\"\n\
         [[model]]\nname = \"m\"\ncontext = 128000\nendpoints = [\"e\", \"g\"]\nprovider = \"openai\"\n\
         [model.capabilities]\nimages = true\n\
         [[model]]\nname = \"s\"\nkind = \"speech\"\nendpoints = [\"e\"]\n"
    );
    let settings = parse(Path::new("gateway.toml"), &text).unwrap();
    let online = &settings.online;
    assert_eq!(online.endpoints.len(), 2);
    let e = &online.endpoints[0];
    assert_eq!(
        (e.base_url.as_str(), e.api_key.as_deref(), e.protocol),
        ("https://x/v1", Some("sk-1"), Protocol::OpenAi)
    );
    assert_eq!(e.headers, vec![("X-A".to_owned(), "b".to_owned())]);
    assert_eq!(online.endpoints[1].protocol, Protocol::Gemini);
    assert!(!format!("{e:?}").contains("sk-1"));
    // The speech model is kept in the file but not in effect (S-16.2).
    assert_eq!(online.models.len(), 1);
    let (m, served_by) = online.find("m").unwrap();
    assert_eq!(served_by.id, "e");
    assert_eq!(
        (
            m.kind.as_str(),
            m.thinking.as_str(),
            m.upstream.as_str(),
            m.context
        ),
        ("chat", "never", "m", Some(128_000))
    );
    assert_eq!(
        serde_json::Value::Object(m.capabilities.clone()),
        serde_json::json!({"images": true, "provider": "openai"})
    );
}

#[test]
fn s2_2_an_endpoint_takes_its_saved_key_when_the_file_has_none() {
    let endpoint = toml::from_str::<Table>("id = \"e\"\nbase_url = \"https://x/v1\"").unwrap();
    let saved = Saved::for_tests(&[("endpoint.e.api_key", "sk-saved")]);
    let mut online = Online::of(&[endpoint], &[]);
    online.fill_saved(&saved);
    assert_eq!(online.endpoints[0].api_key.as_deref(), Some("sk-saved"));
}

/// The problems the staged settings `text` gives against `disk`.
fn staged_problems(text: &str, disk: &str) -> Vec<String> {
    let disk: Table = toml::from_str(disk).unwrap();
    let var = |_: &str| None;
    let parsed = crate::settings::parse_against(
        Path::new("gateway.toml"),
        text,
        &var,
        Vec::new(),
        &mut crate::settings::unsaved_key,
        Some(&disk),
    );
    match parsed {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        Ok(_) => Vec::new(),
        Err(other) => vec![other.to_string()],
    }
}

#[test]
fn s16_24_a_staged_address_here_or_on_the_home_network_is_refused() {
    let endpoint = |url: &str| format!("{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"{url}\"\n");
    for url in [
        "http://localhost:11434/v1",
        "http://127.0.0.1:1234/v1",
        "http://192.168.1.10:1234/v1",
        "http://10.0.0.2/v1",
        "http://[::1]:8080/v1",
        "http://my-box.local/v1",
        "http://[fec0::1]/v1",
        "http://[::127.0.0.1]/v1",
        "http://[::10.0.0.2]/v1",
    ] {
        assert_eq!(
            staged_problems(&endpoint(url), KEY),
            vec![format!(
                "endpoint \"e\".base_url: {url} is on this computer or the home network: such an address can only be written in gateway.toml by hand"
            )],
            "{url}"
        );
    }
    // The connection's address already in the file, left unchanged, stays.
    let here = endpoint("http://localhost:11434/v1");
    assert!(staged_problems(&here, &here).is_empty());
    // A metadata address is refused in a staged edit too.
    assert_eq!(
        staged_problems(&endpoint("http://169.254.169.254/"), KEY),
        vec![
            "endpoint \"e\".base_url: http://169.254.169.254/ points at a cloud metadata address, which is not allowed"
                .to_owned()
        ]
    );
    // An address outside is fine.
    assert!(staged_problems(&endpoint("https://api.openai.com/v1"), KEY).is_empty());
}

#[test]
fn s16_24_s16_1_a_trailing_slash_is_the_file_s_address_left_unchanged() {
    let endpoint = |url: &str| format!("{KEY}[[endpoint]]\nid = \"e\"\nbase_url = \"{url}\"\n");
    let disk = endpoint("http://localhost:11434/v1");
    assert!(staged_problems(&endpoint("http://localhost:11434/v1/"), &disk).is_empty());
    let disk_slash = endpoint("http://localhost:11434/v1/");
    assert!(staged_problems(&endpoint("http://localhost:11434/v1"), &disk_slash).is_empty());
    for moved in ["http://localhost:11435/v1", "http://localhost:11434/v2"] {
        assert_eq!(staged_problems(&endpoint(moved), &disk).len(), 1, "{moved}");
    }
}
