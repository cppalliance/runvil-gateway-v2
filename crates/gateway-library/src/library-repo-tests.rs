use super::Details;
use super::RepoShape as Shape;
use super::repo_shape as shape;
use gateway_hf::RepoFacts;
use serde_json::json;
#[test]
fn s9_18_a_repo_name_has_the_shape_org_repo_or_org_repo_quant() {
    for (given, org, repo, quant) in [
        ("Qwen/Qwen3-8B-GGUF", "Qwen", "Qwen3-8B-GGUF", None),
        (
            "unsloth/Qwen3-8B-GGUF:UD-Q4_K_XL",
            "unsloth",
            "Qwen3-8B-GGUF",
            Some("UD-Q4_K_XL"),
        ),
        ("a.b/c-d_e:Q8_0", "a.b", "c-d_e", Some("Q8_0")),
        ("ollama/llama3:latest", "ollama", "llama3", Some("latest")),
    ] {
        assert_eq!(
            shape(given),
            Some(Shape {
                org: org.to_owned(),
                repo: repo.to_owned(),
                quant: quant.map(str::to_owned),
            }),
            "{given}"
        );
    }
    for given in [
        "",
        "org",
        "a/b/c",
        "./x",
        "../x",
        "a/.",
        "a/..",
        "a/b:..",
        "a b/c",
        "a/b:",
        "a/b:c:d",
        "a/b:Q 4",
        "C:/x/y",
        "C:\\x\\y",
        "\\\\server\\x",
        "ü/x",
        "/x",
        "x/",
        ":Q4/x",
    ] {
        assert_eq!(shape(given), None, "{given:?}");
    }
}

#[test]
fn s9_18_s9_17_a_repo_s_details_carry_what_hugging_face_said() {
    let facts = RepoFacts {
        gguf: true,
        vision: true,
        embedding: false,
    };
    let details = Details::of_repo(
        "acme/Eyes-GGUF:Q8_0".to_owned(),
        Some("Q8_0".to_owned()),
        facts,
    );
    assert_eq!(
        serde_json::to_value(&details).unwrap(),
        json!({
            "model": "acme/Eyes-GGUF:Q8_0",
            "name": null,
            "vision": true,
            "embedding": false,
            "gguf": true,
            "quant": "Q8_0",
            "native_context": null,
            "size_bytes": null,
            "downloaded": false,
            "loaded": false,
            "load_settings": null,
        })
    );
    let embedding = Details::of_repo(
        "acme/Embed".to_owned(),
        None,
        RepoFacts {
            gguf: false,
            vision: false,
            embedding: true,
        },
    );
    let value = serde_json::to_value(&embedding).unwrap();
    assert_eq!(value["quant"], json!(null));
    assert_eq!(value["embedding"], json!(true));
    assert_eq!(value["gguf"], json!(false));
}
