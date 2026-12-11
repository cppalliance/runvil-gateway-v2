//! S-11.20's chat template check.

use super::check;
use std::time::Duration;
use std::time::Instant;
/// What llama.cpp's engine supports, as S-11.20 says it.
const SUPPORTED: &str = "llama-server's template engine doesn't support it (only set, if, for, macro, call, filter, break, continue, and generation).";

#[test]
fn s11_20_a_blank_template_passes() {
    for blank in ["", "   ", "\n\t\n"] {
        assert_eq!(check(blank), Ok(()), "{blank:?}");
    }
}

#[test]
fn s11_20_a_parse_error_names_its_line() {
    let found = check("{% for m in messages %}\n{{ m.content }}\n{% endif %}\n").unwrap_err();
    assert!(found.starts_with("Line 3: syntax error: "), "{found}");
    // The spec's own example: a stray `endif`.
    assert_eq!(
        check("a\nb\n{% endif %}"),
        Err("Line 3: syntax error: unknown statement endif".to_owned())
    );
    // An unclosed expression on line 1.
    let found = check("{{ messages[0 }}").unwrap_err();
    assert!(found.starts_with("Line 1: syntax error: "), "{found}");
}

#[test]
fn s11_20_a_curly_quote_in_a_tag_is_a_syntax_error() {
    for template in [
        "hello\n{{ ‘content’ }}",
        "hello\n{% if x == ‘a’ %}{% endif %}",
        "hello\n{{ x | default(“a”) }}",
    ] {
        let found = check(template).unwrap_err();
        assert!(found.starts_with("Line 2: syntax error: "), "{found}");
    }
    // Outside tags, any character passes.
    assert_eq!(check("‘quoted’ “text” ✓ {{ x }}"), Ok(()));
}

#[test]
fn s11_20_each_unsupported_statement_and_mere_mentions_pass() {
    let cases = [
        ("with", "{% with a = 1 %}{{ a }}{% endwith %}"),
        ("autoescape", "{% autoescape true %}x{% endautoescape %}"),
        ("do", "{% do x.append(1) %}"),
        ("block", "{% block b %}x{% endblock %}"),
        ("extends", "{% extends \"base.html\" %}"),
        ("include", "{% include \"x.html\" %}"),
        ("import", "{% import \"m.html\" as m %}"),
        ("from", "{% from \"m.html\" import a %}"),
        ("raw", "{% raw %}{{ x }}{% endraw %}"),
    ];
    for (name, statement) in cases {
        let template = format!("{{# {name} #}}\nok\n{statement}\n");
        assert_eq!(
            check(&template),
            Err(format!("Line 3: '{name}' can't be used: {SUPPORTED}")),
            "{name}"
        );
        // With whitespace marks.
        let marked = statement.replacen("{%", "{%-", 1);
        assert_eq!(
            check(&marked),
            Err(format!("Line 1: '{name}' can't be used: {SUPPORTED}")),
            "{name}"
        );
    }
    // The first one found.
    assert_eq!(
        check("{% include 'a' %}\n{% with %}{% endwith %}"),
        Err(format!("Line 1: 'include' can't be used: {SUPPORTED}"))
    );
    // Mentions in text, comments and strings pass, as do the nine
    // supported statements.
    let fine = "with block raw include\n\
        {# {% with %} {% include 'x' %} #}\n\
        {{ \"{% raw %}\" ~ 'block %} {% do' }}\n\
        {% set s = \"{% extends 'x' %}\" %}\n\
        {% macro m(a) %}{{ a }}{% endmacro %}\n\
        {% call m(1) %}{% endcall %}\n\
        {% filter upper %}x{% endfilter %}\n\
        {% for i in [1] %}{% if i %}{% continue %}{% else %}{% break %}{% endif %}{% endfor %}\n";
    assert_eq!(check(fine), Ok(()));
}

#[test]
fn s11_20_break_outside_a_loop_is_not_caught() {
    assert_eq!(check("{% break %}\n{% continue %}"), Ok(()));
    // Another problem after it is still found.
    assert_eq!(
        check("{% break %}\n{% endif %}"),
        Err("Line 2: syntax error: unknown statement endif".to_owned())
    );
}

#[test]
fn s11_20_the_generation_block_is_accepted() {
    let template = "{% for m in messages %}\n\
        {%- if m.role == 'assistant' %}\n\
        {% generation %}{{ m.content }}{% endgeneration %}\n\
        {%- endif %}\n\
        {% endfor %}\n\
        {%+ generation\n  -%}x{%- endgeneration +%}\n";
    assert_eq!(check(template), Ok(()));
    // Read as a block: an unclosed one fails, and lines are kept.
    let unclosed = "a\n{% generation %}\nb\n{% for x in y %}{% endgeneration %}";
    let found = check(unclosed).unwrap_err();
    assert!(found.starts_with("Line 4: syntax error: "), "{found}");
    // A word that only starts like it is not it.
    let found = check("{% generations %}").unwrap_err();
    assert_eq!(found, "Line 1: syntax error: unknown statement generations");
}

#[test]
fn s11_20_20000_tags_are_checked_within_3_seconds() {
    // 20,000 tags filling the largest allowed size (S-11.18).
    let tag = "{% if x %}a{% endif %}";
    let mut template = String::new();
    for index in 0..10_000 {
        template.push_str(tag);
        if index % 10 == 0 {
            template.push('\n');
        }
    }
    let filler = 524_288 - template.len() - 4;
    template.push_str("{# ");
    template.push_str(&"x".repeat(filler - 2));
    template.push_str(" #}");
    assert!(template.len() <= 524_288, "{}", template.len());
    let started = Instant::now();
    assert_eq!(check(&template), Ok(()));
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}
