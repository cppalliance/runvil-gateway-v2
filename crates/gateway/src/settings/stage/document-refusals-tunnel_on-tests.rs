//! S-3.21: only the owner, with the sign-in cookie, stages an edit that
//! turns the public address on; a key stages it off, or keeps it as it is.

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

/// [`base`] with `public_tunnel` set to `on`.
fn tunnel(on: bool) -> serde_json::Value {
    let mut config = base(1);
    config["server"]["public_tunnel"] = json!(on);
    config
}

/// Stages `config` for `caller` in `home`.
fn stage(home: &Home, config: &serde_json::Value, caller: &By) -> Result<(), Refusal> {
    home.stage_by(config, caller).map(|_| ())
}

#[test]
fn s3_21_staging_it_on_needs_the_sign_in_cookie() {
    let home = Home::new("s3_21_staging_on", BASE);
    for caller in [
        By::kind(Kind::GatewayKey),
        named(Scope::Admin),
        named(Scope::Stage),
    ] {
        let refused = stage(&home, &tunnel(true), &caller).unwrap_err();
        assert_eq!(refused, Refusal::SignInRequired, "{caller:?}");
        assert!(!home.next().exists());
    }
    // The owner stages it on.
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::Page)).is_ok());
    // A later write by a key that keeps it on turns nothing on.
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::GatewayKey)).is_ok());
    // A key may stage it off; then on again is the owner's.
    assert!(stage(&home, &tunnel(false), &named(Scope::Stage)).is_ok());
    let refused = stage(&home, &tunnel(true), &By::kind(Kind::GatewayKey)).unwrap_err();
    assert_eq!(refused, Refusal::SignInRequired);
}

#[test]
fn s3_21_a_hand_edit_that_turned_it_on_is_the_owner_s() {
    let written = BASE.replace("[server]\n", "[server]\npublic_tunnel = true\n");
    let home = Home::new("s3_21_hand_edit_on", &written);
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::GatewayKey)).is_ok());
}

#[test]
fn s3_21_the_owner_stages_it_on_and_the_staged_edit_says_so() {
    let home = Home::new("s3_21_owner_stages_on", BASE);
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::Page)).is_ok());
    let staged = std::fs::read_to_string(home.next()).unwrap();
    assert!(staged.contains("public_tunnel = true"), "{staged}");
}

#[test]
fn s3_21_a_hand_edit_that_says_on_can_be_turned_off_then_on_by_the_owner() {
    let written = BASE.replace("[server]\n", "[server]\npublic_tunnel = true\n");
    let home = Home::new("s3_21_hand_edit_off_then_on", &written);
    // Keeping what the file says turns nothing on.
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::Page)).is_ok());
    assert!(stage(&home, &tunnel(false), &named(Scope::Stage)).is_ok());
    // On again: the owner's only.
    let refused = stage(&home, &tunnel(true), &named(Scope::Admin)).unwrap_err();
    assert_eq!(refused, Refusal::SignInRequired);
    assert!(stage(&home, &tunnel(true), &By::kind(Kind::Page)).is_ok());
}
