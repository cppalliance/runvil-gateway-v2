//! Reading a server-sent event stream such as `GET /admin/progress`
//! over a raw socket, block by block, as Workshop's decoder splits
//! it: a block ends at a blank line, and lines end with `\n` or `\r\n`.

use std::time::Duration;

use crate::HarnessError;
use crate::http::{RawConnection, RawResponse};

/// An open event stream.
#[derive(Debug)]
pub struct EventStream {
    connection: RawConnection,
    head: RawResponse,
    /// Body bytes read but not yet split into blocks.
    buffer: Vec<u8>,
    /// Whether the body has ended.
    ended: bool,
}

impl EventStream {
    /// Sends `GET <path> HTTP/1.1` with `Host: 127.0.0.1:<port>` and
    /// `headers` (each `Name: value`) and reads the response head. A
    /// response that is not a chunked stream has its body read whole.
    ///
    /// # Errors
    ///
    /// When the connection or the head fails.
    pub fn open(port: u16, path: &str, headers: &[&str]) -> Result<Self, HarnessError> {
        let mut connection = RawConnection::open(port)?;
        let mut text = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n");
        for header in headers {
            text.push_str(header);
            text.push_str("\r\n");
        }
        text.push_str("\r\n");
        connection.send(&text)?;
        Self::read(connection)
    }

    /// Sends a JSON `POST` as [`crate::http::send_post`] does and reads the
    /// response head. A response that is not a chunked stream (an error
    /// answer, say) has its body read whole.
    ///
    /// # Errors
    ///
    /// When the connection or the head fails.
    pub fn post(port: u16, path: &str, headers: &[&str], body: &str) -> Result<Self, HarnessError> {
        Self::read(crate::http::send_post(port, path, headers, body)?)
    }

    /// Reads the response head on `connection`.
    fn read(mut connection: RawConnection) -> Result<Self, HarnessError> {
        let mut head = connection.read_head()?;
        let chunked = head
            .header("transfer-encoding")
            .is_some_and(|value| value.eq_ignore_ascii_case("chunked"));
        if !chunked {
            let length: usize = head
                .header("content-length")
                .and_then(|value| value.parse().ok())
                .ok_or_else(|| {
                    HarnessError::Protocol(format!(
                        "neither chunked nor Content-Length: {:?}",
                        head.headers
                    ))
                })?;
            head.body = connection.take(length)?;
        }
        Ok(Self {
            connection,
            head,
            buffer: Vec::new(),
            ended: !chunked,
        })
    }

    /// The response head (with the whole body when it was not a stream).
    #[must_use]
    pub fn head(&self) -> &RawResponse {
        &self.head
    }

    /// The next block, without the blank line that ends it, waiting at
    /// most `timeout` for each read; `None` once the stream has ended
    /// (an unfinished last block is dropped, as Workshop drops it).
    ///
    /// # Errors
    ///
    /// When a read fails or times out, or the chunks are badly framed.
    pub fn next_block(&mut self, timeout: Duration) -> Result<Option<String>, HarnessError> {
        self.connection.set_read_timeout(timeout)?;
        loop {
            if let Some((block, used)) = split_block(&self.buffer) {
                self.buffer.drain(..used);
                return Ok(Some(block));
            }
            if self.ended {
                return Ok(None);
            }
            match self.connection.read_chunk()? {
                Some(chunk) => self.buffer.extend_from_slice(&chunk),
                None => self.ended = true,
            }
        }
    }
}

/// The first block in `bytes` and how many bytes it used with its blank
/// line, if a whole block is there.
fn split_block(bytes: &[u8]) -> Option<(String, usize)> {
    let mut start = 0;
    loop {
        let rest = bytes.get(start..)?;
        let length = rest.iter().position(|&byte| byte == b'\n')?;
        let line = rest[..length]
            .strip_suffix(b"\r")
            .unwrap_or(&rest[..length]);
        if line.is_empty() {
            let block = bytes[..start]
                .strip_suffix(b"\n")
                .unwrap_or(&bytes[..start]);
            let block = block.strip_suffix(b"\r").unwrap_or(block);
            return Some((
                String::from_utf8_lossy(block).into_owned(),
                start + length + 1,
            ));
        }
        start += length + 1;
    }
}

#[cfg(test)]
mod tests {
    use super::split_block;

    #[test]
    fn blocks_end_at_a_blank_line_with_either_line_ending() {
        assert_eq!(
            split_block(b"data: 1\n\nrest"),
            Some(("data: 1".to_owned(), 9))
        );
        assert_eq!(
            split_block(b": heartbeat\r\n\r\n"),
            Some((": heartbeat".to_owned(), 15))
        );
        assert_eq!(split_block(b"a\nb\n\n"), Some(("a\nb".to_owned(), 5)));
        assert_eq!(split_block(b"data: 1\n"), None);
        assert_eq!(split_block(b""), None);
    }
}
