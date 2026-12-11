use super::Named;
use super::Source;
use super::Target;
use crate::library::Library;
use crate::library::found::tests::download;
use crate::library::gguf::tests::Builder;
use crate::library::gguf::tests::qwen3;
use crate::llama::models::Models;
use crate::llama::scratch::Scratch;
use crate::settings::LocalModel;
use crate::settings::Written;
use std::path::Path;
use std::sync::Arc;
fn entry(name: &str, source: &str) -> LocalModel {
    LocalModel {
        name: name.to_owned(),
        source: source.to_owned(),
        context: Some(4096),
        ..LocalModel::default()
    }
}

fn library(models_dir: &Path, entries: Vec<LocalModel>) -> Arc<Library> {
    let names: Vec<String> = entries.iter().map(|model| model.name.clone()).collect();
    let models = Models::new(names, 0);
    Arc::new(Library::new(models_dir.to_path_buf(), entries, models).unwrap())
}

async fn target(library: &Arc<Library>, given: Option<&str>) -> Option<Target> {
    match Arc::clone(library).target(given).await.unwrap() {
        Named::Model(target) => Some(*target),
        Named::NotFound | Named::NotOne | Named::QuantMissing(_) => None,
    }
}

#[tokio::test]
async fn s9_13_s10_5_s10_8_s10_22_the_load_routes_take_forgiving_names_and_model_details_do_not() {
    let scratch = Scratch::new("target-forgiving");
    let models_dir = scratch.join("models");
    for quant in ["Q8_0", "Q4_K_M"] {
        let file = format!("X-{quant}.gguf");
        download(
            &models_dir,
            ("acme", "X-GGUF", quant),
            &[(&file, b"GGUF")],
            None,
            true,
        );
    }
    let library = library(&models_dir, Vec::new());
    for given in [
        "acme/x-gguf",
        "X-GGUF",
        "x-gguf:latest",
        " X-GGUF : q4_k_m ",
    ] {
        let found = target(&library, Some(given)).await.unwrap();
        assert_eq!(found.name, "acme/X-GGUF:Q4_K_M", "{given}");
    }
    let found = target(&library, Some("X-GGUF:q8_0")).await.unwrap();
    assert_eq!(found.name, "acme/X-GGUF:Q8_0");
    match Arc::clone(&library)
        .target(Some("x-gguf:Q6_K"))
        .await
        .unwrap()
    {
        Named::QuantMissing(missing) => assert_eq!(
            missing.message(),
            "The model 'x-gguf' is downloaded, but the quant 'Q6_K' is not. Available quants: Q4_K_M, Q8_0."
        ),
        other => panic!("{other:?}"),
    }
    assert!(target(&library, Some("y-gguf:Q6_K")).await.is_none());
    // Model details take no forgiving names (S-9.11).
    assert!(
        Arc::clone(&library)
            .details("x-gguf".to_owned())
            .await
            .unwrap()
            .is_none()
    );
}

#[tokio::test]
async fn s11_4_s10_5_a_download_loads_with_32768_tokens_or_its_own_smaller_maximum_at_8_bits() {
    let scratch = Scratch::new("target-download");
    let models_dir = scratch.join("models");
    let big = qwen3().bytes();
    let small = Builder::new()
        .string("general.architecture", "qwen3")
        .u32("qwen3.context_length", 8192)
        .bytes();
    download(
        &models_dir,
        ("acme", "Big-GGUF", "Q4_K_M"),
        &[("Big-Q4_K_M.gguf", &big)],
        Some(("mmproj-f16.gguf", b"eyes")),
        true,
    );
    download(
        &models_dir,
        ("acme", "Small-GGUF", "Q8_0"),
        &[("Small-Q8_0.gguf", &small)],
        None,
        true,
    );
    let library = library(&models_dir, Vec::new());
    let eight_bits = Some(Written::Text("q8_0".to_owned()));

    let big = target(&library, Some("acme/Big-GGUF:Q4_K_M"))
        .await
        .unwrap();
    assert_eq!(big.model.context, Some(32_768));
    assert_eq!(big.model.cache_type_k, eight_bits);
    assert_eq!(big.model.cache_type_v, eight_bits);
    assert_eq!(big.model.name, "acme/Big-GGUF:Q4_K_M");
    assert_eq!(big.source, Source::File);
    let repo = models_dir.join("acme").join("Big-GGUF");
    assert_eq!(big.file, Some(repo.join("Big-Q4_K_M.gguf")));
    assert_eq!(big.projector, Some(repo.join("mmproj-f16.gguf")));

    let small = target(&library, Some("acme/Small-GGUF:Q8_0"))
        .await
        .unwrap();
    assert_eq!(small.model.context, Some(8192));
    assert_eq!(small.projector, None);
    // Below 32,768: the note of S-11.4 (D-122) goes with the load.
    assert_eq!(small.own_limit, Some(8192));
    assert_eq!(big.own_limit, None);
    assert!(
        target(&library, Some("acme/None-GGUF:Q8_0"))
            .await
            .is_none()
    );
    assert!(matches!(
        Arc::clone(&library).target(None).await.unwrap(),
        Named::NotOne
    ));
}

