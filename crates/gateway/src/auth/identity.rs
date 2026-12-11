//! Proving it's the real server (S-3.17): `POST /admin/identity` (its
//! route is in `routes`) with a random challenge answers HMAC-SHA256 of
//! the challenge keyed with the Gateway's key, so a desktop app that knows
//! the key can check it talks to this Gateway before it sends the key. For
//! this computer only (S-3.4), and it needs no key or cookie whatever
//! "trust programs on this computer" says (the owner's decision 619); a key
//! that is presented is still judged, and a website on the allow-list must
//! send the key (S-3.19). It changes nothing.

use crate::http::error::ApiError;
use crate::settings::store::hex_encode;
use hmac::Hmac;
use hmac::KeyInit as _;
use hmac::Mac as _;
use serde_json::Value;
use sha2::Sha256;
/// The shortest challenge, in characters.
const SHORTEST: usize = 16;

/// The longest challenge, in characters.
const LONGEST: usize = 512;

/// The challenge in the body `bytes`.
///
/// # Errors
///
/// 400 `malformed_request`: not a JSON object, or a challenge missing, not
/// text, shorter than 16 or longer than 512 characters.
pub(in crate::auth) fn challenge(bytes: &[u8]) -> Result<String, ApiError> {
    let wrong = match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(object)) => match object.get("challenge") {
            Some(Value::String(text)) if (SHORTEST..=LONGEST).contains(&text.chars().count()) => {
                return Ok(text.clone());
            }
            Some(Value::String(_)) => "challenge must be 16 to 512 characters",
            Some(_) => "challenge must be text of 16 to 512 characters",
            None => "challenge is missing: send a random challenge of 16 to 512 characters",
        },
        _ => "the body must be a JSON object with a challenge",
    };
    Err(ApiError::malformed(wrong))
}

/// HMAC-SHA256 of `challenge` keyed with `key`, as 64 lower-case
/// hexadecimal digits.
pub(crate) fn proof(key: &str, challenge: &str) -> String {
    // HMAC takes a key of any length, so this never fails.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key.as_bytes()) else {
        return String::new();
    };
    mac.update(challenge.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

#[cfg(test)]
#[path = "identity-tests.rs"]
mod tests;
