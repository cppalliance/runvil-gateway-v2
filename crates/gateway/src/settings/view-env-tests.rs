use super::Variable;
use super::list;
use super::names;
use crate::llama::scratch::Scratch;
use std::fs;
const SECRET: &str = "sk-envsecret-6789";

/// A folder with `gateway.toml` holding `settings` and `.env` holding
/// `dot_env`.
fn folder(test: &str, settings: &str, dot_env: &str) -> Scratch {
    let scratch = Scratch::new(&format!("view-env-{test}"));
    fs::write(scratch.join("gateway.toml"), settings).unwrap();
    fs::write(scratch.join(".env"), dot_env).unwrap();
    scratch
}

#[test]
fn s2_3_admin_env_lists_dot_env_and_referenced_names_without_values() {
    let scratch = folder(
        "lists",
        "config-version = 0\n[hf]\ntoken = \"${HF_SECRET}\"\n\
         [[endpoint]]\nid = \"openai\"\napi_key = \"${OPENAI_KEY}\"\n\
         [[endpoint]]\nid = \"other\"\napi_key = \"pre-${OPENAI_KEY}-$${NOT_A_NAME}\"\n",
        "IN_FILE_ONLY=short\nHF_SECRET=\n",
    );
    let environment = |name: &str| match name {
        "OPENAI_KEY" => Some(SECRET.to_owned()),
        _ => None,
    };
    let found = list(&scratch.join("gateway.toml"), &environment).unwrap();
    let names: Vec<&str> = found
        .iter()
        .map(|variable| variable.name.as_str())
        .collect();
    assert_eq!(names, ["IN_FILE_ONLY", "HF_SECRET", "OPENAI_KEY"]);
    assert_eq!(
        found[0],
        Variable {
            name: "IN_FILE_ONLY".to_owned(),
            set: true,
            hint: Some("\u{2022}\u{2022}\u{2022}\u{2022}".to_owned()),
            used_by: Vec::new(),
        }
    );
    // Empty is not set.
    assert!(!found[1].set);
    assert_eq!(found[1].hint, None);
    assert_eq!(found[1].used_by, ["hf.token"]);
    assert!(found[2].set);
    assert_eq!(found[2].hint.as_deref(), Some("sk-\u{2026}6789"));
    assert_eq!(
        found[2].used_by,
        ["endpoint.openai.api_key", "endpoint.other.api_key"]
    );
    let shown = serde_json::to_string(&found).unwrap();
    assert!(!shown.contains(SECRET), "{shown}");
    assert!(!shown.contains("short"), "{shown}");
}

#[test]
fn s2_3_dollar_dollar_and_unclosed_name_nothing() {
    assert_eq!(names("$${A} ${B} $C ${D"), ["B"]);
}

#[test]
fn s2_3_an_unreadable_dot_env_is_an_error() {
    let scratch = folder("unreadable", "config-version = 0\n", "not a line\n");
    let problems = list(&scratch.join("gateway.toml"), &|_| None).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("line 1"), "{problems:?}");
}

#[test]
fn s2_3_an_empty_name_is_skipped() {
    assert_eq!(names("${} ${A} ${}"), ["A"]);
}

#[test]
fn s2_3_a_dot_env_over_1_mib_is_not_read() {
    let big = format!(
        "BIG={}\n",
        "x".repeat(gateway_platform::PathPolicy::READ_CAP)
    );
    let scratch = folder("big-env", "config-version = 0\n", &big);
    let problems = list(&scratch.join("gateway.toml"), &|_| None).unwrap_err();
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("larger than"), "{problems:?}");
    assert!(!problems[0].contains("xxxx"), "{problems:?}");
}

#[test]
fn s2_3_a_settings_file_over_1_mib_names_no_variables() {
    let big = format!(
        "config-version = 0\n[hf]\ntoken = \"${{BIG}}\"\n# {}\n",
        "x".repeat(gateway_platform::PathPolicy::READ_CAP)
    );
    let scratch = folder("big-settings", &big, "");
    assert!(
        list(&scratch.join("gateway.toml"), &|_| None)
            .unwrap()
            .is_empty()
    );
}

#[test]
#[cfg(windows)]
fn s2_18_s2_3_env_on_another_computer_or_a_drive_with_no_device_is_never_read() {
    use gateway_platform::test_support::FakeDrives;
    let fake = FakeDrives::here();
    let no_device = format!(r"{}:\settings\gateway.toml", fake.no_device_letter());
    let _stand_in = fake.install();
    // Judged from the text and the stand-in table: nothing is contacted.
    for settings_file in [no_device.as_str(), r"\\server\share\gateway.toml"] {
        let problems = list(std::path::Path::new(settings_file), &|_| None).unwrap_err();
        assert_eq!(problems.len(), 1, "{settings_file}: {problems:?}");
        assert!(problems[0].contains("cannot be read"), "{problems:?}");
        assert!(super::references_in(std::path::Path::new(settings_file)).is_empty());
    }
}