/// A model found on disk whose header cannot be read loads with 32,768
/// tokens, as S-11.4 reads, not the model server's own size, and with no
/// note (the owner's answer, OVERNIGHT-DECISIONS.md 162).
#[tokio::test]
async fn s11_4_a_found_model_whose_header_cannot_be_read_loads_with_32768_tokens() {
    let scratch = Scratch::new("target-unreadable");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("acme", "Junk-GGUF", "Q8_0"),
        &[("Junk-Q8_0.gguf", b"not a header")],
        None,
        true,
    );
    let zero = Builder::new()
        .string("general.architecture", "qwen3")
        .u32("qwen3.context_length", 0)
        .bytes();
    download(
        &models_dir,
        ("acme", "Zero-GGUF", "Q8_0"),
        &[("Zero-Q8_0.gguf", &zero)],
        None,
        true,
    );
    let library = library(&models_dir, Vec::new());
    let eight_bits = Some(Written::Text("q8_0".to_owned()));
    for name in ["acme/Junk-GGUF:Q8_0", "acme/Zero-GGUF:Q8_0"] {
        let found = target(&library, Some(name)).await.unwrap();
        assert_eq!(found.model.context, Some(32_768), "{name}");
        assert_eq!(found.model.cache_type_k, eight_bits, "{name}");
        assert_eq!(found.model.cache_type_v, eight_bits, "{name}");
        assert_eq!(found.own_limit, None, "{name}: no note");
    }
}

#[tokio::test]
async fn s3_11_s9_10_s9_11_a_load_route_finds_a_model_by_name_code_or_public_name() {
    let scratch = Scratch::new("target-names");
    let models_dir = scratch.join("models");
    let file = scratch.join("Plain-Q4.gguf");
    std::fs::write(&file, b"GGUF").unwrap();
    let located = file.to_string_lossy().into_owned();
    let library = library(
        &models_dir,
        vec![
            entry(&located, &located),
            entry("hub", "Qwen/Qwen3-4B-GGUF:Q4_K_M"),
        ],
    );
    let code = library.shown(&located, false);
    assert!(code.starts_with("loc:"), "{code}");
    assert_eq!(library.shown(&located, true), located);
    assert_eq!(library.shown("hub", false), "hub");

    for given in [located.as_str(), code.as_str(), "Plain-Q4"] {
        let found = target(&library, Some(given)).await.unwrap();
        assert_eq!(found.name, located, "{given}");
        assert_eq!(found.source, Source::File);
        assert_eq!(found.file, Some(file.clone()));
        assert_eq!(found.model.context, Some(4096), "its entry, as written");
        assert_eq!(found.own_limit, None, "a settings entry gets no note");
    }
    let hub = target(&library, Some("hub")).await.unwrap();
    assert_eq!(
        hub.source,
        Source::Hub("Qwen/Qwen3-4B-GGUF:Q4_K_M".to_owned())
    );
    assert_eq!(hub.file, None, "not downloaded");
    assert!(target(&library, Some("loc:0000")).await.is_none());

    let one = library_with_one(&models_dir);
    assert_eq!(target(&one, None).await.unwrap().name, "only");
}

fn library_with_one(models_dir: &Path) -> Arc<Library> {
    library(
        models_dir,
        vec![entry("only", "https://example.com/m.gguf")],
    )
}

