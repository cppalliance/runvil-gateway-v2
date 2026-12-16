use super::embedding;
use super::file_type_name;
use super::gguf::Header;
use super::native_context;
fn header(architecture: &str) -> Header {
    Header {
        architecture: Some(architecture.to_owned()),
        cls_tensor: Some(false),
        ..Header::default()
    }
}

#[test]
fn s9_16_file_types_follow_llama_cpps_table() {
    assert_eq!(file_type_name(15), Some("Q4_K_M"));
    assert_eq!(file_type_name(0), Some("F32"));
    assert_eq!(file_type_name(38), Some("MXFP4_MOE"));
    assert_eq!(file_type_name(4), None, "a number the table leaves out");
    assert_eq!(file_type_name(u64::MAX), None);
}

#[test]
fn s9_16_native_context_is_the_headers_length_above_zero() {
    let mut known = header("qwen3");
    known.context_length = Some(40_960);
    assert_eq!(native_context(Some(&known)), Some(40_960));
    known.context_length = Some(0);
    assert_eq!(native_context(Some(&known)), None);
    assert_eq!(native_context(None), None);
}

#[test]
fn s9_16_the_pooling_type_decides_first() {
    for (pooling, expected) in [(0, false), (1, true), (2, true), (3, true), (4, false)] {
        let mut read = header("qwen3");
        read.pooling_type = Some(pooling);
        assert_eq!(
            embedding(Some(&read), &["org/reranker-embedding"]),
            expected,
            "{pooling}"
        );
    }
}

#[test]
fn s9_16_reranker_words_and_bert_are_not_embedding_models() {
    assert!(!embedding(
        None,
        &["BAAI/bge-reranker-v2", "bge-reranker.gguf"]
    ));
    assert!(!embedding(Some(&header("bert")), &["org/bge-small"]));
}

#[test]
fn s9_16_embedding_architectures_count_only_without_a_cls_tensor() {
    assert!(embedding(Some(&header("nomic-bert")), &["org/x"]));
    let mut with_cls = header("nomic-bert");
    with_cls.cls_tensor = Some(true);
    assert!(!embedding(Some(&with_cls), &["org/nomic-embed-text"]));
    let mut unread = header("nomic-bert");
    unread.cls_tensor = None;
    assert!(!embedding(Some(&unread), &["org/x"]));
}

#[test]
fn s9_16_otherwise_the_names_decide() {
    assert!(embedding(
        Some(&header("qwen3")),
        &["Qwen/Qwen3-Embedding-0.6B-GGUF"]
    ));
    assert!(!embedding(Some(&header("qwen3")), &["Qwen/Qwen3-4B-GGUF"]));
    let mut named = header("llama");
    named.names = vec!["Org/All-MiniLM-L6".to_owned()];
    assert!(embedding(Some(&named), &[]));
    assert!(embedding(None, &["C:/models/e5-large.gguf"]));
    assert!(
        !embedding(None, &["C:/e5-models/chat.gguf"]),
        "only the last part counts"
    );
}

/// A model file in its own scratch folder holding `bytes`.
fn file_with(scratch: &crate::scratch::Scratch, name: &str, bytes: &[u8]) -> std::path::PathBuf {
    let file = scratch.join(name);
    std::fs::write(&file, bytes).unwrap();
    file
}

#[test]
fn s9_16_s9_2_a_load_reads_embedding_quant_and_native_context_from_the_file() {
    use super::gguf::tests::{Builder, qwen3};
    use crate::ConfiguredModel as LocalModel;
    let scratch = crate::scratch::Scratch::new("facts-at-load");
    // A chat model: the header's file type names the quant.
    let chat = file_with(&scratch, "Chat.gguf", &qwen3().bytes());
    let model = LocalModel {
        name: "chat".to_owned(),
        source: chat.to_string_lossy().into_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &chat, None);
    assert!(!facts.embedding);
    assert_eq!(facts.quant.as_deref(), Some("Q4_K_M"));
    assert_eq!(facts.native_context, Some(40_960));
    // Pooling type 1: an embedding model by its file.
    let vectors = Builder::new()
        .string("general.architecture", "qwen3")
        .u32("general.file_type", 1)
        .u32("qwen3.pooling_type", 1)
        .u32("qwen3.context_length", 2048)
        .bytes();
    let vectors = file_with(&scratch, "Vectors.gguf", &vectors);
    let model = LocalModel {
        name: "vectors".to_owned(),
        source: vectors.to_string_lossy().into_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &vectors, None);
    assert!(facts.embedding);
    assert_eq!(facts.quant.as_deref(), Some("F16"));
    assert_eq!(facts.native_context, Some(2048));
}

#[test]
fn s9_16_a_hugging_face_source_names_the_quant_and_its_repo_counts_as_a_name() {
    use crate::ConfiguredModel as LocalModel;
    let scratch = crate::scratch::Scratch::new("facts-at-load-hub");
    // An unreadable header: only the names decide, and the source's quant
    // is taken.
    let file = file_with(&scratch, "model.gguf", b"not a header");
    let model = LocalModel {
        name: "mine".to_owned(),
        source: "acme/nomic-embed-text-GGUF:Q8_0".to_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &file, None);
    assert!(facts.embedding, "the repo's name holds an embedding word");
    assert_eq!(facts.quant.as_deref(), Some("Q8_0"));
    assert_eq!(facts.native_context, None);
    // The file's own name counts too; nothing known stays unknown.
    let file = file_with(&scratch, "bge-small.gguf", b"not a header");
    let model = LocalModel {
        name: "small".to_owned(),
        source: file.to_string_lossy().into_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &file, None);
    assert!(facts.embedding);
    assert_eq!(facts.quant, None);
}

#[test]
fn s9_16_a_found_model_s_name_quant_comes_before_the_header() {
    use super::gguf::tests::qwen3;
    use crate::ConfiguredModel as LocalModel;
    let scratch = crate::scratch::Scratch::new("facts-at-load-named");
    let file = file_with(&scratch, "X-UD-Q4_K_XL.gguf", &qwen3().bytes());
    // A download's entry has its file as `source`; its name's quant wins
    // over the header's file type (Q4_K_M).
    let model = LocalModel {
        name: "acme/X-GGUF:UD-Q4_K_XL".to_owned(),
        source: file.to_string_lossy().into_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &file, Some("UD-Q4_K_XL"));
    assert_eq!(facts.quant.as_deref(), Some("UD-Q4_K_XL"));
    // A `source` org/repo:QUANT still comes first.
    let model = LocalModel {
        name: "mine".to_owned(),
        source: "acme/X-GGUF:Q8_0".to_owned(),
        ..LocalModel::default()
    };
    let facts = super::at_load(&model.source, &file, Some("UD-Q4_K_XL"));
    assert_eq!(facts.quant.as_deref(), Some("Q8_0"));
}
