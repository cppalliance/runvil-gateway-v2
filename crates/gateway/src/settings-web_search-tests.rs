use super::Settings;
use super::parse;
use super::parse_with;
use super::unsaved_key;
use super::*;
use crate::llama::scratch::Scratch;
use gateway_providers::is_search_freshness as is_freshness;
use gateway_secrets::SecretStore as Store;
use std::path::Path;
const KEY: &str = "config-version = 0\n[server]\napi_key = \"own-key-0001\"\n";

/// The settings `text` (after [`KEY`]) gives.
fn settings(text: &str) -> Settings {
    parse(Path::new("gateway.toml"), &format!("{KEY}{text}")).unwrap()
}

/// The search the settings `text` (after [`KEY`]) set up.
fn search(text: &str) -> WebSearch {
    settings(text).web_search.unwrap()
}

#[test]
fn s23_8_no_section_sets_up_no_search() {
    assert_eq!(settings("").web_search, None);
    assert_eq!(settings("[tools]\n").web_search, None);
}

#[test]
fn s23_8_the_search_in_effect_has_the_defaults() {
    let search = search("[tools.web_search]\nprovider = \"brave\"\n");
    assert_eq!(search.provider, Provider::Brave);
    assert_eq!(search.base_url, "https://api.search.brave.com/res/v1");
    assert_eq!(search.api_key, None);
    assert_eq!(
        (search.default_count, search.max_count, search.max_per_host),
        (10, 20, 2)
    );
    assert_eq!(search.default_freshness, "");
    assert_eq!(search.default_safesearch, "");
    assert!(search.strip_tracking);
}

#[test]
fn s23_8_the_search_in_effect_has_the_section_s_values() {
    let search = search(
        "[tools.web_search]\nprovider = \"brave\"\napi_key = \"BSA-file-key-0001\"\n\
         base_url = \"http://127.0.0.1:9/res/v1/\"\ndefault_count = 3\nmax_count = 255\n\
         max_per_host = 1\ndefault_freshness = \"2025-01-01to2025-02-01\"\n\
         default_safesearch = \"strict\"\nstrip_tracking = false\n",
    );
    assert_eq!(search.base_url, "http://127.0.0.1:9/res/v1");
    assert_eq!(search.api_key.as_deref(), Some("BSA-file-key-0001"));
    assert_eq!(
        (search.default_count, search.max_count, search.max_per_host),
        (3, 255, 1)
    );
    assert_eq!(search.default_freshness, "2025-01-01to2025-02-01");
    assert_eq!(search.default_safesearch, "strict");
    assert!(!search.strip_tracking);
}

#[test]
fn s2_2_s2_3_the_file_s_key_may_be_a_reference() {
    let text = format!("{KEY}[tools.web_search]\nprovider = \"brave\"\napi_key = \"${{BRAVE}}\"\n");
    let var = |name: &str| (name == "BRAVE").then(|| "BSA-from-variable".to_owned());
    let settings = parse_with(
        Path::new("gateway.toml"),
        &text,
        &var,
        Vec::new(),
        &mut unsaved_key,
    )
    .unwrap();
    assert_eq!(
        settings.web_search.unwrap().api_key.as_deref(),
        Some("BSA-from-variable")
    );
}

#[test]
fn s2_2_s2_13_the_key_in_effect_is_the_file_s_else_the_saved_one() {
    let saved = Saved::for_tests(&[(SEARCH_KEY, "BSA-saved-key-0001")]);
    // The file's key wins.
    let mut with_file =
        settings("[tools.web_search]\nprovider = \"brave\"\napi_key = \"BSA-file-key-0001\"\n");
    with_file.fill_saved(saved.clone());
    let in_effect = with_file.web_search.as_ref().unwrap().api_key.as_deref();
    assert_eq!(in_effect, Some("BSA-file-key-0001"));
    assert_eq!(
        with_file.saved.value(SEARCH_KEY),
        Some("BSA-saved-key-0001")
    );
    // None in the file, or a blank one: the saved key.
    for text in ["", "api_key = \"\"\n", "api_key = \"   \"\n"] {
        let mut no_file = settings(&format!("[tools.web_search]\nprovider = \"brave\"\n{text}"));
        no_file.fill_saved(saved.clone());
        let in_effect = no_file.web_search.unwrap().api_key;
        assert_eq!(in_effect.as_deref(), Some("BSA-saved-key-0001"), "{text}");
    }
    // An empty saved key, or none, is no key.
    for saved in [Saved::for_tests(&[(SEARCH_KEY, " ")]), Saved::default()] {
        let mut none = settings("[tools.web_search]\nprovider = \"brave\"\n");
        none.fill_saved(saved);
        assert_eq!(none.web_search.unwrap().api_key, None);
    }
    // A saved key with no section sets up nothing.
    let mut no_section = settings("");
    no_section.fill_saved(Saved::for_tests(&[(SEARCH_KEY, "BSA-saved-key-0001")]));
    assert_eq!(no_section.web_search, None);
}

