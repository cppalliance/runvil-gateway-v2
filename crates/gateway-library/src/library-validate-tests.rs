use super::Checked;
use super::Facts;
use super::gguf::tests::qwen3;
use super::target::Source;
use super::target::Target;
use crate::ConfiguredModel as LocalModel;
use crate::scratch::FakeModels as Models;
use crate::scratch::Scratch;
use std::path::PathBuf;
use std::sync::Arc;
type Library = super::Library<Models>;
/// A library over an empty scratch folder, and a target for `file`.
fn setup(scratch: &Scratch, file: Option<PathBuf>) -> (Arc<Library>, Target) {
    let library = Library::new(
        scratch.join("models"),
        Vec::new(),
        Models::new(Vec::new(), 0),
    )
    .unwrap();
    let target = Target {
        name: "m".to_owned(),
        model: LocalModel::default(),
        from_config: true,
        source: Source::File,
        file,
        projector: None,
        own_limit: None,
        quant: None,
    };
    (Arc::new(library), target)
}

fn facts(checked: Checked) -> Facts {
    match checked {
        Checked::Facts(facts) => *facts,
        other => panic!("not facts: {other:?}"),
    }
}

#[tokio::test]
async fn s9_20_s9_21_the_file_is_checked_as_the_errors_order_them() {
    let scratch = Scratch::new("validate-facts");
    // A directory cannot be read.
    let dir = scratch.join("dir.gguf");
    std::fs::create_dir_all(&dir).unwrap();
    let (library, target) = setup(&scratch, Some(dir));
    assert_eq!(
        library.validate_facts(&target, false).await,
        Checked::Unreadable
    );
    // A file that is not GGUF.
    let junk = scratch.join("junk.gguf");
    std::fs::write(&junk, b"not gguf at all").unwrap();
    let (library, target) = setup(&scratch, Some(junk));
    assert_eq!(
        library.validate_facts(&target, false).await,
        Checked::NotGguf
    );
    // No file on the computer: valid, nothing from a header.
    let (library, target) = setup(&scratch, None);
    let none = facts(library.validate_facts(&target, true).await);
    assert!(!none.downloaded);
    assert_eq!(
        (
            none.native_context,
            none.layer_count,
            none.expert_layer_count
        ),
        (None, None, None)
    );
}

#[tokio::test]
async fn s9_21_expert_layers_are_the_blocks_less_the_leading_dense_ones_only_with_experts() {
    let scratch = Scratch::new("validate-experts");
    let file = scratch.join("m.gguf");
    let write = |builder: super::gguf::tests::Builder| {
        std::fs::write(&file, builder.bytes()).unwrap();
    };
    let (library, target) = setup(&scratch, Some(file.clone()));
    write(
        qwen3()
            .u32("qwen3.block_count", 10)
            .u32("qwen3.leading_dense_block_count", 3),
    );
    let dense = facts(library.validate_facts(&target, false).await);
    assert_eq!(
        (dense.layer_count, dense.expert_layer_count),
        (Some(10), Some(0))
    );
    // The header is remembered by size and time: a file of another size.
    write(
        qwen3()
            .u32("qwen3.block_count", 10)
            .u32("qwen3.leading_dense_block_count", 3)
            .u32("qwen3.expert_count", 8),
    );
    let moe = facts(library.validate_facts(&target, true).await);
    assert_eq!(moe.expert_layer_count, Some(7));
    assert_eq!(moe.chat_template.as_deref(), Some("{{ messages }}"));
    // The template only when asked for.
    let plain = facts(library.validate_facts(&target, false).await);
    assert_eq!(plain.chat_template, None);
}

#[tokio::test]
async fn s9_20_r7_an_open_that_never_returns_is_unreadable_within_the_limit() {
    let (release, wait) = std::sync::mpsc::channel::<()>();
    // The opener stays blocked until the sender is dropped.
    let stuck = super::opened(std::time::Duration::from_millis(20), move || {
        let _ = wait.recv();
        true
    })
    .await;
    assert!(!stuck);
    drop(release);
    assert!(super::opened(std::time::Duration::from_secs(60), || true).await);
    assert!(!super::opened(std::time::Duration::from_secs(60), || false).await);
}
