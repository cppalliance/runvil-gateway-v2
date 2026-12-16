//! Splitting a client transcription prompt into glossary bias terms (S-23.2,
//! S-23.7).

/// The most bytes whisper's glossary can hold: the whisper back end's prompt
/// limit.
pub(crate) const GLOSSARY_BYTE_LIMIT: usize = crate::backend::MAX_PROMPT_CHARS;

/// The separator the glossary puts between terms.
pub(crate) const TERM_SEPARATOR: &str = ", ";

/// Splits a client prompt into the terms whisper is biased toward.
///
/// Terms are comma-separated. Each is trimmed, and empty ones are dropped.
pub(crate) fn prompt_terms(prompt: &str) -> Vec<String> {
    let mut terms = Vec::new();
    let mut joined_len = 0;
    for term in prompt
        .split(',')
        .map(str::trim)
        .filter(|term| !term.is_empty())
    {
        joined_len += term.len();
        if !terms.is_empty() {
            joined_len += TERM_SEPARATOR.len();
        }
        if joined_len > GLOSSARY_BYTE_LIMIT {
            break;
        }
        terms.push(term.to_owned());
    }
    terms
}

#[cfg(test)]
#[path = "prompt-tests.rs"]
mod tests;
