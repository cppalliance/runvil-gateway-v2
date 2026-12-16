use super::Library;
use super::gguf::tests::qwen3;
use crate::AliasEntry as Alias;
use crate::ConfiguredModel as LocalModel;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use std::fs;
use std::sync::Arc;
fn entry(name: &str, source: &std::path::Path) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_string_lossy().into_owned(),
        ..LocalModel::default()
    }
}

#[tokio::test]
async fn s9_19_s9_11_a_model_s_built_in_template_by_exact_name_alias_or_public_name() {
    let scratch = Scratch::new("library-template");
    let models_dir = scratch.join("models");
    fs::create_dir_all(&models_dir).unwrap();
    let with = scratch.join("with.gguf");
    fs::write(&with, qwen3().bytes()).unwrap();
    let plain = scratch.join("plain.gguf");
    fs::write(&plain, b"not GGUF").unwrap();
    let by_hand = models_dir.join("Hand-Q4_K_M.gguf");
    fs::write(&by_hand, qwen3().bytes()).unwrap();
    let entries = vec![
        entry("chat", &with),
        entry("plain", &plain),
        entry("gone", &scratch.join("missing.gguf")),
    ];
    let library =
        Arc::new(Library::new(models_dir.clone(), entries, Models::new(Vec::new(), 0)).unwrap());
    library.set_aliases(vec![Alias {
        name: "talk".to_owned(),
        model: "chat".to_owned(),
    }]);
    let template = |given: &str| {
        let library = Arc::clone(&library);
        let given = given.to_owned();
        async move { library.chat_template(&given).await.unwrap() }
    };
    let expected = Some("{{ messages }}".to_owned());
    assert_eq!(template("chat").await, expected);
    assert_eq!(template(" TALK ").await, expected);
    assert_eq!(template("Hand-Q4_K_M").await, expected);
    // No template, no file on disk, no such local model, no forgiving name.
    for given in ["plain", "gone", "nothing", "CHAT", "hand-q4_k_m"] {
        assert_eq!(template(given).await, None, "{given}");
    }
}
