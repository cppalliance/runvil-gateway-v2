//! Reading an event stream's text (C-4.2): splitting it into its events,
//! each ended by a blank line (`\n\n` or `\r\n\r\n`), and reading an
//! event's data.

/// Splits bytes into events.
#[derive(Debug, Default)]
pub(super) struct Splitter {
    pending: Vec<u8>,
    delimiter: Delimiter,
}

impl Splitter {
    /// Adds `bytes`; the events now whole, each with its blank line.
    pub(super) fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut events = Vec::new();
        for &byte in bytes {
            self.pending.push(byte);
            if self.delimiter.push(byte) {
                events.push(std::mem::take(&mut self.pending));
            }
        }
        events
    }

    /// Whether nothing is held.
    pub(super) fn is_empty(&self) -> bool {
        self.pending.is_empty()
    }

    /// Takes what is held.
    pub(super) fn take(&mut self) -> Vec<u8> {
        self.delimiter = Delimiter::default();
        std::mem::take(&mut self.pending)
    }
}

/// A constant amount of work per byte, even when a peer fragments a long
/// event one byte at a time. Only line endings affect delimiter recognition.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Delimiter(u32);

impl Delimiter {
    fn push(&mut self, byte: u8) -> bool {
        let ending = match byte {
            b'\r' | b'\n' => u32::from(byte),
            _ => 0,
        };
        self.0 = (self.0 << 8) | ending;
        if self.0 & 0xffff == u32::from(u16::from_be_bytes(*b"\n\n"))
            || self.0 == u32::from_be_bytes(*b"\r\n\r\n")
        {
            self.0 = 0;
            true
        } else {
            false
        }
    }
}

/// The data of `event`: its `data:` lines' values joined by line breaks;
/// `None` when it has none.
pub(super) fn data(event: &[u8]) -> Option<String> {
    let text = String::from_utf8_lossy(event);
    let lines: Vec<&str> = text
        .lines()
        .filter_map(|line| line.strip_prefix("data:"))
        .map(|value| value.strip_prefix(' ').unwrap_or(value))
        .collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

#[cfg(test)]
#[path = "sse-tests.rs"]
mod tests;

#[cfg(test)]
#[path = "sse-tests-formal.rs"]
mod formal_tests;
