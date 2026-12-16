use super::Hf;
use crate::http::registry::Credential;
use axum::http::HeaderMap;
use gateway_hf::OwnToken;
use std::path::PathBuf;
#[test]
fn s2_25_s17_5_every_holder_uses_the_token_swapped_in_at_apply() {
    let token = OwnToken::new(Some("hf_first_owner_token".to_owned()));
    let hf = Hf::new(
        "http://127.0.0.1:9".to_owned(),
        token.clone(),
        PathBuf::new(),
    )
    .unwrap();
    let held = hf.own_token();
    let none = HeaderMap::new();
    let cookie = Some(&Credential::Cookie);
    assert_eq!(
        hf.token(&none, cookie).unwrap().as_deref(),
        Some("hf_first_owner_token")
    );
    held.set(Some("hf_second_owner_token".to_owned()));
    assert_eq!(
        hf.token(&none, cookie).unwrap().as_deref(),
        Some("hf_second_owner_token")
    );
    assert_eq!(token.get().as_deref(), Some("hf_second_owner_token"));
    // Still never lent to a program holding the key (S-3.8).
    assert_eq!(hf.token(&none, Some(&Credential::Key)).unwrap(), None);
    token.set(None);
    assert_eq!(hf.token(&none, cookie).unwrap(), None);
}

#[test]
fn s3_15_the_own_token_never_shows() {
    let token = OwnToken::new(Some("hf_never_shown_token".to_owned()));
    let shown = format!("{token:?}");
    assert!(!shown.contains("hf_never_shown_token"), "{shown}");
}
