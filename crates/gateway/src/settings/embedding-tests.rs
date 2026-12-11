//! S-15.39 step 1: the shape of `[local] embedding_model`, a problem of
//! S-2.4 (at start-up for a hand-written value too).

use super::SettingsError;
use super::parse_with;
use super::unsaved_key;
use std::path::Path;
/// The problems of a file with `[local]` holding `lines`.
fn problems(lines: &str) -> Vec<String> {
    let text = format!("config-version = 0\n[server]\napi_key = \"k\"\n[local]\n{lines}");
    let var = |_: &str| None;
    match parse_with(
        Path::new("s.toml"),
        &text,
        &var,
        Vec::new(),
        &mut unsaved_key,
    ) {
        Err(SettingsError::Invalid { problems, .. }) => problems.messages(),
        Ok(_) => Vec::new(),
        Err(other) => panic!("unexpected {other:?}"),
    }
}

const LENGTH: &str = "local.embedding_model must be a Hugging Face repo id of 1 to 512 characters";
const SHAPE: &str = "local.embedding_model: the Gateway runs embedding models as GGUF files in the model server; give org/repo or org/repo:QUANT";

#[test]
fn s15_39_a_name_that_fails_the_shape_checks_is_a_problem() {
    let long = format!("{}/b", "a".repeat(512));
    for (value, message) in [
        ("\"\"", LENGTH),
        ("\"   \"", LENGTH),
        (r#""a\u0001b/c""#, LENGTH),
        (long.as_str(), LENGTH),
        ("\"justaname\"", SHAPE),
        ("\"a/b/c\"", SHAPE),
        ("\"org/repo:\"", SHAPE),
    ] {
        let value = if value.starts_with('"') {
            value.to_owned()
        } else {
            format!("\"{value}\"")
        };
        assert_eq!(
            problems(&format!("embedding_model = {value}\n")),
            [message],
            "{value}"
        );
    }
}

#[test]
fn s15_39_good_names_and_the_default_are_accepted() {
    for value in [
        "\" org/repo \"",
        "\"org/repo:Q8_0\"",
        "\"unsloth/bge-small-en-v1.5\"",
        "\"org/Embed-GGUF\"",
    ] {
        assert!(
            problems(&format!("embedding_model = {value}\n")).is_empty(),
            "{value}"
        );
    }
    assert!(problems("").is_empty());
}
