use super::Chosen;
use super::choose;
use crate::http::error::ApiError;
use crate::library::names::Forms;
use crate::llama::models::Fields;
use crate::llama::models::FileFacts;
use crate::llama::models::Listing;
use crate::llama::models::Models;
use crate::llama::models::Upstream;
use crate::llama::template_check::Thinking;
use crate::settings::Alias;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
const FILE: &str = "C:/Users/me/.runvil/models/Hand-Q4_K_M.gguf";

fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        other => panic!("not an object: {other}"),
    }
}

fn upstream() -> Upstream {
    Upstream {
        port: 1,
        key: "k".to_owned(),
        template: None,
        words: crate::llama::words::Cell::default(),
    }
}

fn listing() -> Listing {
    Listing {
        context: Some(4096),
        thinking: Thinking::Never,
        own_limit: None,
        fields: Fields::default(),
        file: FileFacts::default(),
    }
}

fn strings(names: &[&str]) -> Vec<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

fn alias(name: &str, model: &str) -> Alias {
    Alias {
        name: name.to_owned(),
        model: model.to_owned(),
    }
}

fn local(name: &str) -> Chosen {
    Chosen::Local(name.to_owned())
}

/// The status, code and message of an error.
fn parts(error: &ApiError) -> (u16, String, String) {
    let status = error.status().as_u16();
    let object = error.object();
    (
        status,
        object["code"].as_str().unwrap().to_owned(),
        object["message"].as_str().unwrap().to_owned(),
    )
}

/// What a chat naming `model` chooses among the states `models`, the
/// library's order `order`, the online models `online` and `aliases`.
fn pick(
    models: &Models,
    (order, online, aliases): (&[&str], &[&str], &[Alias]),
    model: &Value,
) -> Result<Chosen, ApiError> {
    let local = models.known_in(&strings(order));
    let online = strings(online);
    let request = if *model == json!("<none>") {
        object(json!({}))
    } else {
        object(json!({ "model": model }))
    };
    choose(
        models,
        (&local, &online, aliases, None),
        &request,
        Forms::Aliases,
    )
}

#[test]
fn s9_13_s9_11_s4_1_a_chat_with_the_key_takes_forgiving_names_a_keyless_one_does_not() {
    use crate::library::Library;
    use crate::llama::scratch::Scratch;
    use crate::settings::LocalModel;

    let scratch = Scratch::new("choose-forgiving");
    let hub = |name: &str, quant: &str| LocalModel {
        name: name.to_owned(),
        source: format!("acme/Qwen3-GGUF:{quant}"),
        ..LocalModel::default()
    };
    let entries = vec![hub("q8", "Q8_0"), hub("q4", "Q4_K_M")];
    let models = Models::new(["q8".to_owned(), "q4".to_owned()], 0);
    let library =
        Library::new(scratch.join("models"), entries, Models::new(Vec::new(), 0)).unwrap();
    let keyed = library.keyed();
    let known = models.known_in(&strings(&["q8", "q4"]));
    let ask = |model: &str, forgiving: bool| {
        let request = object(json!({ "model": model }));
        let keys = forgiving.then_some(keyed.as_slice());
        choose(&models, (&known, &[], &[], keys), &request, Forms::Aliases)
    };
    // Chosen even while not loaded: the 503 comes later (S-10.3).
    assert_eq!(ask("qwen3-gguf", true).unwrap(), local("q4"));
    assert_eq!(ask("ACME/Qwen3-GGUF:q8_0", true).unwrap(), local("q8"));
    assert_eq!(
        parts(&ask("Qwen3-GGUF:Q6_K", true).unwrap_err()),
        (
            404,
            "model_not_found".to_owned(),
            "The model 'Qwen3-GGUF' is downloaded, but the quant 'Q6_K' is not. Available quants: Q8_0, Q4_K_M.".to_owned()
        )
    );
    let error = ask("Qwen3-GGUF:Q6_K", true).unwrap_err();
    assert_eq!(error.object()["type"], "invalid_request_error");
    // Keyless: exact names, aliases and public names only (S-9.15).
    for name in ["qwen3-gguf", "Qwen3-GGUF:Q6_K", "Q8"] {
        assert_eq!(
            parts(&ask(name, false).unwrap_err()),
            (
                404,
                "model_not_found".to_owned(),
                format!("The model `{name}` does not exist.")
            )
        );
    }
}

