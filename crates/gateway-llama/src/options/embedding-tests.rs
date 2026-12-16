//! S-15.33: embedding models start in embedding mode.

use super::Inputs;
use crate::scratch::TestModel as LocalModel;
use std::ffi::OsString;
/// The entry written `lines` after its name and source.
fn entry(lines: &str) -> LocalModel {
    toml::from_str(&format!(
        "name = \"m\"\nsource = \"C:/models/m.gguf\"\n{lines}"
    ))
    .unwrap()
}

/// The arguments of a load of the entry `lines`, the model being an
/// embedding model or not.
fn args(lines: &str, embedding: bool) -> Vec<String> {
    let inputs = Inputs {
        embedding,
        ..Inputs::default()
    };
    let options = inputs.options(&entry(lines).spec());
    options
        .args
        .iter()
        .map(|arg: &OsString| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn s15_33_embeddings_come_after_the_gateway_s_options_and_before_extra_args() {
    let given = args("context = 512\nextra_args = [\"--threads\", \"2\"]\n", true);
    let at = given.iter().position(|arg| arg == "--embeddings").unwrap();
    assert_eq!(given[at + 1..], ["--threads", "2"]);
    assert!(given[..at].iter().any(|arg| arg == "-c"), "{given:?}");
    let alone = args("", true);
    assert_eq!(alone.last().map(String::as_str), Some("--embeddings"));
}

#[test]
fn s15_33_a_chat_model_is_not_started_in_embedding_mode() {
    assert!(!args("", false).iter().any(|arg| arg == "--embeddings"));
}

#[test]
fn s15_33_a_hand_written_embedding_option_is_the_only_one() {
    for option in ["--embedding", "--embeddings"] {
        let lines = format!("extra_args = [\"{option}\"]\n");
        let given = args(&lines, true);
        let count = given
            .iter()
            .filter(|arg| arg.starts_with("--embedding"))
            .count();
        assert_eq!(count, 1, "{given:?}");
    }
}

/// The arguments of a helper load with `layers`.
fn helper_args(lines: &str, layers: i64) -> Vec<String> {
    let inputs = Inputs {
        embedding: true,
        helper_layers: Some(layers),
        ..Inputs::default()
    };
    inputs
        .options(&entry(lines).spec())
        .args
        .iter()
        .map(|arg: &OsString| arg.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn s15_37_the_helper_runs_with_fixed_layers_and_fit_off_after_embeddings_before_extra_args() {
    for layers in [-1, 0] {
        let given = helper_args("extra_args = [\"--threads\", \"2\"]\n", layers);
        let at = given.iter().position(|arg| arg == "--embeddings").unwrap();
        assert_eq!(
            given[at..],
            [
                "--embeddings",
                "--n-gpu-layers",
                &layers.to_string(),
                "--fit",
                "off",
                "--threads",
                "2"
            ],
            "{given:?}"
        );
    }
    // The layer options the settings gave are replaced, not repeated.
    let given = helper_args("", 0);
    assert_eq!(
        given.iter().filter(|arg| *arg == "--fit").count(),
        1,
        "{given:?}"
    );
    assert_eq!(
        given.iter().filter(|arg| *arg == "--n-gpu-layers").count(),
        1
    );
    // A model that is no helper gets none of it.
    assert!(!args("", true).iter().any(|arg| arg == "--n-gpu-layers"));
}
