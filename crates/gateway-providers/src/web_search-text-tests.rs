use super::*;
#[test]
fn s23_9_step_4_markup_is_removed() {
    assert_eq!(cleaned("<strong>Rust</strong>acean", 100), "Rustacean");
    assert_eq!(cleaned("a <a href=\"x\">link</a> here", 100), "a link here");
    assert_eq!(cleaned("<!-- note -->kept", 100), "kept");
}

#[test]
fn s23_9_step_4_a_lone_less_than_is_not_markup() {
    assert_eq!(cleaned("1 < 2 and 3 > 2", 100), "1 < 2 and 3 > 2");
    assert_eq!(cleaned("a <b", 100), "a <b");
}

#[test]
fn s23_9_step_4_spaces_are_collapsed() {
    assert_eq!(cleaned("  one \n\t two   three  ", 100), "one two three");
}

#[test]
fn s23_9_step_4_character_references_are_decoded_after_markup() {
    // Decoded after the markup is removed, so a written tag stays as text.
    assert_eq!(cleaned("&lt;b&gt;bold&lt;/b&gt;", 100), "<b>bold</b>");
    assert_eq!(cleaned("Tom &amp; Jerry", 100), "Tom & Jerry");
}

#[test]
fn s23_9_step_4_numeric_references_are_decoded() {
    assert_eq!(cleaned("it&#39;s &#x27;x&#X27;", 100), "it's 'x'");
    assert_eq!(cleaned("&#8212;", 100), "\u{2014}");
}

#[test]
fn s23_9_step_4_named_references_are_decoded() {
    let pairs = [
        ("&amp;", "&"),
        ("&lt;", "<"),
        ("&gt;", ">"),
        ("&quot;", "\""),
        ("&apos;", "'"),
        ("&nbsp;", "\u{a0}"),
        ("&lsquo;", "\u{2018}"),
        ("&rsquo;", "\u{2019}"),
        ("&ldquo;", "\u{201c}"),
        ("&rdquo;", "\u{201d}"),
        ("&ndash;", "\u{2013}"),
        ("&mdash;", "\u{2014}"),
        ("&hellip;", "\u{2026}"),
    ];
    for (written, meant) in pairs {
        assert_eq!(cleaned(&format!("a{written}b"), 100), format!("a{meant}b"));
    }
}

#[test]
fn s23_9_step_4_unknown_or_broken_references_stay_as_written() {
    assert_eq!(cleaned("&copy; &bogus; & x", 100), "&copy; &bogus; & x");
    assert_eq!(cleaned("&amp no end", 100), "&amp no end");
    assert_eq!(
        cleaned("&#xD800; &#99999999; &#; &#x;", 100),
        "&#xD800; &#99999999; &#; &#x;"
    );
}

#[test]
fn s23_9_step_4_a_reference_is_decoded_once() {
    assert_eq!(cleaned("&amp;lt;", 100), "&lt;");
}

#[test]
fn s23_9_step_4_text_is_cut_by_characters() {
    assert_eq!(cleaned("abcdef", 4), "abcd");
    assert_eq!(cleaned("ééééé", 3), "ééé");
    assert_eq!(cleaned("abc", 3), "abc");
    // Cut with no mark added (accepted proposal of 16.26).
    assert_eq!(cleaned(&"x".repeat(600), 512).chars().count(), 512);
}

#[test]
fn s23_9_step_4_the_cut_comes_last() {
    // Markup and references do not count towards the length.
    assert_eq!(cleaned("<b>ab</b>&amp;cd", 3), "ab&");
}

#[test]
fn s23_9_step_4_many_unclosed_tags_are_cleaned_quickly() {
    // A `<` that no `>` closes: no later `<` can be closed either, so the
    // rest is kept as written in one pass (the 16.26 review).
    let raw = "<a".repeat(512 * 1024);
    let started = std::time::Instant::now();
    let out = cleaned(&raw, usize::MAX);
    assert!(
        started.elapsed() < std::time::Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(out, raw);
    assert_eq!(cleaned("<b>x</b> <a <b", 100), "x <a <b");
}

#[test]
fn s23_9_step_4_references_to_control_characters_stay_as_written() {
    // Decoding comes after the spaces are collapsed, so a decoded control
    // character (tab and newline included) would stay in the text.
    for written in [
        "&#0;", "&#x0;", "&#9;", "&#10;", "&#x1F;", "&#127;", "&#x85;", "&#x9F;",
    ] {
        assert_eq!(
            cleaned(&format!("a{written}b"), 100),
            format!("a{written}b")
        );
    }
    assert_eq!(cleaned("&#32;&#xA0;", 100), " \u{a0}");
}
