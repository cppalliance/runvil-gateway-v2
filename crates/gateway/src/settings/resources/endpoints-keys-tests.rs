//! S-16.26, S-2.12, S-2.14: a connection's key as `status` and `hint`.

use super::of;
use crate::settings::store::Saved;
use crate::settings::view::Status;
#[test]
fn s16_26_s2_12_s2_14_a_key_shows_only_as_its_status_and_hint() {
    let table: toml::Table = toml::from_str(
        "[[endpoint]]\nid = \"file\"\napi_key = \"sk-file-key-12345\"\n\n\
         [[endpoint]]\nid = \"named\"\napi_key = \"${NAMED_KEY}\"\n\n\
         [[endpoint]]\nid = \"unset\"\napi_key = \"${UNSET_KEY}\"\n\n\
         [[endpoint]]\nid = \"saved\"\n\n[[endpoint]]\nid = \"none\"\napi_key = \"  \"\n\n\
         [[endpoint]]\nid = \"blank\"\napi_key = \" \"\n\n\
         [[endpoint]]\nid = \"unresolved\"\napi_key = \"${UNSET_KEY}\"\n",
    )
    .unwrap();
    let saved = Saved::for_tests(&[
        ("endpoint.saved.api_key", "sk-saved-key-9999"),
        ("endpoint.blank.api_key", "sk-saved-blank-1111"),
        ("endpoint.unresolved.api_key", "sk-saved-unset-2222"),
    ]);
    let var = |name: &str| (name == "NAMED_KEY").then(|| "short".to_owned());
    let dots = "\u{2022}\u{2022}\u{2022}\u{2022}".to_owned();
    assert_eq!(
        of(&table, &saved, "file", &var),
        (Status::Set, Some("sk-\u{2026}2345".to_owned()))
    );
    assert_eq!(of(&table, &saved, "named", &var), (Status::Set, Some(dots)));
    assert_eq!(of(&table, &saved, "unset", &var), (Status::Missing, None));
    assert_eq!(
        of(&table, &saved, "saved", &var),
        (Status::Set, Some("sk-\u{2026}9999".to_owned()))
    );
    assert_eq!(of(&table, &saved, "none", &var), (Status::Missing, None));
    assert_eq!(of(&table, &saved, "absent", &var), (Status::Missing, None));
    // A blank or unresolved key in the file falls through to the saved
    // one, as chats do (S-2.2).
    assert_eq!(
        of(&table, &saved, "blank", &var),
        (Status::Set, Some("sk-…1111".to_owned()))
    );
    assert_eq!(
        of(&table, &saved, "unresolved", &var),
        (Status::Set, Some("sk-…2222".to_owned()))
    );
}
