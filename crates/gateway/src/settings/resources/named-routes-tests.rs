//! E-1.11, E-1.12: the name in `/admin/aliases/{name}` and
//! `/admin/profiles/{name}`.

use super::decoded;
#[test]
fn e1_11_e1_12_the_name_in_the_path_is_decoded_as_a_path_piece() {
    assert_eq!(decoded("work").unwrap(), "work");
    assert_eq!(decoded("my%20work").unwrap(), "my work");
    // `+` is itself in a path (not a space, as in a form).
    assert_eq!(decoded("a+b").unwrap(), "a+b");
    assert_eq!(decoded("caf%C3%A9").unwrap(), "café");
    let error = decoded("%FF").unwrap_err();
    assert_eq!(error.status().as_u16(), 400);
    assert_eq!(error.code(), "malformed_request");
    assert_eq!(error.object()["errors"][0]["pointer"], "");
}
