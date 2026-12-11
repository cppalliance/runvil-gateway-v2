//! E-1.14: the secrets' names, a `PUT`'s body, each secret's state as
//! S-2.12 shows it, the list with `used_by`, `changeable` and `pending`,
//! and a write put in its place.

use super::Name;
use super::Sent;
use super::Sides;
use super::State;
use super::listed;
use super::name_of;
use super::put_in;
use super::sent_of;
use super::state_in;
use crate::settings::resources::named::Pending;
use crate::settings::stage::review::Change;
use crate::settings::store::Saved;
use crate::settings::view::Status;
use crate::settings::view::entries::Applies;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(object) => object,
        other => panic!("not an object: {other}"),
    }
}

/// A refusal's status, code, message and first pointer.
fn refused(error: &crate::http::error::ApiError) -> (u16, &'static str, String, String) {
    let object = error.object();
    (
        error.status().as_u16(),
        error.code(),
        object["message"].as_str().unwrap().to_owned(),
        object["errors"][0]["pointer"].as_str().unwrap().to_owned(),
    )
}

const DOTS: &str = "\u{2022}\u{2022}\u{2022}\u{2022}";

#[test]
fn e1_14_the_secrets_are_the_four_kinds_and_any_other_name_is_404() {
    assert_eq!(name_of("server.api_key").unwrap(), Name::Own);
    assert_eq!(name_of("hf.token").unwrap(), Name::HfToken);
    assert_eq!(
        name_of("tools.web_search.api_key").unwrap(),
        Name::WebSearch
    );
    assert_eq!(
        name_of("endpoint.anthropic.api_key").unwrap(),
        Name::Endpoint("anthropic".to_owned())
    );
    assert_eq!(
        name_of("endpoint.my-local_1.api_key").unwrap(),
        Name::Endpoint("my-local_1".to_owned())
    );
    // S-16.1: an id is any text that is not empty, dots and spaces too.
    for id in ["a.b", "my server", "a/b", "api_key"] {
        assert_eq!(
            name_of(&format!("endpoint.{id}.api_key")).unwrap(),
            Name::Endpoint(id.to_owned())
        );
    }
    for name in [
        Name::Own,
        Name::Endpoint("x".to_owned()),
        Name::WebSearch,
        Name::HfToken,
    ] {
        assert_eq!(name_of(&name.text()).unwrap(), name);
    }
    for bad in [
        "",
        "hf",
        "hf.token.x",
        "server.bind",
        "endpoint..api_key",
        "endpoint.a.headers",
        "Endpoint.a.api_key",
        "tools.web_search",
    ] {
        let error = name_of(bad).unwrap_err();
        let (status, code, message, pointer) = refused(&error);
        assert_eq!((status, code), (404, "secret_not_found"), "{bad}");
        assert!(message.contains("hf.token"), "{message}");
        assert_eq!(pointer, "");
    }
}

#[test]
fn e1_14_s17_8_a_put_takes_a_value_or_a_variable() {
    let endpoint = Name::Endpoint("e".to_owned());
    let value = |text: &str| Sent::Value(text.to_owned());
    // Kept exactly as typed, spaces included (decision 486).
    for (body, sent) in [
        (json!({"value": "sk-key-1234"}), value("sk-key-1234")),
        (json!({"value": " sk-key-1234 "}), value(" sk-key-1234 ")),
        (json!({"value": "***"}), value("***")),
        // Typed text is kept exactly, `$$` included (decision 486).
        (json!({"value": "sk-$$money-99"}), value("sk-$$money-99")),
        (json!({"value": "'quoted'"}), value("'quoted'")),
        (
            json!({"variable": "MY_KEY"}),
            Sent::Variable("MY_KEY".to_owned()),
        ),
    ] {
        assert_eq!(
            sent_of(body.to_string().as_bytes(), &endpoint).unwrap(),
            sent,
            "{body}"
        );
    }
    assert_eq!(Sent::Variable("MY_KEY".to_owned()).written(), "${MY_KEY}");
    let long = json!({"value": "t".repeat(513)}).to_string();
    for (body, name, pointer) in [
        ("not json".to_owned(), &endpoint, ""),
        ("[1]".to_owned(), &endpoint, ""),
        ("{}".to_owned(), &endpoint, ""),
        (
            json!({"value": "secret-a", "variable": "B"}).to_string(),
            &endpoint,
            "",
        ),
        (
            json!({"value": "secret-a", "other": 1}).to_string(),
            &endpoint,
            "/other",
        ),
        (json!({"value": 7}).to_string(), &endpoint, "/value"),
        (json!({"value": null}).to_string(), &endpoint, "/value"),
        (json!({"value": ""}).to_string(), &endpoint, "/value"),
        (json!({"value": " \r\n "}).to_string(), &endpoint, "/value"),
        (json!({"value": "   "}).to_string(), &endpoint, "/value"),
        (
            json!({"value": "secret-a\n"}).to_string(),
            &endpoint,
            "/value",
        ),
        (
            json!({"value": "secret-a\r\n"}).to_string(),
            &endpoint,
            "/value",
        ),
        (
            json!({"value": "secret-a\n"}).to_string(),
            &Name::HfToken,
            "/value",
        ),
        (
            json!({"value": "secret-a\nsecret-b"}).to_string(),
            &endpoint,
            "/value",
        ),
        (
            json!({"value": "secret-a\rsecret-b"}).to_string(),
            &endpoint,
            "/value",
        ),
        (
            json!({"value": " '' "}).to_string(),
            &Name::HfToken,
            "/value",
        ),
        (long.clone(), &Name::HfToken, "/value"),
        (json!({"variable": ""}).to_string(), &endpoint, "/variable"),
        (
            json!({"variable": "A}B"}).to_string(),
            &endpoint,
            "/variable",
        ),
        (
            json!({"variable": "A\nB"}).to_string(),
            &endpoint,
            "/variable",
        ),
        (json!({"variable": 3}).to_string(), &endpoint, "/variable"),
    ] {
        let error = sent_of(body.as_bytes(), name).unwrap_err();
        let (status, code, message, found) = refused(&error);
        assert_eq!((status, code), (400, "malformed_request"), "{body}");
        assert_eq!(found, pointer, "{body}");
        for secret in ["secret-a", "secret-b", "ttttt"] {
            assert!(!message.contains(secret), "{message}");
        }
    }
}

