//! Shared in-memory holder for the Gateway's own Hugging Face token, swapped
//! live on settings apply with redacted `Debug`.

use std::fmt;
use std::sync::{Arc, PoisonError, RwLock};

/// The Gateway's own Hugging Face token, shared by every holder; `None` when
/// none is configured. Its `Debug` output never reveals the token.
#[derive(Clone, Default)]
pub struct OwnToken(Arc<RwLock<Option<String>>>);

impl OwnToken {
    /// Creates a shared token handle initialized with `token`.
    #[must_use]
    pub fn new(token: Option<String>) -> Self {
        Self(Arc::new(RwLock::new(token)))
    }

    /// Reads the current token value.
    #[must_use]
    pub fn get(&self) -> Option<String> {
        self.0
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Atomically replaces the token value for every holder.
    pub fn set(&self, token: Option<String>) {
        *self.0.write().unwrap_or_else(PoisonError::into_inner) = token;
    }
}

impl fmt::Debug for OwnToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OwnToken(..)")
    }
}

#[cfg(test)]
mod tests {
    use super::OwnToken;

    #[test]
    fn own_token_swaps_for_every_clone_and_redacts_debug() {
        let token = OwnToken::new(Some("hf_secret_123".to_owned()));
        let clone = token.clone();
        assert_eq!(clone.get().as_deref(), Some("hf_secret_123"));
        assert!(!format!("{token:?}").contains("hf_secret_123"));
        token.set(Some("hf_rotated_456".to_owned()));
        assert_eq!(clone.get().as_deref(), Some("hf_rotated_456"));
        token.set(None);
        assert_eq!(clone.get(), None);
    }
}
