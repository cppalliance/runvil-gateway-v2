//! Layer 1 encrypted secret storage, per-boot HMAC-SHA256 browser sessions,
//! SHA-256 hashed named API keys, and challenge-response identity proof for
//! `runvil-gateway`.
//!
//! Depends only on `gateway-platform` in the workspace and exposes a single
//! flat facade over private internal modules.

mod error;
mod identity;
mod named_keys;
mod session;
mod store;

#[cfg(test)]
#[path = "scratch-tests.rs"]
pub(crate) mod scratch;

pub use self::error::SecretsError;
pub use self::identity::{challenge as parse_challenge, proof as prove_identity};
pub use self::named_keys::{
    Created, FILE_NAME as NAMED_KEYS_FILE, KeyId, KeyScope, Named, NamedKeys, NewKey, Revoked, Row,
    Scope,
};
pub use self::session::{
    COOKIE_NAME, FetchSite, Session, classify_fetch_site, query_value, settings_url,
};
pub use self::store::{
    HF_TOKEN, NAME as SECRET_KEY_FILE, OWN_KEY, RawSecret, Saved, Secret, SecretStore, Status,
    hf_token, hint as secret_hint,
};
