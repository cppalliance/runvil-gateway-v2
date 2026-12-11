//! The cursor of a log read (S-21.6, S-21.7; decision 573): `c1.` then
//! hexadecimal digits of this run's random tag, the file's creation time,
//! the place in the file and the source id. Callers treat it as opaque.
//! A cursor another run made (or not a cursor at all) is `cursor_stale`,
//! one made for another file `rotated`, one past the file's end
//! `truncated`.

use crate::log::digest::hex_decode;
use crate::log::digest::hex_encode;
use schemars::JsonSchema;
use serde::Serialize;
/// The start of every cursor.
const PREFIX: &str = "c1.";

/// Why a read starts again from the end of the log (S-21.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Reset {
    /// No cursor was sent.
    Initial,
    /// Not a cursor this Gateway made.
    CursorStale,
    /// A cursor made for another file.
    Rotated,
    /// A cursor pointing past the file's end.
    Truncated,
}

/// What a cursor names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Cursor {
    /// The run's tag.
    pub(crate) tag: u64,
    /// The file's creation time, in nanoseconds since 1970 (0 when not
    /// known).
    pub(crate) created: u64,
    /// The place in the file: the byte after the last line returned.
    pub(crate) place: u64,
    /// The source id.
    pub(crate) source: String,
}

impl Cursor {
    /// The cursor as sent.
    pub(crate) fn text(&self) -> String {
        format!(
            "{PREFIX}{:016x}{:016x}{:016x}{}",
            self.tag,
            self.created,
            self.place,
            hex_encode(self.source.as_bytes())
        )
    }

    /// The cursor `text` names, if it is one.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let hex = text.strip_prefix(PREFIX)?;
        if hex.len() < 48 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let number = |at: usize| u64::from_str_radix(hex.get(at..at + 16)?, 16).ok();
        let source = hex_decode(hex.get(48..)?)?;
        Some(Self {
            tag: number(0)?,
            created: number(16)?,
            place: number(32)?,
            source: String::from_utf8(source).ok()?,
        })
    }
}

/// Where a read with `sent` goes on from in the file `wanted` names
/// (`size` bytes now), or why it starts again.
pub(crate) fn fit(sent: Option<&str>, wanted: &Cursor, size: u64) -> Result<u64, Reset> {
    let Some(sent) = sent else {
        return Err(Reset::Initial);
    };
    let cursor = Cursor::parse(sent).ok_or(Reset::CursorStale)?;
    if cursor.tag != wanted.tag {
        return Err(Reset::CursorStale);
    }
    if cursor.source != wanted.source || cursor.created != wanted.created {
        return Err(Reset::Rotated);
    }
    if cursor.place > size {
        return Err(Reset::Truncated);
    }
    Ok(cursor.place)
}
