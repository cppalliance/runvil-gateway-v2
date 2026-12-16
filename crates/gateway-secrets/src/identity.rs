//! Proving it's the real server: `POST /admin/identity` with a random
//! challenge answers HMAC-SHA256 of the challenge keyed with the Gateway's key,
//! so a desktop app that knows the key can check it talks to this Gateway
//! before it sends the key.

use crate::error::SecretsError;
use gateway_platform::hex_encode;
use hmac::{Hmac, KeyInit as _, Mac as _};
use serde_json::Value;
use sha2::Sha256;

/// The shortest challenge, in characters.
const SHORTEST: usize = 16;

/// The longest challenge, in characters.
const LONGEST: usize = 512;

/// Parses and validates the `challenge` string in the JSON request `bytes`.
///
/// # Errors
/// Returns a `Challenge*` [`SecretsError`] variant when `bytes` is not a JSON
/// object or `challenge` is missing, not text, or outside 16..=512 characters.
pub fn challenge(bytes: &[u8]) -> Result<String, SecretsError> {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(Value::Object(object)) => match object.get("challenge") {
            Some(Value::String(text)) if (SHORTEST..=LONGEST).contains(&text.chars().count()) => {
                Ok(text.clone())
            }
            Some(Value::String(_)) => Err(SecretsError::ChallengeWrongLength),
            Some(_) => Err(SecretsError::ChallengeNotText),
            None => Err(SecretsError::ChallengeMissing),
        },
        _ => Err(SecretsError::ChallengeBodyNotObject),
    }
}

/// HMAC-SHA256 of `challenge` keyed with `key`, as 64 lower-case hexadecimal
/// digits.
#[must_use]
pub fn proof(key: &str, challenge: &str) -> String {
    // HMAC takes a key of any length, so this never fails.
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(key.as_bytes()) else {
        return String::new();
    };
    mac.update(challenge.as_bytes());
    hex_encode(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::{challenge, proof};
    use serde_json::json;

    const CHALLENGE: &str = "what do ya want for nothing?";

    #[test]
    fn s3_17_the_proof_is_hmac_sha256_of_the_challenge_keyed_with_the_key() {
        // RFC 4231, test case 2.
        assert_eq!(
            proof("Jefe", CHALLENGE),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_ne!(proof("Jefe2", CHALLENGE), proof("Jefe", CHALLENGE));
    }

    #[test]
    fn challenge_accepts_16_to_512_chars_and_rejects_malformed_inputs() {
        let shortest = "x".repeat(16);
        let longest = "é".repeat(512);
        assert_eq!(
            challenge(json!({"challenge": shortest}).to_string().as_bytes()).unwrap(),
            shortest
        );
        assert_eq!(
            challenge(json!({"challenge": longest}).to_string().as_bytes()).unwrap(),
            longest
        );
        for bad in [
            String::new(),
            "[]".to_owned(),
            "{}".to_owned(),
            json!({"challenge": 42}).to_string(),
            json!({"challenge": "x".repeat(15)}).to_string(),
            json!({"challenge": "é".repeat(513)}).to_string(),
        ] {
            assert!(challenge(bad.as_bytes()).is_err(), "{bad}");
        }
    }
}
