use super::{Place, What, is_path_or_link, progress_text};
use gateway_hf::Advice;

#[test]
fn s18_35_the_progress_text_names_the_model_and_its_whole_percent() {
    let name = "Qwen/Qwen3-4B-GGUF:Q4_K_M";
    assert_eq!(progress_text(name, 0, None), format!("Downloading {name}"));
    assert_eq!(
        progress_text(name, 0, Some(0)),
        format!("Downloading {name}")
    );
    assert_eq!(
        progress_text(name, 0, Some(3)),
        format!("Downloading {name} 0%")
    );
    assert_eq!(
        progress_text(name, 2, Some(3)),
        format!("Downloading {name} 66%")
    );
    assert_eq!(
        progress_text(name, 999, Some(1000)),
        format!("Downloading {name} 99%")
    );
    assert_eq!(
        progress_text(name, 3, Some(3)),
        format!("Downloading {name}")
    );
}

#[test]
fn s18_35_a_pinned_link_shows_its_file_name() {
    assert_eq!(
        What::Link {
            link: "https://h.example/a/Small.gguf",
            pin: "00",
        }
        .shown("my-model"),
        "Small.gguf"
    );
    assert_eq!(What::Hub("org/repo:Q4_K_M").shown("my-model"), "my-model");
}

#[test]
fn s18_2_only_hugging_face_sources_are_downloaded() {
    assert!(!is_path_or_link("Qwen/Qwen3-4B-GGUF:Q4_K_M"));
    for source in [
        "https://example.com/x.gguf",
        "C:\\models\\x.gguf",
        "D:/x",
        "/models/x",
        "\\\\server\\x",
        "models/x.GGUF",
    ] {
        assert!(is_path_or_link(source), "{source}");
    }
}

#[test]
fn s3_15_a_place_never_shows_its_token() {
    let place = Place {
        models_dir: std::path::Path::new("models"),
        hf_base_url: "http://127.0.0.1:9",
        token: Some("hf_place_secret"),
        advice: Advice::Header,
    };
    let shown = format!("{place:?}");
    assert!(!shown.contains("hf_place_secret"), "{shown}");
    assert!(shown.contains("<hidden>"), "{shown}");
}