#[test]
fn s2_14_an_unreadable_saved_search_key_counts_as_none() {
    let scratch = Scratch::new("web-search-unreadable-key");
    std::fs::create_dir(scratch.join("state")).unwrap();
    let store = Store::new(
        scratch.join("gateway.secrets.toml"),
        scratch.join("state").join("secret.key"),
    );
    // A key saved for another setting, moved to the search's entry, does
    // not decrypt (S-2.13).
    store.save("hf.token", "BSA-moved-key-0001").unwrap();
    let moved = std::fs::read_to_string(store.file()).unwrap().replace(
        "setting = \"hf.token\"",
        &format!("setting = \"{SEARCH_KEY}\""),
    );
    std::fs::write(store.file(), moved).unwrap();
    let saved = store.read();
    assert_eq!(saved.reenter(), [SEARCH_KEY]);
    let mut settings = settings("[tools.web_search]\nprovider = \"brave\"\n");
    settings.fill_saved(saved);
    assert_eq!(settings.web_search.unwrap().api_key, None);
}

#[test]
fn s3_15_the_search_key_is_never_shown_by_debug() {
    let search =
        search("[tools.web_search]\nprovider = \"brave\"\napi_key = \"BSA-secret-debug-77\"\n");
    let shown = format!("{search:?}");
    assert!(!shown.contains("BSA-secret-debug-77"), "{shown}");
    assert!(shown.contains("<redacted>"), "{shown}");
}

#[test]
fn s3_15_the_search_key_is_among_the_keys_hidden_from_the_log() {
    let mut settings = settings(
        "[tools.web_search]\nprovider = \"brave\"\napi_key = \"BSA-file-key-0002\"\n\
         [[endpoint]]\nid = \"e\"\nbase_url = \"https://x.example/v1\"\napi_key = \"sk-endpoint-0002\"\n",
    );
    settings.fill_saved(Saved::default());
    let keys = settings.provider_keys();
    assert!(keys.contains(&"BSA-file-key-0002"), "{keys:?}");
    assert!(keys.contains(&"sk-endpoint-0002"), "{keys:?}");
    // The saved one when the file has none.
    let mut saved = self::settings("[tools.web_search]\nprovider = \"brave\"\n");
    saved.fill_saved(Saved::for_tests(&[(SEARCH_KEY, "BSA-saved-key-0002")]));
    assert_eq!(saved.provider_keys(), ["BSA-saved-key-0002"]);
}

#[test]
fn s23_9_freshness_is_a_period_or_a_date_range() {
    for good in ["pd", "pw", "pm", "py", "2025-01-01to2025-02-01"] {
        assert!(is_freshness(good), "{good}");
    }
    for bad in [
        "",
        "week",
        "PD",
        "2025-01-01",
        "2025-01-01to",
        "2025-1-01to2025-02-01",
        "2025-01-01 to 2025-02-01",
    ] {
        assert!(!is_freshness(bad), "{bad}");
    }
}

/// The problems the settings `text` (after [`KEY`]) have.
fn problems(text: &str) -> Vec<String> {
    match parse(Path::new("gateway.toml"), &format!("{KEY}{text}")) {
        Err(super::SettingsError::Invalid { problems, .. }) => problems.messages(),
        other => panic!("expected problems, got {other:?}"),
    }
}

/// A section with `base_url` set to `address`.
fn at(address: &str) -> String {
    format!("[tools.web_search]\nprovider = \"brave\"\nbase_url = \"{address}\"\n")
}

#[test]
fn s23_8_a_plain_http_base_url_off_this_computer_is_refused() {
    // Decision 512 item 9: the key never travels unencrypted.
    let said = "tools.web_search.base_url must be an https:// address unless it is on this computer (localhost, 127.x.x.x or ::1), so the key is never sent unencrypted";
    for address in [
        "http://search.example/res/v1",
        "http://api.search.brave.com/res/v1",
        "http://192.168.1.2:8080/res/v1",
        "http://10.0.0.1/",
        "http://128.0.0.1/",
        "http://0.0.0.0:9/",
        "http://[::]:9/",
        "http://[fe80::1]/",
        "http://localhost.example/",
        "http://my.localhost/",
        "http://127.0.0.1.example/",
        "http://user@search.example/",
        "http://127.0.0.1@search.example/",
    ] {
        assert_eq!(problems(&at(address)), [said], "{address}");
    }
    // Not an address at all keeps S-23.8's own message.
    for address in ["ftp://a.example/", "http://", "search.example"] {
        assert_eq!(
            problems(&at(address)),
            ["tools.web_search.base_url must be an http:// or https:// address"],
            "{address}"
        );
    }
}

#[test]
fn s23_8_a_plain_http_base_url_on_this_computer_or_https_is_accepted() {
    for address in [
        "http://127.0.0.1:9/res/v1",
        "http://127.255.0.9/",
        "http://localhost:9/res/v1",
        "http://LOCALHOST/",
        "http://localhost./",
        "http://[::1]:9/",
        "http://[::ffff:127.0.0.1]:9/",
        "https://search.example/res/v1",
        "https://192.168.1.2/",
    ] {
        assert_eq!(
            search(&at(address)).base_url,
            address.trim_end_matches('/'),
            "{address}"
        );
    }
}
