//! S-2.12: a check's message quotes a value as written, never what a
//! `${NAME}` reference in it gives (14.2 review, finding 2).

use super::written_back;
use crate::settings::SettingsError;
use crate::settings::parse_with;
use crate::settings::unsaved_key;
use std::path::Path;
/// A value only the environment gives.
const MARKER: &str = "env-marker-7d1c0b9a8f";

#[test]
fn s2_12_a_check_message_never_shows_a_variables_value() {
    let var = |name: &str| name.starts_with("RGW_").then(|| format!("{MARKER}-{name}"));
    let text = "config-version = 0\n[server]\napi_key = \"k\"\n\
        [[endpoint]]\nid = \"${RGW_ID}\"\nprotocol = \"openai\"\nbase_url = \"https://a.example/v1\"\n\
        [[endpoint]]\nid = \"${RGW_ID}\"\nprotocol = \"openai\"\nbase_url = \"https://b.example/v1\"\n\
        [[model]]\nname = \"pre-${RGW_MODEL}-post\"\nnot_a_key = 1\n\
        [[alias]]\nname = \"${RGW_ALIAS}!\"\nmodel = \"\"\n";
    let read = parse_with(
        Path::new("s.toml"),
        text,
        &var,
        Vec::new(),
        &mut unsaved_key,
    );
    let Err(SettingsError::Invalid { problems, .. }) = read else {
        panic!("not refused: {read:?}");
    };
    let shown = format!("{:?}", problems.messages());
    assert!(!shown.contains(MARKER), "{shown}");
    for written in ["${RGW_ID}", "pre-${RGW_MODEL}-post", "${RGW_ALIAS}!"] {
        assert!(shown.contains(written), "{written} not in {shown}");
    }
}

#[test]
fn s2_12_values_are_written_back_as_their_references() {
    let used = [
        ("abc".to_owned(), "${SHORT}".to_owned()),
        ("abcdef".to_owned(), "${LONG}".to_owned()),
    ];
    // Longest first, in one pass; a reference already in the message is
    // kept as it is.
    assert_eq!(
        written_back("x abcdef abc ${abc} y", &used),
        "x ${LONG} ${SHORT} ${abc} y"
    );
}
