//! A raw HTTP/1 client over a plain socket, like Workshop's discovery code:
//! requests are written byte for byte, and each response must be
//! framed by `Content-Length`, never chunked, with a head of at most 16 KiB
//! and a body of at most 64 KiB.

use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::Duration;

use crate::HarnessError;

/// The largest response head Workshop reads.
pub const HEAD_LIMIT: usize = 16 * 1024;
/// The largest response body Workshop reads.
pub const BODY_LIMIT: usize = 64 * 1024;
/// The largest page file the tests read ([`request_within`]): Workshop's
/// panel and browsers read the page's files without C-2.2's limit.
pub const PAGE_FILE_LIMIT: usize = 4 * 1024 * 1024;

/// How long a read or write may take before the test fails.
const IO_TIMEOUT: Duration = Duration::from_secs(10);

/// One response, as read from the socket.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawResponse {
    /// The status line, such as `HTTP/1.1 200 OK`.
    pub status_line: String,
    /// The status code.
    pub status: u16,
    /// The headers, names in lower case, in order.
    pub headers: Vec<(String, String)>,
    /// The body.
    pub body: Vec<u8>,
}

impl RawResponse {
    /// The first header named `name` (any letter case).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        let name = name.to_ascii_lowercase();
        self.headers
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.as_str())
    }

    /// The body as text.
    #[must_use]
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    /// The body as JSON.
    ///
    /// # Errors
    ///
    /// When the body is not JSON.
    pub fn json(&self) -> Result<serde_json::Value, HarnessError> {
        serde_json::from_slice(&self.body).map_err(|error| {
            HarnessError::Protocol(format!("the body is not JSON ({error}): {}", self.text()))
        })
    }
}

/// One TCP connection to `127.0.0.1:<port>`.
#[derive(Debug)]
pub struct RawConnection {
    stream: TcpStream,
    /// Bytes read past the end of the last response.
    pending: Vec<u8>,
}

impl RawConnection {
    /// Connects to `127.0.0.1:port`.
    ///
    /// # Errors
    ///
    /// When the connection fails.
    pub fn open(port: u16) -> Result<Self, HarnessError> {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let io = |source| HarnessError::Io {
            action: "connect to",
            path: address.to_string().into(),
            source,
        };
        let stream = TcpStream::connect_timeout(&address, IO_TIMEOUT).map_err(io)?;
        stream.set_read_timeout(Some(IO_TIMEOUT)).map_err(io)?;
        stream.set_write_timeout(Some(IO_TIMEOUT)).map_err(io)?;
        Ok(Self {
            stream,
            pending: Vec::new(),
        })
    }

    /// Writes `request` as it is.
    ///
    /// # Errors
    ///
    /// When the write fails.
    pub fn send(&mut self, request: &str) -> Result<(), HarnessError> {
        self.stream
            .write_all(request.as_bytes())
            .map_err(|source| HarnessError::Io {
                action: "send a request to",
                path: "the Gateway".into(),
                source,
            })
    }

    /// Reads more bytes into `pending`; `false` at the end of the stream.
    fn fill(&mut self) -> Result<bool, HarnessError> {
        let mut chunk = [0u8; 4096];
        let read = self
            .stream
            .read(&mut chunk)
            .map_err(|source| HarnessError::Io {
                action: "read a response from",
                path: "the Gateway".into(),
                source,
            })?;
        self.pending.extend_from_slice(&chunk[..read]);
        Ok(read > 0)
    }

    /// Reads one response, which must be framed by `Content-Length`.
    ///
    /// # Errors
    ///
    /// When the connection ends early, or the response breaks C-2.2's
    /// framing rules.
    pub fn read_response(&mut self) -> Result<RawResponse, HarnessError> {
        self.read_response_within(BODY_LIMIT)
    }

