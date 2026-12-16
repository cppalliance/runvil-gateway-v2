//! S-15.44: rerank models start in rerank mode.

use super::Inputs;
use crate::scratch::TestModel as LocalModel;
use std::ffi::OsString;
/// The arguments of a load of the entry `lines`, the model being a
/// classifier or not.
fn args(lines: &str, rerank: bool) -> Vec<String> {
    let entry: LocalModel = toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap();
    let inputs = Inputs {
        rerank,
        ..Inputs::default()
    };
    inputs
        .options(&entry.spec())
        .args
        .iter()
        .map(|arg: &OsString| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn s15_44_reranking_comes_after_the_gateway_s_options_and_before_extra_args() {
    let given = args("context = 512\nextra_args = [\"--threads\", \"2\"]\n", true);
    let at = given.iter().position(|arg| arg == "--reranking").unwrap();
    assert_eq!(given[at + 1..], ["--threads", "2"]);
    assert!(given[..at].iter().any(|arg| arg == "-c"), "{given:?}");
    assert_eq!(
        args("", true).last().map(String::as_str),
        Some("--reranking")
    );
}

#[test]
fn s15_44_a_model_that_is_no_classifier_is_not_started_in_rerank_mode() {
    let given = args("", false);
    assert!(
        !given.iter().any(|arg| arg.starts_with("--rerank")),
        "{given:?}"
    );
}

#[test]
fn s15_44_a_hand_written_rerank_option_is_the_only_one() {
    for option in ["--rerank", "--reranking"] {
        let given = args(&format!("extra_args = [\"{option}\"]\n"), true);
        let count = given
            .iter()
            .filter(|arg| arg.starts_with("--rerank"))
            .count();
        assert_eq!(count, 1, "{given:?}");
    }
}
