use super::Forgiven;
use super::Missing;
use super::forgive;
use super::keyed;
use crate::library::Known;
use crate::settings::LocalModel;
use std::path::Path;
use std::path::PathBuf;
const MODELS: &str = "C:/m";

/// A model found on disk, named `name`, with its first file `file`, added
/// by `added_by`, from the Hugging Face model `repo` (`org/repo:QUANT`).
fn found(name: &str, file: Option<&str>, added_by: &'static str, repo: Option<&str>) -> Known {
    Known {
        name: name.to_owned(),
        title: String::new(),
        author: String::new(),
        quant: "GGUF".to_owned(),
        repo: repo.map(str::to_owned),
        source_quant: repo
            .and_then(|repo| repo.rsplit_once(':'))
            .map(|(_, quant)| quant.to_owned()),
        files: file.map(|file| vec![PathBuf::from(file)]),
        size: 0,
        location: None,
        removable: false,
        added_by,
        vision: false,
        ollama: None,
        link_folder: None,
        scan_folder: None,
    }
}

fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        ..LocalModel::default()
    }
}

/// What `given` forgives to among `known`, with `entries`' sources.
fn ask(known: &[Known], entries: &[LocalModel], given: &str) -> Forgiven {
    forgive(&keyed(known, entries, Path::new(MODELS)), given)
}

fn model(name: &str) -> Forgiven {
    Forgiven::Model(name.to_owned())
}

#[test]
fn s9_13_a_model_s_own_name_and_keys_in_any_letter_case() {
    let hand = "C:\\m\\Hand-Q4_K_M.gguf";
    let entries = [
        entry("Chat", "acme/Chat-GGUF:Q4_K_M"),
        entry("Local", "D:/elsewhere/Mine-Q8_0.gguf"),
    ];
    let known = [
        found("Chat", None, "config", Some("acme/Chat-GGUF:Q4_K_M")),
        // Not looked for on disk: its file is its `source`.
        found("Local", None, "config", None),
        found(hand, Some(hand), "models_folder", None),
    ];
    assert_eq!(ask(&known, &entries, " chat "), model("Chat"));
    assert_eq!(ask(&known, &entries, "hand-q4_k_m"), model(hand));
    assert_eq!(ask(&known, &entries, "c:/M/hand-Q4_K_M.GGUF"), model(hand));
    assert_eq!(ask(&known, &entries, "mine-q8_0"), model("Local"));
    assert_eq!(
        ask(&known, &entries, "d:\\elsewhere\\mine-q8_0.gguf"),
        model("Local")
    );
    assert_eq!(ask(&known, &entries, "chat-gguf"), model("Chat"));
    assert_eq!(ask(&known, &entries, "nothing"), Forgiven::Nothing);
    assert_eq!(ask(&known, &entries, ""), Forgiven::Nothing);
    // An entry's file is never a folder's group.
    assert_eq!(ask(&known, &entries, "elsewhere"), Forgiven::Nothing);
}