    /// [`Self::read_response`] with a body of at most `limit` bytes.
    ///
    /// # Errors
    ///
    /// As [`Self::read_response`].
    pub fn read_response_within(&mut self, limit: usize) -> Result<RawResponse, HarnessError> {
        let mut response = self.read_head()?;
        if response.header("transfer-encoding").is_some() {
            return Err(protocol("the response uses Transfer-Encoding"));
        }
        let length: usize = response
            .header("content-length")
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| protocol(&format!("no Content-Length in {:?}", response.headers)))?;
        if length > limit {
            return Err(protocol(&format!(
                "the response body is over {} KiB",
                limit / 1024
            )));
        }
        response.body = self.take(length)?;
        Ok(response)
    }

    /// Reads one response head of at most 16 KiB, leaving its body unread.
    /// The returned response's body is empty.
    ///
    /// # Errors
    ///
    /// When the connection ends early, or the head is too long or has no
    /// status code.
    pub fn read_head(&mut self) -> Result<RawResponse, HarnessError> {
        let head_end = loop {
            if let Some(end) = self.pending.windows(4).position(|w| w == b"\r\n\r\n") {
                break end;
            }
            if self.pending.len() > HEAD_LIMIT {
                return Err(protocol("the response head is over 16 KiB"));
            }
            if !self.fill()? {
                return Err(protocol("the connection ended before a response head"));
            }
        };
        if head_end + 4 > HEAD_LIMIT {
            return Err(protocol("the response head is over 16 KiB"));
        }
        let head = String::from_utf8_lossy(&self.pending[..head_end]).into_owned();
        self.pending.drain(..head_end + 4);
        let mut lines = head.split("\r\n");
        let status_line = lines.next().unwrap_or_default().to_owned();
        let status = status_line
            .split(' ')
            .nth(1)
            .and_then(|code| code.parse().ok())
            .ok_or_else(|| protocol(&format!("bad status line {status_line:?}")))?;
        let headers = lines
            .filter_map(|line| line.split_once(':'))
            .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
            .collect();
        Ok(RawResponse {
            status_line,
            status,
            headers,
            body: Vec::new(),
        })
    }

    /// Reads one chunk of a `Transfer-Encoding: chunked` body, after
    /// [`RawConnection::read_head`]; `None` for the last (empty) chunk.
    ///
    /// # Errors
    ///
    /// When the connection ends early or the chunk is badly framed.
    pub fn read_chunk(&mut self) -> Result<Option<Vec<u8>>, HarnessError> {
        let size_line = self.take_line()?;
        let size = size_line.split(';').next().unwrap_or_default().trim();
        let size = usize::from_str_radix(size, 16)
            .map_err(|_| protocol(&format!("bad chunk size line {size_line:?}")))?;
        if size == 0 {
            // The trailer, then its blank line.
            while !self.take_line()?.is_empty() {}
            return Ok(None);
        }
        let chunk = self.take(size)?;
        if !self.take_line()?.is_empty() {
            return Err(protocol("a chunk did not end with CRLF"));
        }
        Ok(Some(chunk))
    }

    /// Sets how long a read may wait (10 seconds unless changed).
    ///
    /// # Errors
    ///
    /// When the socket refuses it.
    pub fn set_read_timeout(&mut self, timeout: Duration) -> Result<(), HarnessError> {
        self.stream
            .set_read_timeout(Some(timeout))
            .map_err(|source| HarnessError::Io {
                action: "set the read timeout of",
                path: "the connection".into(),
                source,
            })
    }

    /// Takes `length` bytes, reading more as needed (a body framed by
    /// `Content-Length`, after [`RawConnection::read_head`]).
    ///
    /// # Errors
    ///
    /// When the connection ends first.
    pub fn take(&mut self, length: usize) -> Result<Vec<u8>, HarnessError> {
        while self.pending.len() < length {
            if !self.fill()? {
                return Err(protocol("the connection ended inside the body"));
            }
        }
        Ok(self.pending.drain(..length).collect())
    }

    /// Takes one CRLF-ended line, without its CRLF.
    fn take_line(&mut self) -> Result<String, HarnessError> {
        loop {
            if let Some(end) = self.pending.windows(2).position(|w| w == b"\r\n") {
                let line = String::from_utf8_lossy(&self.pending[..end]).into_owned();
                self.pending.drain(..end + 2);
                return Ok(line);
            }
            if !self.fill()? {
                return Err(protocol("the connection ended inside a chunked body"));
            }
        }
    }

    /// Whether the Gateway closed the connection with nothing more to read.
    ///
    /// # Errors
    ///
    /// When reading fails other than by the connection ending.
    pub fn is_closed(&mut self) -> Result<bool, HarnessError> {
        Ok(self.pending.is_empty() && !self.fill()?)
    }
}

