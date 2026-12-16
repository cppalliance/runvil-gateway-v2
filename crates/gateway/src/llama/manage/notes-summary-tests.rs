use super::*;
#[test]
fn s13_29_summary_is_first_line_as_plain_text() {
    let notes = "\n  ** server : add `--foo`  [option](https://github.com/ggml-org/llama.cpp/pull/1)\t now **\nsecond line\n";
    assert_eq!(first_line(notes), Some(notes.lines().nth(1).unwrap_or("")));
    assert_eq!(
        summary(first_line(notes).unwrap_or("")),
        "server : add --foo option now"
    );
    assert_eq!(first_line(" \n\t\n"), None);
    assert_eq!(summary("[a](b) and [c]"), "a and [c]");
}

#[test]
fn s13_30_only_github_links_are_links_and_text_stays_json() {
    let line = "<script>x</script> [PR](https://github.com/ggml-org/llama.cpp/pull/2) [bad](https://evil.example/x) [also](http://github.com/x) see https://github.com/ggml-org/llama.cpp/issues/3.";
    let found = links(line);
    assert_eq!(
        found,
        vec![
            Link {
                label: "PR".to_owned(),
                url: "https://github.com/ggml-org/llama.cpp/pull/2".to_owned(),
            },
            Link {
                label: "https://github.com/ggml-org/llama.cpp/issues/3".to_owned(),
                url: "https://github.com/ggml-org/llama.cpp/issues/3".to_owned(),
            },
        ]
    );
    // The script stays text in the summary; other links become their label.
    assert_eq!(
        summary(line),
        "<script>x</script> PR bad also see https://github.com/ggml-org/llama.cpp/issues/3."
    );
    assert!(is_github("https://github.com/ggml-org"));
    assert!(!is_github("https://github.com.evil.example/"));
    assert!(!is_github("https://GITHUB.com/x"));
}

#[test]
fn s13_29_summary_of_a_long_unfinished_line_is_quick() {
    // One pass over the line: four million `[` with no `](...)` after.
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let line = "[".repeat(4_000_000);
        let _ = send.send((summary(&line).len(), links(&line).len()));
    });
    let done = receive.recv_timeout(std::time::Duration::from_secs(2));
    // Cut at 500 characters: 499 `[` and the three bytes of `…`.
    assert_eq!(done, Ok((502, 0)));
    // Links still read as before around unfinished ones.
    assert_eq!(summary("[a] [[b](u) [c](d"), "[a] [b [c](d");
    assert_eq!(summary("x [a]b [c](u)"), "x [a]b c");
}

#[test]
fn s13_29_a_summary_is_cut_at_500_characters_ending_with_an_ellipsis() {
    // Decision 346 (the owner's answer to 214): at most 500 characters,
    // counted as Unicode characters, never cut inside one; a cut summary
    // ends with `…`, which counts as one of the 500.
    let exact = "é".repeat(SUMMARY_CHARACTERS);
    assert_eq!(summary(&exact), exact);
    let long = format!("{exact}x");
    let cut = summary(&long);
    assert_eq!(cut.chars().count(), SUMMARY_CHARACTERS);
    assert_eq!(cut, format!("{}…", "é".repeat(SUMMARY_CHARACTERS - 1)));
    // Characters of four bytes are kept whole.
    let wide = "🦙".repeat(600);
    assert_eq!(summary(&wide), format!("{}…", "🦙".repeat(499)));
    // Counted after the markup is stripped, links made their labels and
    // white space made single; no space is left before the `…`.
    let marked = format!(
        "**{}** [{}](https://github.com/x) tail",
        "a".repeat(400),
        "b".repeat(98)
    );
    assert_eq!(
        summary(&marked),
        format!("{} {}…", "a".repeat(400), "b".repeat(98))
    );
    let spaced = format!("{} tail", "a".repeat(498));
    assert_eq!(summary(&spaced), format!("{}…", "a".repeat(498)));
    // A short summary is unchanged.
    assert_eq!(summary("short"), "short");
}

#[test]
fn s13_30_links_come_only_from_the_part_of_a_cut_summary_kept() {
    // 12.12 review: after the 500-character cut, a link whose text was cut
    // off is not listed.
    let urls =
        |line: &str| -> Vec<String> { links(line).into_iter().map(|link| link.url).collect() };
    let line = format!(
        "[early](https://github.com/a/1) {} https://github.com/a/2 [late](https://github.com/a/3)",
        "x".repeat(600)
    );
    assert_eq!(urls(&line), ["https://github.com/a/1"]);
    // An address that the cut goes through is left out; one wholly before
    // it is kept.
    let through = format!("{} https://github.com/a/4", "y".repeat(480));
    assert!(urls(&through).is_empty());
    let before = format!(
        "{} https://github.com/a/5 {}",
        "y".repeat(470),
        "z".repeat(100)
    );
    assert_eq!(urls(&before), ["https://github.com/a/5"]);
    // Counted as the summary counts: markup stripped, white space single.
    let marked = format!(
        "{}{} [l](https://github.com/a/6)",
        "**`".repeat(1_000),
        "w".repeat(400)
    );
    assert_eq!(urls(&marked), ["https://github.com/a/6"]);
    // A summary that is not cut keeps every link.
    let short = format!("{} https://github.com/a/7", "s".repeat(477));
    assert_eq!(urls(&short), ["https://github.com/a/7"]);
}

