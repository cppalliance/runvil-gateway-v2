use super::read;
#[test]
fn s5_23_comments_are_blanked_and_text_and_strings_are_read() {
    let found = read("{# <|c|> #}<|a|>{{ '<|b|>' }}{% if x %}[N]{% endif %}");
    assert_eq!(found.delimiters, ["<|a|>", "<|b|>", "[N]"]);
}

#[test]
fn s5_23_indexing_in_code_is_not_a_delimiter() {
    let found = read("{{ messages[0] }}{% set y = x[1] %}{{ a['k'] }}");
    assert!(found.delimiters.is_empty());
}

#[test]
fn s5_23_the_delimiter_shapes() {
    let found = read(r#"<<NAME>> <a b="v" c="w"> <|x|> [Y] <z q="1" <p q> "#);
    assert_eq!(
        found.delimiters,
        ["<<NAME>>", r#"<a b="v" c="w">"#, "<|x|>", "[Y]"]
    );
}

#[test]
fn s5_23_variables_are_read_from_code_only() {
    let found = read("bos_token {{ bos_token }}{% if eos_token %}{% endif %}{{ not_pad_token }}");
    assert_eq!(found.variables, ["bos_token", "eos_token"]);
}

#[test]
fn s5_23_pieces_that_build_words_are_noticed() {
    let found = read("{{ '<|' + role + '|>' }}<fn={{ n }}>{{ '<k=' + n }}");
    assert!(found.builds_roles);
    assert_eq!(found.builds_names, ["<fn=", "<k="]);
    let found = read("{{ '<|' + role }}");
    assert!(!found.builds_roles);
}

#[test]
fn s5_23_an_unfinished_template_never_panics() {
    for text in ["{{ '", "{# <a>", "{%", "<", "[", "{{ \"<a>", "{{ '\\"] {
        let _ = read(text);
    }
}