#[test]
fn s4_1_the_model_is_named_exactly_and_unknown_names_are_not_found() {
    let models = Models::new(["Qwen".to_owned(), "other".to_owned()], 0);
    let none = (&[][..], &[][..], &[][..]);
    assert_eq!(pick(&models, none, &json!("Qwen")).unwrap(), local("Qwen"));
    assert_eq!(
        parts(&pick(&models, none, &json!("qwen")).unwrap_err()),
        (
            404,
            "model_not_found".to_owned(),
            "The model `qwen` does not exist.".to_owned()
        )
    );
    assert_eq!(
        parts(&pick(&models, none, &json!(5)).unwrap_err()),
        (
            400,
            "malformed_request".to_owned(),
            "`model` must be a string".to_owned()
        )
    );
    // No model: the only one known, else the only one running.
    let (status, _, message) = parts(&pick(&models, none, &json!("<none>")).unwrap_err());
    assert_eq!(status, 400);
    assert!(message.starts_with("No model loaded."), "{message}");
    models.ready("other", listing(), upstream());
    assert_eq!(pick(&models, none, &Value::Null).unwrap(), local("other"));
    models.ready("Qwen", listing(), upstream());
    let (_, _, message) = parts(&pick(&models, none, &json!("<none>")).unwrap_err());
    assert_eq!(
        message,
        "`model` is required when more than one model is loaded"
    );
    let alone = Models::new(["only".to_owned()], 0);
    assert_eq!(pick(&alone, none, &json!("<none>")).unwrap(), local("only"));
}

#[test]
fn s9_9_s9_10_s4_1_a_chat_reaches_a_file_by_its_public_name_and_its_server_gets_its_own_name() {
    let models = Models::new(["entry".to_owned()], 0);
    models.ready(FILE, listing(), upstream());
    let known = (&["entry", FILE][..], &[][..], &[][..]);
    assert_eq!(
        pick(&models, known, &json!("Hand-Q4_K_M")).unwrap(),
        local(FILE)
    );
    assert_eq!(pick(&models, known, &json!(FILE)).unwrap(), local(FILE));
    let (status, code, _) = parts(&pick(&models, known, &json!("hand-q4_k_m")).unwrap_err());
    assert_eq!((status, code.as_str()), (404, "model_not_found"));
}

#[test]
fn s9_10_s9_12_s4_1_a_chat_naming_an_alias_reaches_its_model() {
    let models = Models::new(["entry".to_owned()], 0);
    models.ready(FILE, listing(), upstream());
    let aliases = [
        alias("talk", "entry"),
        alias("hand", "Hand-Q4_K_M"),
        alias("far", "gpt"),
        alias("ghost", "nowhere"),
        alias("lost", "C:/gone/Lost-Q8_0.gguf"),
    ];
    let known = (&["entry", FILE][..], &["gpt"][..], &aliases[..]);
    assert_eq!(
        pick(&models, known, &json!(" Talk ")).unwrap(),
        local("entry")
    );
    assert_eq!(pick(&models, known, &json!("HAND")).unwrap(), local(FILE));
    assert_eq!(
        pick(&models, known, &json!("far")).unwrap(),
        Chosen::Online("gpt".to_owned())
    );
    assert_eq!(
        pick(&models, known, &json!("gpt")).unwrap(),
        Chosen::Online("gpt".to_owned())
    );
    // An alias whose model matches nothing: 404 naming that model, a path
    // by its public name (S-3.10).
    for (given, named) in [("ghost", "nowhere"), ("lost", "Lost-Q8_0")] {
        assert_eq!(
            parts(&pick(&models, known, &json!(given)).unwrap_err()),
            (
                404,
                "model_not_found".to_owned(),
                format!("The model `{named}` does not exist.")
            )
        );
    }
}

#[test]
fn s4_1_s10_3_a_known_model_found_on_disk_and_never_loaded_is_chosen_and_answers_503() {
    // The library knows the file; the states never loaded it.
    let models = Models::new(["entry".to_owned()], 0);
    let known = (&["entry", FILE][..], &[][..], &[][..]);
    for given in ["Hand-Q4_K_M", FILE] {
        let chosen = pick(&models, known, &json!(given)).unwrap();
        assert_eq!(chosen, local(FILE));
        let error = &super::named_as(super::ready(&models, FILE).unwrap_err(), FILE);
        let (status, code, message) = parts(error);
        assert_eq!((status, code.as_str()), (503, "model_not_loaded"));
        assert!(message.contains("`Hand-Q4_K_M`"), "{message}");
        assert!(!message.contains(".gguf"), "{message}");
    }
}

#[test]
fn s4_1_a_missing_model_counts_every_model_a_request_could_name() {
    // One model the states know, another the library found on disk: no
    // single model, and none running.
    let models = Models::new(["entry".to_owned()], 0);
    let (status, _, message) = parts(
        &pick(
            &models,
            (&["entry", FILE][..], &[][..], &[][..]),
            &json!("<none>"),
        )
        .unwrap_err(),
    );
    assert_eq!(status, 400);
    assert!(message.starts_with("No model loaded."), "{message}");
    // An online model counts too.
    let (status, _, _) = parts(
        &pick(
            &models,
            (&["entry"][..], &["gpt"][..], &[][..]),
            &json!("<none>"),
        )
        .unwrap_err(),
    );
    assert_eq!(status, 400);
    // The only model a request could name is online: that one.
    let none = Models::new(Vec::<String>::new(), 0);
    assert_eq!(
        pick(&none, (&[][..], &["gpt"][..], &[][..]), &json!("<none>")).unwrap(),
        Chosen::Online("gpt".to_owned())
    );
    // The only one is found on disk, never loaded.
    assert_eq!(
        pick(&none, (&[FILE][..], &[][..], &[][..]), &Value::Null).unwrap(),
        local(FILE)
    );
}