#[test]
fn s13_29_summary_never_keeps_the_markup_it_strips() {
    assert_eq!(summary("a*`*b"), "ab");
    assert_eq!(summary("a`**`*b c***`*d"), "a*b cd");
}

#[test]
fn s13_30_bare_addresses_leave_wrapping_and_trailing_marks_out() {
    // Decision 198: `**`, quotes, `<>`, brackets and trailing punctuation
    // around a bare address are not part of it.
    let line = r#"**https://github.com/a/b/pull/1**, "https://github.com/a/b/pull/2" <https://github.com/a/b/pull/3> (https://github.com/a/b/pull/4). 'https://github.com/a/b/pull/5'! [https://github.com/a/b/pull/6] `https://github.com/a/b/pull/7`? “https://github.com/a/b/pull/8”; https://github.com/a/b/pull/9"x"#;
    let found = links(line);
    let wanted: Vec<Link> = (1..=9)
        .map(|number| {
            let url = format!("https://github.com/a/b/pull/{number}");
            Link {
                label: url.clone(),
                url,
            }
        })
        .collect();
    assert_eq!(found, wanted);
    // Nothing but marks after the address: no link.
    assert_eq!(links(r#""https://github.com/""#), Vec::new());
}

#[test]
fn s13_29_s13_30_invisible_format_characters_are_removed() {
    // Decision 198: right-to-left overrides, zero-width characters and the
    // like are removed from the summary, link labels and addresses.
    let line = "a\u{202E}b\u{200B} [P\u{2066}R](https://github.com/x/\u{200D}y) https://github.com/z\u{FEFF}w \u{00AD}c";
    assert_eq!(summary(line), "ab PR https://github.com/zw c");
    assert_eq!(
        links(line),
        vec![
            Link {
                label: "PR".to_owned(),
                url: "https://github.com/x/y".to_owned(),
            },
            Link {
                label: "https://github.com/zw".to_owned(),
                url: "https://github.com/zw".to_owned(),
            },
        ]
    );
    assert!(!is_github("https://github.com/a\u{202E}b"));
    // A line holding only invisible characters is not the first line.
    assert_eq!(first_line("\u{200B} \u{FEFF}\nreal"), Some("real"));
}

#[test]
fn s13_30_markdown_link_addresses_are_cleaned_like_bare_ones() {
    // Review fix: no quotes, apostrophes, backticks or angle brackets stay
    // in a Markdown link's address; a title after it is left out.
    let line = r#"[a](<https://github.com/x/1>) [b](https://github.com/x/2"onclick) [c](https://github.com/x/3 "title") [d](https://github.com/x/4'q) [e](https://github.com/x/5`y) [f]( https://github.com/x/6 )"#;
    let urls: Vec<String> = links(line).into_iter().map(|link| link.url).collect();
    let wanted: Vec<String> = (1..=6)
        .map(|number| format!("https://github.com/x/{number}"))
        .collect();
    assert_eq!(urls, wanted);
    // A bare address ends at an apostrophe too.
    assert_eq!(
        links("see https://github.com/x/7'q")[0].url,
        "https://github.com/x/7"
    );
}

#[test]
fn s13_29_s13_30_more_invisible_characters_are_removed() {
    // Review fix: Hangul fillers, the braille blank, the combining grapheme
    // joiner and the variation selectors.
    let hidden = [
        '\u{3164}',
        '\u{FFA0}',
        '\u{115F}',
        '\u{1160}',
        '\u{2800}',
        '\u{034F}',
        '\u{FE00}',
        '\u{FE0F}',
        '\u{E0100}',
        '\u{E01EF}',
    ];
    for character in hidden {
        let line = format!("a{character}b [l{character}x](https://github.com/{character}y)");
        assert_eq!(summary(&line), "ab lx", "{:X}", u32::from(character));
        assert_eq!(
            links(&line),
            vec![Link {
                label: "lx".to_owned(),
                url: "https://github.com/y".to_owned(),
            }],
            "{:X}",
            u32::from(character)
        );
        assert!(invisible(character));
    }
}

#[test]
fn s13_30_other_schemes_letter_case_user_info_and_backslashes_stay_text() {
    let line = r"[x](javascript:alert(1)) javascript:alert(1) [y](HTTPS://github.com/a) HTTPS://github.com/b https://github.com@evil.example/c [z](https://github.com@evil.example/) https://github.com/\evil.example [w](https://github.com/a\b) https://github.com\@evil.example";
    assert_eq!(links(line), Vec::new());
    assert!(!is_github(r"https://github.com/a\b"));
    assert!(!is_github("https://github.com@evil.example/"));
    assert!(!is_github("javascript:alert(1)"));
}
