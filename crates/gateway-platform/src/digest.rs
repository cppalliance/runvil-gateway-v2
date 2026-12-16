//! Shared SHA-256 digests and lower-case hexadecimal encoding.

use crate::error::PlatformError;
use sha2::{Digest as _, Sha256};
use std::fs::File;
use std::io::Read as _;
use std::path::Path;

/// `bytes` in lower-case hexadecimal.
#[must_use]
pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

/// The bytes `text` writes in hexadecimal (either letter case); `None` when
/// `text` is not an even number of hexadecimal digits.
#[must_use]
pub fn hex_decode(text: &str) -> Option<Vec<u8>> {
    let digit = |byte: u8| {
        char::from(byte)
            .to_digit(16)
            .and_then(|d| u8::try_from(d).ok())
    };
    let bytes = text.as_bytes();
    if !bytes.len().is_multiple_of(2) {
        return None;
    }
    bytes
        .chunks(2)
        .map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?))
        .collect()
}

/// The SHA-256 of `bytes`.
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// The SHA-256 of `bytes`, as 64 lower-case hexadecimal digits.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    hex_encode(&Sha256::digest(bytes))
}

/// The SHA-256 of the file at `path`, in lower-case hexadecimal.
///
/// # Errors
/// Returns [`PlatformError::Io`] if opening or reading `path` fails.
pub fn sha256_file(path: &Path) -> Result<String, PlatformError> {
    Ok(sha256_file_unless(path, &|| false)?.unwrap_or_default())
}

/// The SHA-256 of the file at `path` in lower-case hexadecimal, checking
/// `stop` before each 1 MiB chunk and returning `Ok(None)` as soon as `stop`
/// returns `true`.
///
/// # Errors
/// Returns [`PlatformError::Io`] if opening or reading `path` fails.
pub fn sha256_file_unless(
    path: &Path,
    stop: &dyn Fn() -> bool,
) -> Result<Option<String>, PlatformError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 20];
    loop {
        if stop() {
            return Ok(None);
        }
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(buffer.get(..read).unwrap_or_default());
    }
    Ok(Some(hex_encode(&hasher.finalize())))
}

/// Generates 32 random bytes from the OS CSPRNG and encodes them as 64
/// lower-case hexadecimal digits.
///
/// # Errors
/// Returns [`PlatformError::Random`] if the OS random source fails.
pub fn random_hex_key() -> Result<String, PlatformError> {
    use rand::TryRng as _;
    let mut bytes = [0u8; 32];
    rand::rngs::SysRng
        .try_fill_bytes(&mut bytes)
        .map_err(|error| PlatformError::Random {
            reason: error.to_string(),
        })?;
    Ok(hex_encode(&bytes))
}
