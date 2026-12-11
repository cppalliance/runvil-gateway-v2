use super::Fields;
use super::FileFacts;
use super::Listing;
use super::Models;
use super::One;
use super::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::Alias;
use crate::settings::online::OnlineModel;
use serde_json::Value;
/// A file found on disk, named by its location (S-9.8).
const FILE_A: &str = r"C:\Users\me\.runvil\models\Qwen3-8B-Q4_K_M.gguf";
/// Another file with the same public name, elsewhere, not loaded.
const FILE_B: &str = "D:/scan/Qwen3-8B-Q4_K_M.gguf";
const Q4: &str = "acme/Tiny-GGUF:Q4_K_M";

fn listing() -> Listing {
    Listing {
        context: Some(4096),
        thinking: Thinking::Switchable,
        own_limit: None,
        fields: Fields::default(),
        file: FileFacts::default(),
    }
}

fn upstream() -> Upstream {
    Upstream {
        port: 4321,
        key: "server-key".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

fn alias(name: &str, model: &str) -> Alias {
    Alias {
        name: name.to_owned(),
        model: model.to_owned(),
    }
}

fn online() -> OnlineModel {
    OnlineModel {
        name: "gpt".to_owned(),
        kind: "chat".to_owned(),
        description: String::new(),
        context: Some(8192),
        thinking: "never".to_owned(),
        upstream: "gpt".to_owned(),
        endpoint: "e".to_owned(),
        capabilities: serde_json::Map::new(),
    }
}

/// The models: `entry`, a file and a repo's quant ready; `cold` known but
/// not loaded; `broken` whose model server died (S-1.18); another file.
fn models() -> (Models, Vec<String>) {
    let models = Models::new(
        [
            "entry".to_owned(),
            "cold".to_owned(),
            "broken".to_owned(),
            Q4.to_owned(),
        ],
        7,
    );
    for name in ["entry", FILE_A, Q4, "broken"] {
        models.ready(name, listing(), upstream());
    }
    models.failed("broken", "llama-server exited unexpectedly");
    let order = ["entry", "cold", "broken", Q4, FILE_A, FILE_B]
        .map(str::to_owned)
        .to_vec();
    (models, order)
}

const ALIASES: [(&str, &str); 3] = [("talk", "entry"), ("sleepy", "cold"), ("ghost", "nowhere")];

/// What `GET /v1/models/{given}` answers.
fn one(given: &str) -> One {
    let (models, order) = models();
    let aliases: Vec<Alias> = ALIASES.iter().map(|(n, m)| alias(n, m)).collect();
    models
        .one(given, &[online()], &order, &aliases, &[])
        .unwrap()
}

/// The list's entry whose `id` is `id`.
fn listed(id: &str) -> Value {
    let (models, order) = models();
    let aliases: Vec<Alias> = ALIASES.iter().map(|(n, m)| alias(n, m)).collect();
    let body = models
        .list_with(&[online()], &order, &aliases, &[])
        .unwrap();
    let list: Value = serde_json::from_slice(&body).unwrap();
    list["data"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["id"] == id)
        .unwrap()
        .clone()
}

fn entry(answer: One) -> Value {
    match answer {
        One::Entry(body) => serde_json::from_slice(&body).unwrap(),
        other => panic!("not an entry: {other:?}"),
    }
}

#[test]
fn s9_6_s9_11_one_model_is_its_list_entry_by_exact_alias_or_public_name() {
    for (given, id) in [
        ("entry", "entry"),
        ("Qwen3-8B-Q4_K_M", "Qwen3-8B-Q4_K_M"),
        (FILE_A, "Qwen3-8B-Q4_K_M"),
        (Q4, Q4),
        ("acme/Tiny-GGUF", "acme/Tiny-GGUF"),
        (" TALK ", "talk"),
        ("gpt", "gpt"),
    ] {
        assert_eq!(entry(one(given)), listed(id), "{given}");
    }
    assert_eq!(entry(one("talk"))["alias_for"], "entry");
}

#[test]
fn s9_6_s1_18_s9_15_unknown_names_and_models_not_listed_now_are_404s() {
    // No forgiving names, no other letter case for a model's own name.
    for given in ["ENTRY", "acme/tiny-gguf", "Tiny-GGUF", "nothing", ""] {
        assert_eq!(one(given), One::Unknown(given.to_owned()), "{given}");
    }
    // An alias whose model matches nothing names that model.
    assert_eq!(one("ghost"), One::Unknown("nowhere".to_owned()));
    // Known, but not in the list now: not loaded, died, an alias of one.
    for given in ["cold", "broken", "sleepy"] {
        assert_eq!(one(given), One::NotReady(given.to_owned()), "{given}");
    }
    // A file not listed is named by its public name, never its path.
    assert_eq!(one(FILE_B), One::NotReady("Qwen3-8B-Q4_K_M".to_owned()));
}

#[test]
fn s9_6_the_id_is_decoded_and_one_trailing_slash_dropped() {
    use super::routes::id_of;
    assert_eq!(id_of("acme/Tiny-GGUF:Q4_K_M/"), "acme/Tiny-GGUF:Q4_K_M");
    assert_eq!(id_of("acme%2FTiny-GGUF%3aQ4_K_M"), "acme/Tiny-GGUF:Q4_K_M");
    assert_eq!(id_of("a+b"), "a+b");
    assert_eq!(id_of("x//"), "x/");
    assert_eq!(id_of("bad%FF"), "bad%FF");
}
