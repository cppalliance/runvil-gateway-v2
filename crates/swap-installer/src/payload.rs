//! The Gateway carried at the end of the installer's own file,
//! and the mark a new Gateway is told by.
//!
//! The file is the installer program, then the Gateway's bytes, then a
//! footer: when the file was made (8 bytes, seconds since 1970 UTC, little
//! endian; the date in the question), the Gateway's SHA-256 (32 bytes), its
//! length (8 bytes, little endian) and [`END`] (16 bytes). Tests make installers carrying any
//! stand-in file this way, so the release Gateway is never built by a test.

use std::path::Path;

use sha2::{Digest as _, Sha256};
use time::OffsetDateTime;

/// The last 16 bytes of an installer carrying a Gateway (this footer's
/// format; 16.30's, without the date, ended `GW01`).
pub const END: [u8; 16] = *b"RUNVIL-SWAP-GW02";

/// The footer's length: the date, checksum, length and [`END`].
pub const FOOTER: usize = 8 + 32 + 8 + 16;

/// The fixed text every new Gateway carries (the same text is in
/// `crates/gateway/src/main.rs`): a Gateway file holding it is a new
/// Gateway, one without it Workshop's own. Never found by running a file.
pub const MARK: &[u8] = b"runvil-gateway-v2 swap mark 5f0c9e2a-8b14-4d6e-a3c7-91d2e6b04f38";

/// The Gateway inside the installer, checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    bytes: Vec<u8>,
    sha256: [u8; 32],
    made: OffsetDateTime,
}

impl Payload {
    /// The Gateway's bytes.
    #[must_use]
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// Their SHA-256.
    #[must_use]
    pub fn sha256(&self) -> [u8; 32] {
        self.sha256
    }

    /// When the installer's file was made, with the Gateway inside.
    #[must_use]
    pub fn made(&self) -> OffsetDateTime {
        self.made
    }
}

/// Why the installer's file was refused; the person is told only that it
/// is damaged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Damaged(pub String);

/// Reads and checks the Gateway at the end of the file `installer`.
///
/// # Errors
///
/// When the file cannot be read or fails [`parse`].
pub fn read(installer: &Path) -> Result<Payload, Damaged> {
    let file = std::fs::read(installer)
        .map_err(|error| Damaged(format!("{} cannot be read: {error}", installer.display())))?;
    parse(&file)
}

/// Checks the Gateway at the end of `file`.
///
/// # Errors
///
/// When there is no footer, the length does not fit, the checksum does not
/// match, or the Gateway does not carry [`MARK`].
pub fn parse(file: &[u8]) -> Result<Payload, Damaged> {
    let Some(body_end) = file.len().checked_sub(FOOTER) else {
        return Err(Damaged(
            "the file is too short to carry a Gateway".to_owned(),
        ));
    };
    let footer = &file[body_end..];
    if footer[48..] != END {
        return Err(Damaged("the file carries no Gateway".to_owned()));
    }
    let mut made = [0; 8];
    made.copy_from_slice(&footer[..8]);
    let made = OffsetDateTime::from_unix_timestamp(i64::from_le_bytes(made))
        .map_err(|_| Damaged("the date the file was made does not fit".to_owned()))?;
    let mut sha256 = [0; 32];
    sha256.copy_from_slice(&footer[8..40]);
    let mut length = [0; 8];
    length.copy_from_slice(&footer[40..48]);
    let start = usize::try_from(u64::from_le_bytes(length))
        .ok()
        .and_then(|length| body_end.checked_sub(length))
        .ok_or_else(|| Damaged("the Gateway's length does not fit the file".to_owned()))?;
    let bytes = &file[start..body_end];
    if self::sha256(bytes) != sha256 {
        return Err(Damaged(
            "the Gateway does not match its checksum".to_owned(),
        ));
    }
    if !carries_mark(bytes) {
        return Err(Damaged(
            "the Gateway does not carry the new Gateway's mark".to_owned(),
        ));
    }
    Ok(Payload {
        bytes: bytes.to_vec(),
        sha256,
        made,
    })
}

/// `installer` with `gateway` and its footer added to its end, the file
/// made at `made`.
#[must_use]
pub fn append(installer: &[u8], gateway: &[u8], made: OffsetDateTime) -> Vec<u8> {
    let mut file = Vec::with_capacity(installer.len() + gateway.len() + FOOTER);
    file.extend_from_slice(installer);
    file.extend_from_slice(gateway);
    file.extend_from_slice(&made.unix_timestamp().to_le_bytes());
    file.extend_from_slice(&sha256(gateway));
    file.extend_from_slice(&(gateway.len() as u64).to_le_bytes());
    file.extend_from_slice(&END);
    file
}

/// The SHA-256 of `bytes`.
#[must_use]
pub fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Whether `bytes` hold [`MARK`].
#[must_use]
pub fn carries_mark(bytes: &[u8]) -> bool {
    bytes.windows(MARK.len()).any(|window| window == MARK)
}