#[tokio::test]
async fn s19_4_a_cache_model_loads_from_the_cache_s_files_with_its_projector() {
    use crate::library::disk::hf_cache::tests::snapshot;
    let scratch = Scratch::new("target-cache");
    let models_dir = scratch.join("models");
    let cache = scratch.join("hub");
    let place = snapshot(
        &cache,
        "models--acme--Eyes-GGUF",
        "1",
        &[
            ("Eyes-Q8_0.gguf", &qwen3().bytes()),
            ("mmproj-Eyes-f16.gguf", b"eyes"),
        ],
    );
    let hand_put = models_dir.join("Loose.gguf");
    std::fs::create_dir_all(&models_dir).unwrap();
    std::fs::write(&hand_put, b"not a header").unwrap();
    let models = Models::new(Vec::new(), 0);
    let library = Arc::new(
        Library::new(models_dir.clone(), Vec::new(), models)
            .unwrap()
            .with_hf_cache(cache, &|_| None),
    );
    let eight_bits = Some(Written::Text("q8_0".to_owned()));
    let found = target(&library, Some("acme/Eyes-GGUF:Q8_0")).await.unwrap();
    assert_eq!(found.source, Source::File, "never fetched");
    let file = place.join("Eyes-Q8_0.gguf");
    assert_eq!(found.file, Some(file.clone()), "where it was found");
    assert_eq!(found.projector, Some(place.join("mmproj-Eyes-f16.gguf")));
    // Loaded as a `[[local_model]]` whose `source` is its file (S-19.4).
    assert_eq!(found.model.source, file.to_string_lossy());
    assert_eq!(found.model.context, Some(32_768));
    assert_eq!(found.model.cache_type_k, eight_bits);
    assert_eq!(found.model.cache_type_v, eight_bits);
    // A file put into the models folder by hand, by its path or public name.
    let located = hand_put.to_string_lossy().into_owned();
    for given in [located.as_str(), "Loose"] {
        let loose = target(&library, Some(given)).await.unwrap();
        assert_eq!(loose.name, located);
        assert_eq!(loose.file, Some(hand_put.clone()));
        assert_eq!(loose.model.source, located);
        assert_eq!(loose.projector, None);
    }
}

#[tokio::test]
async fn s9_2_a_model_found_on_disk_takes_the_defaults() {
    use crate::llama::models::{Fields, ModelKind};
    let scratch = Scratch::new("target-defaults");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("acme", "Plain-GGUF", "Q8_0"),
        &[("Plain-Q8_0.gguf", &qwen3().bytes())],
        None,
        true,
    );
    let library = library(&models_dir, Vec::new());
    let found = target(&library, Some("acme/Plain-GGUF:Q8_0"))
        .await
        .unwrap();
    // No entry: `chat`, an empty description, nothing else set (D-83).
    let defaults = Fields {
        kind: ModelKind::Chat,
        description: String::new(),
        parallel_tool_calls: None,
        max_output: None,
        default_temperature: None,
    };
    assert_eq!(Fields::of(&found.model, false), defaults);
    // Listed as asking for several tool calls (S-9.2, D-141).
    assert!(defaults.parallel_tool_calls());
}

#[tokio::test]
async fn s19_4_s19_12_an_ollama_tag_loads_through_its_links() {
    use crate::library::disk::ollama::tests::pulled;
    use crate::library::disk::others::OtherApps;
    let scratch = Scratch::new("target-ollama");
    let ollama = scratch.join("ollama");
    let blob = pulled(
        &ollama,
        "registry.ollama.ai/library/tiny/latest",
        &qwen3().bytes(),
    );
    let apps = OtherApps {
        ollama: vec![ollama.clone()],
        links: scratch.join("links"),
        ..OtherApps::default()
    };
    let library = Arc::new(
        Library::new(
            scratch.join("models"),
            Vec::new(),
            Models::new(Vec::new(), 0),
        )
        .unwrap()
        .with_other_apps(apps),
    );
    let found = target(&library, Some("ollama/tiny:latest")).await.unwrap();
    let Source::Ollama(tag) = &found.source else {
        panic!("{:?}", found.source);
    };
    assert_eq!(tag.folder, ollama);
    assert_eq!((tag.repo.as_str(), tag.tag.as_str()), ("tiny", "latest"));
    assert_eq!(found.file, Some(blob.clone()));
    assert_eq!(found.model.source, blob.to_string_lossy());
}

#[tokio::test]
async fn s18_37_a_link_s_file_is_found_once_it_is_downloaded() {
    let scratch = Scratch::new("target-link");
    let models_dir = scratch.join("models");
    let link = "https://files.example/org/repo/resolve/main/linked.gguf";
    let library = library(&models_dir, vec![entry("linked", link)]);
    let missing = target(&library, Some("linked")).await.unwrap();
    assert_eq!(missing.source, Source::Link);
    assert_eq!(missing.file, None);
    // Once in its place (S-18.37), the library knows its file.
    let file = crate::download::link::place_of(&models_dir, link);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, b"weights").unwrap();
    let found = target(&library, Some("linked")).await.unwrap();
    assert_eq!(found.source, Source::Link);
    assert_eq!(found.file, Some(file));
}