#[test]
fn e1_14_s17_8_only_the_token_is_trimmed_and_limited() {
    let endpoint = Name::Endpoint("e".to_owned());
    let value = |text: &str| Sent::Value(text.to_owned());
    // The token is trimmed as S-17.8 says: spaces, then quotes.
    let token = json!({"value": " 'hf_token_1234' "}).to_string();
    assert_eq!(
        sent_of(token.as_bytes(), &Name::HfToken).unwrap(),
        value("hf_token_1234")
    );
    let long = json!({"value": "t".repeat(513)}).to_string();
    let fine = json!({"value": "t".repeat(512)}).to_string();
    assert!(sent_of(fine.as_bytes(), &Name::HfToken).is_ok());
    assert!(
        sent_of(long.as_bytes(), &endpoint).is_ok(),
        "only the token has a length limit"
    );
}

#[test]
fn e1_14_s2_12_s2_2_a_secret_reads_as_its_status_hint_and_variable() {
    let table: toml::Table = toml::from_str(
        "[hf]\ntoken = \"${HF_REF}\"\n\n[tools.web_search]\napi_key = \"search-key-123456\"\n\n\
         [[endpoint]]\nid = \"file\"\napi_key = \"sk-file-key-12345\"\n\n\
         [[endpoint]]\nid = \"named\"\napi_key = \"${NAMED_KEY}\"\n\n\
         [[endpoint]]\nid = \"unset\"\napi_key = \"${UNSET_KEY}\"\n\n\
         [[endpoint]]\nid = \"saved\"\n\n[[endpoint]]\nid = \"dollars\"\napi_key = \"sk-$$9-abcdefgh\"\n",
    )
    .unwrap();
    let saved = Saved::for_tests(&[
        ("endpoint.saved.api_key", "sk-saved-key-9999"),
        ("endpoint.unset.api_key", "sk-saved-unset-2222"),
    ]);
    let var = |name: &str| match name {
        "NAMED_KEY" => Some("short".to_owned()),
        "HF_REF" => Some("hf_from_reference_0042".to_owned()),
        _ => None,
    };
    let state = |name: Name| state_in(&table, &saved, &name, &var);
    let set = |hint: &str, variable: Option<&str>| State {
        status: Status::Set,
        hint: Some(hint.to_owned()),
        variable: variable.map(str::to_owned),
    };
    assert_eq!(
        state(Name::Endpoint("file".to_owned())),
        set("sk-\u{2026}2345", None)
    );
    assert_eq!(
        state(Name::Endpoint("named".to_owned())),
        set(DOTS, Some("NAMED_KEY"))
    );
    // An unset reference falls through to the saved key, still naming
    // its variable.
    assert_eq!(
        state(Name::Endpoint("unset".to_owned())),
        set("sk-\u{2026}2222", Some("UNSET_KEY"))
    );
    assert_eq!(
        state(Name::Endpoint("saved".to_owned())),
        set("sk-\u{2026}9999", None)
    );
    // The file's text reads `$$` as one `$` (S-2.3).
    assert_eq!(
        state(Name::Endpoint("dollars".to_owned())),
        set("sk-\u{2026}efgh", None)
    );
    let missing = State {
        status: Status::Missing,
        hint: None,
        variable: None,
    };
    assert_eq!(state(Name::Endpoint("absent".to_owned())), missing);
    assert_eq!(state(Name::WebSearch), set("sea\u{2026}3456", None));
    assert_eq!(state(Name::HfToken), set("hf_\u{2026}0042", Some("HF_REF")));
    // `HF_TOKEN` comes after the file and before the saved token.
    let empty = toml::Table::new();
    let env = |name: &str| (name == "HF_TOKEN").then(|| "hf_variable_token_7777".to_owned());
    let saved_token = Saved::for_tests(&[("hf.token", "hf_saved_token_1111")]);
    assert_eq!(
        state_in(&empty, &saved_token, &Name::HfToken, &env),
        set("hf_\u{2026}7777", None)
    );
    assert_eq!(
        state_in(&empty, &saved_token, &Name::HfToken, &|_| None),
        set("hf_\u{2026}1111", None)
    );
    assert_eq!(
        state_in(&empty, &saved, &Name::WebSearch, &|_| None),
        missing
    );
}

