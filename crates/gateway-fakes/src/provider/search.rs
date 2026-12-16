//! The fake provider's web search: `GET <any>/web/search`, as
//! the Gateway asks Brave Search (S-23.9 step 3).
//!
//! It answers `{"web": {"results": [...]}}` with the results the test
//! chose ([`SearchConfig`]), each any JSON the test likes; [`brave_result`]
//! builds one with the field names Brave documents. As Brave does, a
//! result's `extra_snippets` is sent only when the search asks with
//! `extra_snippets=true`. A `count` above 20 is refused, as
//! Brave refuses it, with 422; the refusal's body is the fake's own shape.

use std::convert::Infallible;
use std::io;
use std::time::Duration;

use axum::body::{Body, Bytes};
use axum::response::Response;
use futures_util::stream::{self, StreamExt as _};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::http::{Received, answer as plain_answer, json as json_answer};

/// The most results Brave lets a search ask for.
const MOST: u64 = 20;

/// What `GET <any>/web/search` answers.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SearchConfig {
    /// The results, in order, in `web.results`.
    pub results: Vec<Value>,
    /// Answer 200 with 9 MiB of spaces, no length, and never end it.
    pub oversized: bool,
    /// Answer 200 promising 100 bytes, send 7, then drop the connection.
    pub breaks_off: bool,
}

/// One web result in Brave's shape, with the field names Brave's web search
/// documentation page gives (the page S-23.9 links):
/// `title`, `url`, `description` and `extra_snippets`. A test adds
/// Brave's `age` and `profile` (`{"name":...}`) itself when it wants them.
#[must_use]
pub fn brave_result(url: &str, title: &str, description: &str, extra_snippets: &[&str]) -> Value {
    json!({
        "title": title,
        "url": url,
        "description": description,
        "extra_snippets": extra_snippets,
    })
}

/// One MiB.
const MIB: usize = 1024 * 1024;

/// Whether `received` is a web search.
pub(super) fn asked(received: &Received) -> bool {
    received.method == "GET" && received.path.ends_with("/web/search")
}

/// The answer to the web search `received`.
pub(super) fn answer(config: &SearchConfig, received: &Received) -> Response {
    if config.oversized {
        let pieces =
            stream::iter((0..9).map(|_| Ok::<_, Infallible>(Bytes::from(vec![b' '; MIB]))));
        let body = Body::from_stream(pieces.chain(stream::pending()));
        return plain_answer(200, &[("content-type", "application/json")], body);
    }
    if config.breaks_off {
        // A pause first, so the head and the first piece go out before the
        // connection is dropped.
        let pieces =
            stream::iter([Ok(Bytes::from_static(b"{\"web\":"))]).chain(stream::once(async {
                tokio::time::sleep(Duration::from_millis(200)).await;
                Err(io::Error::other("fake-provider: broken off"))
            }));
        return plain_answer(
            200,
            &[
                ("content-type", "application/json"),
                ("content-length", "100"),
            ],
            Body::from_stream(pieces),
        );
    }
    let count = received
        .query_value("count")
        .and_then(|count| count.parse::<u64>().ok());
    if count.is_some_and(|count| count > MOST) {
        return json_answer(
            422,
            &json!({"error": {"message": format!("fake-provider: count must be at most {MOST}")}}),
        );
    }
    let snippets = received.query_value("extra_snippets") == Some("true");
    let results: Vec<Value> = config
        .results
        .iter()
        .cloned()
        .map(|mut result| {
            if !snippets && let Some(fields) = result.as_object_mut() {
                fields.remove("extra_snippets");
            }
            result
        })
        .collect();
    json_answer(200, &json!({"web": {"results": results}}))
}