#[test]
fn s9_13_s9_14_a_repo_s_group_answers_with_its_preferred_member_or_the_quant_asked_for() {
    let q8 = "acme/Qwen3-8B-GGUF:Q8_0";
    let q4 = "acme/Qwen3-8B-GGUF:Q4_K_M";
    let cache = "C:/scan/models--acme--qwen3-8b-gguf/snapshots/abc/Qwen3-8B-Q5_K_M.gguf";
    let known = [
        found(
            q8,
            Some("C:/m/acme/Qwen3-8B-GGUF/Qwen3-8B-Q8_0.gguf"),
            "download",
            Some(q8),
        ),
        found(
            q4,
            Some("C:/hf/x/Qwen3-8B-Q4_K_M.gguf"),
            "hf_cache",
            Some(q4),
        ),
        found(cache, Some(cache), "scan_folder", None),
    ];
    // The whole name first, letter case ignored.
    assert_eq!(ask(&known, &[], "ACME/qwen3-8b-gguf:q8_0"), model(q8));
    for given in [
        "acme/qwen3-8b-gguf",
        "Qwen3-8B-GGUF",
        "acme\\Qwen3-8B-GGUF",
        "qwen3-8b-gguf:latest",
    ] {
        assert_eq!(ask(&known, &[], given), model(q4), "{given}");
    }
    assert_eq!(ask(&known, &[], "qwen3-8b-gguf : q5_k_m "), model(cache));
    assert_eq!(
        ask(&known, &[], " Qwen3-8B-GGUF : Q6_K "),
        Forgiven::QuantMissing(Missing {
            model: "Qwen3-8B-GGUF".to_owned(),
            quant: "Q6_K".to_owned(),
            available: vec!["Q8_0".to_owned(), "Q4_K_M".to_owned(), "Q5_K_M".to_owned()],
        })
    );
    // A part before the last `:` that matches nothing is not found.
    assert_eq!(ask(&known, &[], "other/repo:Q4_K_M"), Forgiven::Nothing);
}

#[test]
fn s9_13_the_quant_missing_message() {
    let missing = Missing {
        model: "acme/X".to_owned(),
        quant: "q6_k".to_owned(),
        available: vec!["Q8_0".to_owned(), "Q4_K_M".to_owned()],
    };
    assert_eq!(
        missing.message(),
        "The model 'acme/X' is downloaded, but the quant 'q6_k' is not. Available quants: Q8_0, Q4_K_M."
    );
}

#[test]
fn s9_13_a_folder_in_the_models_folder_is_a_group() {
    let q4 = "C:/m/Qwen3-8B/Qwen3-8B-Q4_K_M.gguf";
    let q8 = "C:\\m\\Qwen3-8B\\Qwen3-8B-Q8_0.gguf";
    let top = "C:/m/Top-Q4_K_M.gguf";
    let deep = "C:/m/pub/Model/Deep-IQ4_XS.gguf";
    let known = [
        found(q8, Some(q8), "models_folder", None),
        found(q4, Some(q4), "models_folder", None),
        found(top, Some(top), "models_folder", None),
        found(deep, Some(deep), "models_folder", None),
    ];
    for given in ["qwen3-8b", "C:\\M\\Qwen3-8B", "Qwen3-8B:tag"] {
        assert_eq!(ask(&known, &[], given), model(q4), "{given}");
    }
    assert_eq!(ask(&known, &[], "qwen3-8b:q8_0"), model(q8));
    assert_eq!(
        ask(&known, &[], "Qwen3-8B:Q6_K"),
        Forgiven::QuantMissing(Missing {
            model: "Qwen3-8B".to_owned(),
            quant: "Q6_K".to_owned(),
            available: vec!["Q8_0".to_owned(), "Q4_K_M".to_owned()],
        })
    );
    // A file directly in the models folder has no folder group.
    assert_eq!(ask(&known, &[], "m"), Forgiven::Nothing);
    // `<parent>/<folder>` when the parent is not the models folder.
    assert_eq!(ask(&known, &[], "pub/model"), model(deep));
    assert_eq!(ask(&known, &[], "model"), model(deep));
    assert_eq!(ask(&known, &[], "m/pub"), Forgiven::Nothing);
}

#[test]
fn s9_13_the_first_in_the_library_s_order_wins() {
    let one = "C:/a/Same-Q4_K_M.gguf";
    let two = "D:/b/Same-Q4_K_M.gguf";
    let known = [
        found(one, Some(one), "lm_studio", None),
        found(two, Some(two), "lm_studio", None),
    ];
    assert_eq!(ask(&known, &[], "same-q4_k_m"), model(one));
    // A model whose name equals the text comes before any key.
    let named = [
        found(one, Some(one), "lm_studio", None),
        found("same-q4_k_m", None, "config", None),
    ];
    assert_eq!(ask(&named, &[], "SAME-Q4_K_M"), model("same-q4_k_m"));
}
