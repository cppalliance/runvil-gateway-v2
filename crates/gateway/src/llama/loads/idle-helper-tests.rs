use super::DEFAULT_NAME;
use super::Names;
use super::auto_layers;
use crate::system::cards::Card;
fn card(free_mib: u64, vendor: &'static str) -> Card {
    Card {
        index: 0,
        device: "Vulkan0".to_owned(),
        vendor,
        backend: "vulkan",
        name: "a card".to_owned(),
        total_bytes: 64 << 30,
        free_bytes: free_mib << 20,
        integrated: None,
    }
}

#[test]
fn s15_36_the_built_in_default_is_the_f16_build_of_the_small_bge_model() {
    for left_out in [None, Some(""), Some("  ")] {
        let names = Names::of(left_out);
        assert_eq!(names.name, DEFAULT_NAME);
        assert_eq!(names.name, "unsloth/bge-small-en-v1.5");
        assert_eq!(names.gguf_repo, "unsloth/bge-small-en-v1.5-GGUF");
        assert_eq!(names.download(), "unsloth/bge-small-en-v1.5-GGUF:F16");
        assert!(!names.custom());
    }
    // Writing the default's name, in any letter case, is the default.
    assert!(!Names::of(Some(" Unsloth/BGE-small-en-v1.5 ")).custom());
}

#[test]
fn s15_36_the_gguf_repo_is_the_name_s_own_when_it_holds_gguf_as_a_word() {
    let own = |text: &str| Names::of(Some(text)).gguf_repo;
    assert_eq!(own("org/embed-GGUF"), "org/embed-GGUF");
    assert_eq!(own("org/embed-gguf"), "org/embed-gguf");
    assert_eq!(own("org/embed.GGUF.v2"), "org/embed.GGUF.v2");
    assert_eq!(own("org/embed"), "org/embed-GGUF");
    // `gguf` inside a longer word is not the word.
    assert_eq!(own("org/mygguf"), "org/mygguf-GGUF");
    assert_eq!(own("org/embed-GGUF:Q8_0"), "org/embed-GGUF");
    assert_eq!(own("org/embed:Q8_0"), "org/embed-GGUF");
}

#[test]
fn s15_36_what_is_downloaded_is_the_gguf_repo_and_the_quant_defaulting_to_f16() {
    assert_eq!(
        Names::of(Some("org/embed")).download(),
        "org/embed-GGUF:F16"
    );
    assert_eq!(
        Names::of(Some("org/embed:Q8_0")).download(),
        "org/embed-GGUF:Q8_0"
    );
    assert_eq!(
        Names::of(Some("org/embed-GGUF:Q4_K_M")).download(),
        "org/embed-GGUF:Q4_K_M"
    );
    let custom = Names::of(Some("org/embed:Q8_0"));
    assert!(custom.custom());
    assert_eq!(custom.name, "org/embed:Q8_0");
}

#[test]
fn s15_32_a_request_may_name_the_embedding_model_in_three_forms_in_any_letter_case() {
    let names = Names::of(None);
    for form in [
        "unsloth/bge-small-en-v1.5",
        "UNSLOTH/BGE-small-en-v1.5",
        "unsloth/bge-small-en-v1.5-GGUF",
        "unsloth/BGE-small-en-v1.5-gguf",
        "unsloth/bge-small-en-v1.5-GGUF:F16",
        "unsloth/bge-small-en-v1.5-gguf:f16",
    ] {
        assert!(names.is_form(form), "{form}");
    }
    for other in [
        "unsloth/bge-small-en-v1.5-GGUF:Q8_0",
        "unsloth/bge-small-en-v1.5:F16",
        "bge-small-en-v1.5",
        "",
    ] {
        assert!(!names.is_form(other), "{other}");
    }
}

#[test]
fn s15_37_auto_puts_every_layer_on_a_card_with_a_gibibyte_free_or_an_apple_chip() {
    assert_eq!(auto_layers(&[]), 0);
    assert_eq!(auto_layers(&[card(1023, "nvidia")]), 0);
    assert_eq!(auto_layers(&[card(1024, "nvidia")]), -1);
    assert_eq!(auto_layers(&[card(10, "nvidia"), card(2048, "amd")]), -1);
    // An Apple chip counts whatever it reports free.
    assert_eq!(auto_layers(&[card(0, "apple")]), -1);
}
