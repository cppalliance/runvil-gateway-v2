use super::Held;
use crate::chat::Ask;
use crate::chat::stream::Shape;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
fn body(stream: Option<bool>) -> Map<String, Value> {
    let mut body = Map::new();
    if let Some(stream) = stream {
        body.insert("stream".to_owned(), json!(stream));
    }
    body
}

#[test]
fn s8_2_only_a_post_that_asks_for_a_stream_on_a_route_that_streams_waits_in_a_stream() {
    let (on, off, none) = (body(Some(true)), body(Some(false)), body(None));
    assert!(Held::of(Ask::Chat(&on)).is_some());
    assert!(Held::of(Ask::Completions(&on)).is_some());
    assert!(Held::of(Ask::Post("/v1/messages", &on, Some(Shape::Messages))).is_some());
    assert!(Held::of(Ask::Chat(&off)).is_none());
    assert!(Held::of(Ask::Chat(&none)).is_none());
    // A route without a shape answers plain (S-4.10).
    assert!(Held::of(Ask::Post("/tokenize", &on, None)).is_none());
    assert!(Held::of(Ask::Get("/props")).is_none());
}
