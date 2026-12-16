use super::hint;
#[test]
fn s2_12_hint_is_3_chars_ellipsis_last_4_over_10_else_dots() {
    assert_eq!(
        hint(Some("sk-123456789")).as_deref(),
        Some("sk-\u{2026}6789")
    );
    // Exactly 10 characters is not over 10.
    assert_eq!(
        hint(Some("0123456789")).as_deref(),
        Some("\u{2022}\u{2022}\u{2022}\u{2022}")
    );
    assert_eq!(
        hint(Some("short")).as_deref(),
        Some("\u{2022}\u{2022}\u{2022}\u{2022}")
    );
    // Characters, not bytes.
    assert_eq!(
        hint(Some("ééééééééééé")).as_deref(),
        Some("ééé\u{2026}éééé")
    );
    assert_eq!(hint(None), None);
    assert_eq!(hint(Some("")), None);
}