#[tokio::test]
async fn s10_27_a_stale_list_never_loads_a_removed_entry_under_its_old_name() {
    let scratch = Scratch::new("target-removed");
    let file = scratch.join("m.gguf");
    std::fs::write(&file, qwen3().bytes()).unwrap();
    let entries = vec![entry("m", &file.to_string_lossy())];
    let models = Models::new(["m".to_owned()], 0);
    let library = Arc::new(
        Library::new(scratch.join("models"), entries, models)
            .unwrap()
            .with_wait(std::time::Duration::ZERO),
    );
    // The last list read holds the entry; then an apply removes it.
    library.update_now();
    library.set_local_models(Vec::new());
    assert!(target(&library, Some("m")).await.is_none());
}

#[tokio::test]
async fn e1_8_s2_7_a_model_found_on_disk_is_named_exactly_with_the_source_a_new_entry_takes() {
    use super::OnDisk;
    use crate::library::disk::ollama::tests::pulled;
    use crate::library::disk::others::OtherApps;
    let scratch = Scratch::new("target-on-disk");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("acme", "Big-GGUF", "Q4_K_M"),
        &[("Big-Q4_K_M.gguf", &qwen3().bytes())],
        None,
        true,
    );
    let hand_put = models_dir.join("Hand-Q8_0.gguf");
    std::fs::write(&hand_put, b"GGUF").unwrap();
    let hand_put = hand_put.to_string_lossy().into_owned();
    let ollama = scratch.join("ollama");
    pulled(
        &ollama,
        "registry.ollama.ai/library/tiny/latest",
        &qwen3().bytes(),
    );
    let apps = OtherApps {
        ollama: vec![ollama],
        links: scratch.join("links"),
        ..OtherApps::default()
    };
    let entries = vec![entry("mine", "D:/m/mine.gguf")];
    let names = vec!["mine".to_owned()];
    let library = Arc::new(
        Library::new(models_dir.clone(), entries, Models::new(names, 0))
            .unwrap()
            .with_other_apps(apps),
    );
    let on_disk = |name: &str| {
        let library = Arc::clone(&library);
        let name = name.to_owned();
        async move { library.on_disk(&name).await.unwrap() }
    };
    assert_eq!(
        on_disk("acme/Big-GGUF:Q4_K_M").await,
        Some(OnDisk {
            source: Some("acme/Big-GGUF:Q4_K_M".to_owned())
        })
    );
    assert_eq!(
        on_disk(&hand_put).await,
        Some(OnDisk {
            source: Some(hand_put.clone())
        })
    );
    // An Ollama model: found, but no source to fill in.
    assert_eq!(
        on_disk("ollama/tiny:latest").await,
        Some(OnDisk { source: None })
    );
    // Only an exact name: not a settings entry, a location code, a public
    // name or another letter case.
    let code = library.shown(&hand_put, false);
    for other in [
        "mine",
        code.as_str(),
        "Hand-Q8_0",
        "acme/big-gguf:Q4_K_M",
        "nope",
    ] {
        assert_eq!(on_disk(other).await, None, "{other}");
    }
}

#[test]
fn e1_8_s2_7_a_disk_that_does_not_answer_in_time_fails_the_lookup() {
    use super::on_disk_in;
    use crate::library::shared::Outcome;
    // Never an older list or the settings' models alone (14.5 review).
    assert!(on_disk_in(Outcome::TimedOut, "acme/Late-GGUF:Q4_K_M").is_err());
    assert!(on_disk_in(Outcome::Failed("stopped".to_owned()), "m").is_err());
    assert_eq!(on_disk_in(Outcome::Done(Vec::new()), "m"), Ok(None));
}

#[tokio::test]
async fn s9_16_a_found_model_s_load_carries_the_quant_of_its_name() {
    // Its header's file type says Q4_K_M; the name it was downloaded as
    // says otherwise, and the name wins (S-9.16's order).
    let scratch = Scratch::new("target-quant");
    let models_dir = scratch.join("models");
    download(
        &models_dir,
        ("acme", "X-GGUF", "UD-Q4_K_XL"),
        &[("X-UD-Q4_K_XL.gguf", &qwen3().bytes())],
        None,
        true,
    );
    let hand_put = models_dir.join("Loose.gguf");
    std::fs::write(&hand_put, qwen3().bytes()).unwrap();
    let library = library(&models_dir, Vec::new());
    let found = target(&library, Some("acme/X-GGUF:UD-Q4_K_XL"))
        .await
        .unwrap();
    assert_eq!(found.quant.as_deref(), Some("UD-Q4_K_XL"));
    let loose = target(&library, Some(&hand_put.to_string_lossy()))
        .await
        .unwrap();
    assert_eq!(loose.quant, None, "a file put by hand has no name's quant");
}
