use super::DONE;
use super::Event;
use super::Reader;
use super::written;
use serde_json::json;
fn event(name: Option<&str>, data: Option<&str>) -> Event {
    Event {
        name: name.map(str::to_owned),
        data: data.map(str::to_owned),
    }
}

/// Every event of `pieces`, read in order, then the end.
fn read(pieces: &[&[u8]]) -> Vec<Event> {
    let mut reader = Reader::default();
    let mut events = Vec::new();
    for piece in pieces {
        events.extend(reader.push(piece));
    }
    events.extend(reader.finish());
    events
}

const STREAM: &[u8] = b"event: message_start\r\ndata: {\"a\":1}\r\n\r\n: ping comment\n\nevent:  ping \rdata: x\r\rdata: one\ndata:two\ndata:  three\nid: 7\nretry: 5\n\n";

fn expected() -> Vec<Event> {
    vec![
        event(Some("message_start"), Some("{\"a\":1}")),
        event(Some("ping"), Some("x")),
        event(None, Some("one\ntwo\n three")),
    ]
}

#[test]
fn s16_23_line_ends_blank_lines_names_and_joined_data() {
    assert_eq!(read(&[STREAM]), expected());
}

#[test]
fn s16_23_the_same_events_whatever_the_chunking() {
    let bytes: Vec<&[u8]> = STREAM.chunks(1).collect();
    assert_eq!(read(&bytes), expected());
    for at in 0..STREAM.len() {
        let (a, b) = STREAM.split_at(at);
        assert_eq!(read(&[a, b]), expected(), "split at {at}");
    }
}

#[test]
fn s16_23_events_come_out_as_soon_as_their_blank_line_arrives() {
    let mut reader = Reader::default();
    assert_eq!(reader.push(b"data: 1\r"), vec![]);
    assert_eq!(reader.push(b"\n\r"), vec![event(None, Some("1"))]);
    // The `\n` after a `\r` is the same line end, not a second blank line.
    assert_eq!(reader.push(b"\ndata: 2\n"), vec![]);
    assert_eq!(reader.push(b"\n"), vec![event(None, Some("2"))]);
    assert_eq!(reader.finish(), vec![]);
}

#[test]
fn s16_23_comments_other_fields_and_empty_blocks_are_not_events() {
    let events = read(&[
        b": hi\n\nid: 1\nretry: 2\nfoo: bar\n\n\n\n\nevent: only-name\n\ndata\n\ndata:\n\n",
    ]);
    assert_eq!(
        events,
        vec![event(Some("only-name"), None), event(None, Some(""))]
    );
}

#[test]
fn s16_23_a_last_block_without_its_blank_line_is_read_at_the_end() {
    let mut reader = Reader::default();
    assert_eq!(
        reader.push(b"data: 1\n\nevent: e\ndata: 2"),
        vec![event(None, Some("1"))]
    );
    assert_eq!(reader.finish(), vec![event(Some("e"), Some("2"))]);
    assert_eq!(read(&[b"data: 3\n"]), vec![event(None, Some("3"))]);
    assert_eq!(read(&[b": only a comment"]), vec![]);
}

#[test]
fn s8_9_a_character_split_across_pieces_arrives_whole() {
    let text = "data: caf\u{e9} \u{1F600} \u{4E2D}\n\n";
    let bytes = text.as_bytes();
    for at in 0..bytes.len() {
        let (a, b) = bytes.split_at(at);
        assert_eq!(
            read(&[a, b]),
            vec![event(None, Some("caf\u{e9} \u{1F600} \u{4E2D}"))],
            "split at {at}"
        );
    }
    let pieces: Vec<&[u8]> = bytes.chunks(1).collect();
    assert_eq!(
        read(&pieces),
        vec![event(None, Some("caf\u{e9} \u{1F600} \u{4E2D}"))]
    );
}

#[test]
fn s8_9_bad_bytes_become_the_replacement_character() {
    // A byte invalid in itself, earlier in the piece, does not stop the
    // last bytes waiting for the rest of their character.
    let events = read(&[b"data: a\xFFb\xF0\x9F", b"\x98\x80\n\n"]);
    assert_eq!(events, vec![event(None, Some("a\u{FFFD}b\u{1F600}"))]);
    // A character that never ends: U+FFFD at the end of the stream.
    assert_eq!(
        read(&[b"data: x\xE2\x82"]),
        vec![event(None, Some("x\u{FFFD}"))]
    );
    // A character broken by a byte that cannot continue it.
    assert_eq!(
        read(&[b"data: \xE2\x82", b"z\n\n"]),
        vec![event(None, Some("\u{FFFD}z"))]
    );
}

#[test]
fn s16_23_events_and_the_end_marker_are_written_as_data_lines() {
    assert_eq!(
        written(&json!({"a": [1, "b"]})),
        "data: {\"a\":[1,\"b\"]}\n\n"
    );
    assert_eq!(DONE, "data: [DONE]\n\n");
}

#[test]
fn s16_23_an_empty_event_name_is_no_name() {
    assert_eq!(
        read(&[b"event:\ndata: 1\n\nevent:   \ndata: 2\n\nevent:\n\n"]),
        vec![event(None, Some("1")), event(None, Some("2"))]
    );
}