/// A key's row of the review.
fn row(path: &str) -> Change {
    Change::new(path, (json!("***"), json!("***")), Applies::Apply, true)
}

#[test]
fn e1_14_e1_6_every_secret_is_listed_with_used_by_changeable_and_pending() {
    let running: toml::Table = toml::from_str(
        "[server]\napi_key = \"own-key-from-file-0001\"\n\n\
         [[endpoint]]\nid = \"kept\"\napi_key = \"sk-kept-key-0001\"\n\n\
         [[endpoint]]\nid = \"gone\"\napi_key = \"sk-gone-key-0002\"\n\n\
         [[endpoint]]\nid = \"cleared\"\napi_key = \"sk-cleared-0003\"\n\n\
         [[model]]\nname = \"gone/m\"\nendpoints = [\"gone\"]\n",
    )
    .unwrap();
    let staged: toml::Table = toml::from_str(
        "[server]\napi_key = \"own-key-from-file-0001\"\n\n\
         [[endpoint]]\nid = \"kept\"\napi_key = \"sk-kept-key-0001\"\n\n\
         [[endpoint]]\nid = \"cleared\"\n\n[[endpoint]]\nid = \"new\"\n\n\
         [[model]]\nname = \"new/a\"\nendpoints = [\"new\"]\n\n\
         [[model]]\nname = \"new/speech\"\nkind = \"speech\"\nendpoints = [\"new\", \"kept\"]\n\n\
         [[model]]\nname = \"kept/b\"\nendpoints = [\"kept\"]\n",
    )
    .unwrap();
    let staged_keys = Saved::for_tests(&[
        ("endpoint.new.api_key", "sk-new-typed-4444"),
        ("hf.token", "hf_staged_token_5555"),
    ]);
    let running_keys = Saved::default();
    let sides = |hf_decided: bool| Sides {
        staged: (&staged, &staged_keys),
        running: (&running, &running_keys),
        own_key: "generated-own-key-9999",
        hf_decided,
        var: &|_| None,
    };
    let rows = [
        row("endpoint.cleared.api_key"),
        row("endpoint.gone"),
        row("endpoint.new"),
        row("hf.token"),
    ];
    let list = listed(&sides(false), &rows);
    let names: Vec<&str> = list.iter().map(|secret| secret.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "server.api_key",
            "endpoint.kept.api_key",
            "endpoint.cleared.api_key",
            "endpoint.new.api_key",
            "endpoint.gone.api_key",
            "tools.web_search.api_key",
            "hf.token",
        ]
    );
    let find = |name: &str| {
        list.iter()
            .find(|secret| secret.name == name)
            .unwrap()
            .clone()
    };
    let own = find("server.api_key");
    assert_eq!(
        (own.status, own.hint.as_deref(), own.changeable, own.pending),
        (Status::Set, Some("own\u{2026}0001"), false, None)
    );
    assert_eq!(own.used_by, ["server"]);
    let kept = find("endpoint.kept.api_key");
    assert_eq!(
        kept.used_by,
        ["kept/b"],
        "only models whose first connection it is"
    );
    assert_eq!((kept.changeable, kept.pending), (true, None));
    let cleared = find("endpoint.cleared.api_key");
    assert_eq!(
        (cleared.status, cleared.pending),
        (Status::Missing, Some(Pending::Removed))
    );
    let new = find("endpoint.new.api_key");
    assert_eq!(
        (new.status, new.hint.as_deref(), new.pending),
        (Status::Set, Some("sk-\u{2026}4444"), Some(Pending::Added))
    );
    assert_eq!(new.used_by, ["new/a", "new/speech"], "every kind");
    let gone = find("endpoint.gone.api_key");
    assert_eq!(
        (gone.status, gone.changeable, gone.pending),
        (Status::Missing, false, Some(Pending::Removed))
    );
    assert_eq!(gone.used_by, ["gone/m"]);
    let search = find("tools.web_search.api_key");
    assert_eq!(
        (search.status, search.changeable, search.pending),
        (Status::Missing, true, None)
    );
    assert_eq!(search.used_by, ["web_search"]);
    let token = find("hf.token");
    assert_eq!(
        (token.status, token.changeable, token.pending),
        (Status::Set, true, Some(Pending::Added))
    );
    assert_eq!(token.used_by, ["hf"]);
}