fn protocol(what: &str) -> HarnessError {
    HarnessError::Protocol(what.to_owned())
}

/// Sends `text` on a new connection, as it is, and reads one response.
///
/// # Errors
///
/// As [`RawConnection::open`] and [`RawConnection::read_response`].
pub fn exchange(port: u16, text: &str) -> Result<RawResponse, HarnessError> {
    let mut connection = RawConnection::open(port)?;
    connection.send(text)?;
    connection.read_response()
}

/// Sends one `HTTP/1.1` request with `Connection: close` and `Host:
/// 127.0.0.1:<port>`, plus `headers` (each `Name: value`), and reads the
/// response.
///
/// # Errors
///
/// As [`RawConnection::open`] and [`RawConnection::read_response`].
pub fn request(
    port: u16,
    method: &str,
    path: &str,
    headers: &[&str],
) -> Result<RawResponse, HarnessError> {
    request_within(port, method, path, headers, BODY_LIMIT)
}

/// [`request`] reading a body of at most `limit` bytes, for the page's
/// files ([`PAGE_FILE_LIMIT`]).
///
/// # Errors
///
/// As [`request`].
pub fn request_within(
    port: u16,
    method: &str,
    path: &str,
    headers: &[&str],
    limit: usize,
) -> Result<RawResponse, HarnessError> {
    let mut connection = RawConnection::open(port)?;
    let mut text =
        format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    connection.send(&text)?;
    connection.read_response_within(limit)
}

/// Sends one `HTTP/1.1` `POST` with `Connection: close`, `Host:
/// 127.0.0.1:<port>`, `Content-Type: application/json`, its
/// `Content-Length`, `headers` (each `Name: value`) and `body`; the
/// connection, with nothing read yet.
///
/// # Errors
///
/// As [`RawConnection::open`] and [`RawConnection::send`].
pub fn send_post(
    port: u16,
    path: &str,
    headers: &[&str],
    body: &str,
) -> Result<RawConnection, HarnessError> {
    let mut connection = RawConnection::open(port)?;
    let mut text = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\
         Content-Type: application/json\r\nContent-Length: {}\r\n",
        body.len()
    );
    for header in headers {
        text.push_str(header);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    text.push_str(body);
    connection.send(&text)?;
    Ok(connection)
}

/// [`send_post`], then reads the response, which must be framed by
/// `Content-Length`.
///
/// # Errors
///
/// As [`send_post`] and [`RawConnection::read_response`].
pub fn post(
    port: u16,
    path: &str,
    headers: &[&str],
    body: &str,
) -> Result<RawResponse, HarnessError> {
    send_post(port, path, headers, body)?.read_response()
}

/// Sends `POST /shutdown` byte for byte as Workshop's discovery code does:
/// `HTTP/1.0`, `Host: 127.0.0.1:<port>`, and
/// `Authorization: Bearer <key>` when `key` is given, with no body; and
/// reads the answer.
///
/// # Errors
///
/// As [`exchange`].
pub fn post_shutdown(port: u16, key: Option<&str>) -> Result<RawResponse, HarnessError> {
    let mut text = format!("POST /shutdown HTTP/1.0\r\nHost: 127.0.0.1:{port}\r\n");
    if let Some(key) = key {
        text.push_str("Authorization: Bearer ");
        text.push_str(key);
        text.push_str("\r\n");
    }
    text.push_str("\r\n");
    exchange(port, &text)
}
