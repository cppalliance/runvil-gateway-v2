//! E-3.5: a key whose scope is below `admin` sends no key through a
//! staging write.

use super::sent_keys;
use crate::http::key::KeyName;
use crate::http::registry::Credential;
use crate::settings::apply::test_home::BASE;
use crate::settings::apply::test_home::Home;
use crate::settings::apply::test_home::base;
use crate::settings::stage::Refusal;
use crate::settings::stage::review::By;
use crate::settings::stage::review::Kind;
use gateway_secrets::KeyId;
use gateway_secrets::Scope;
use serde_json::json;
use std::fs;
/// Key text a stage key tries to send.
const TRIED: &str = "sk-tried-by-a-stage-key-0123456789";

/// The caller a named key with `scope` is.
fn named(scope: Scope) -> By {
    let mut extensions = axum::http::Extensions::new();
    extensions.insert(Credential::NamedKey(
        KeyId::parse("0123456789abcdef").unwrap(),
        scope,
    ));
    extensions.insert(KeyName("agent".to_owned()));
    By::of(&extensions)
}

#[test]
fn e3_5_new_key_text_is_found_where_keys_are_and_nothing_else_is() {
    let sent = json!({
        "server": {"api_key": "***"},
        "hf": {"token": TRIED},
        "tools": {"web_search": {"api_key": "${SEARCH_KEY}"}},
        "endpoint": [
            {"id": "a", "api_key": "***", "headers": {"X-Kept": "***", "X-New": TRIED}},
            {"id": "b", "api_key": TRIED, "headers": {"X-Ref": "Bearer ${B}"}},
            {"id": "c", "api_key": null},
            {"id": "d", "api_key": "  "},
        ],
        "local": {"max_loaded_models": 2},
    });
    let found = sent_keys(sent.as_object().unwrap());
    assert_eq!(
        found,
        [
            "/config/hf/token",
            "/config/endpoint/0/headers/X-New",
            "/config/endpoint/1/api_key",
        ]
    );
    let none = json!({"server": {"api_key": "***"}, "hf": {"token": null}, "local": {}});
    assert!(sent_keys(none.as_object().unwrap()).is_empty());
    // The Gateway's own key sent as new text is a key too.
    let own = json!({"server": {"api_key": TRIED}});
    assert_eq!(
        sent_keys(own.as_object().unwrap()),
        ["/config/server/api_key"]
    );
}

#[test]
fn e3_5_a_stage_key_s_write_with_a_key_is_refused_and_writes_nothing() {
    let home = Home::new("e3_5_stage_key_write", BASE);
    let mut config = base(2);
    config["hf"] = json!({"token": TRIED});
    for scope in [Scope::Stage, Scope::Read] {
        let refused = home.stage_by(&config, &named(scope)).unwrap_err();
        assert_eq!(
            refused,
            Refusal::KeysNotAllowed(vec!["/config/hf/token".to_owned()])
        );
    }
    assert!(!home.next().exists());
    for entry in fs::read_dir(home.next().parent().unwrap()).unwrap() {
        let text = fs::read(entry.unwrap().path()).unwrap_or_default();
        assert!(!String::from_utf8_lossy(&text).contains(TRIED));
    }
    // Without the key, the stage key stages.
    assert!(home.stage_by(&base(2), &named(Scope::Stage)).is_ok());
    // An admin named key, and the Gateway's own key, may send keys.
    for caller in [named(Scope::Admin), By::kind(Kind::GatewayKey)] {
        assert!(home.stage_by(&config, &caller).is_ok(), "{caller:?}");
    }
}