#[test]
fn e1_14_e1_6_pending_needs_a_row_and_hf_token_deciding_locks_the_token() {
    let table: toml::Table = toml::from_str(
        "[[endpoint]]
id = \"kept\"
api_key = \"sk-kept-key-0001\"
",
    )
    .unwrap();
    let keys = Saved::default();
    let sides = Sides {
        staged: (&table, &keys),
        running: (&table, &keys),
        own_key: "generated-own-key-9999",
        hf_decided: true,
        var: &|_| None,
    };
    // Without a row nothing is pending; a key with one that stays set is
    // changed; `HF_TOKEN` deciding makes the token unchangeable.
    let find = |list: &[super::SecretView], name: &str| {
        list.iter()
            .find(|secret| secret.name == name)
            .unwrap()
            .clone()
    };
    let list = listed(&sides, &[]);
    assert_eq!(find(&list, "endpoint.kept.api_key").pending, None);
    let list = listed(&sides, &[row("endpoint.kept.api_key")]);
    assert_eq!(
        find(&list, "endpoint.kept.api_key").pending,
        Some(Pending::Changed)
    );
    assert_eq!(find(&list, "hf.token").pending, None);
    assert!(!find(&list, "hf.token").changeable);
    // The own key with nothing in the file is the generated one.
    let bare = toml::Table::new();
    let plain = Sides {
        staged: (&bare, &keys),
        running: (&bare, &keys),
        own_key: "generated-own-key-9999",
        hf_decided: false,
        var: &|_| None,
    };
    let own = listed(&plain, &[]).remove(0);
    assert_eq!(own.hint.as_deref(), Some("gen…9999"));
}

#[test]
fn e1_14_a_write_puts_the_key_at_its_place_or_removes_it() {
    let config = || {
        object(json!({
            "config-version": 0,
            "hf": {"base_url": "https://hf.example"},
            "endpoint": [{"id": "a", "base_url": "https://a.example/v1"},
                         {"id": "b", "base_url": "https://b.example/v1", "api_key": "***"}]
        }))
    };
    let mut doc = config();
    let at = put_in(
        &mut doc,
        &Name::Endpoint("b".to_owned()),
        Some("sk-new".to_owned()),
    )
    .unwrap();
    assert_eq!(at, "/config/endpoint/1/api_key");
    assert_eq!(doc["endpoint"][1]["api_key"], "sk-new");
    assert_eq!(doc["endpoint"][0], config()["endpoint"][0]);
    let at = put_in(&mut doc, &Name::Endpoint("b".to_owned()), None).unwrap();
    assert_eq!(at, "/config/endpoint/1/api_key");
    assert!(doc["endpoint"][1].get("api_key").is_none());
    let at = put_in(&mut doc, &Name::HfToken, Some("hf_tok".to_owned())).unwrap();
    assert_eq!(at, "/config/hf/token");
    assert_eq!(
        doc["hf"],
        json!({"base_url": "https://hf.example", "token": "hf_tok"})
    );
    let at = put_in(&mut doc, &Name::WebSearch, Some("search".to_owned())).unwrap();
    assert_eq!(at, "/config/tools/web_search/api_key");
    assert_eq!(doc["tools"], json!({"web_search": {"api_key": "search"}}));
    let mut doc = config();
    put_in(&mut doc, &Name::WebSearch, None).unwrap();
    assert_eq!(doc, config(), "nothing to remove adds nothing");
    let error = put_in(&mut doc, &Name::Endpoint("nope".to_owned()), None).unwrap_err();
    let (status, code, message, _) = refused(&error);
    assert_eq!((status, code), (404, "secret_not_found"));
    assert!(message.contains("endpoint.nope.api_key"), "{message}");
    let error = put_in(&mut doc, &Name::Own, Some("x".to_owned())).unwrap_err();
    let (status, code, message, _) = refused(&error);
    assert_eq!((status, code), (422, "config_write_rejected"));
    assert_eq!(
        message,
        "these settings can only be changed by editing gateway.toml: server.api_key"
    );
}
