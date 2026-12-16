use super::Alias;
use super::parse;
use std::path::Path;
/// The start of a valid settings file.
const SERVER: &str = "config-version = 0\n[server]\nbind = \"127.0.0.1:0\"\napi_key = \"k\"\n\n";

#[test]
fn s9_12_s2_26_the_aliases_in_effect_are_read_in_order_with_spaces_removed() {
    let text = format!(
        "{SERVER}[[local_model]]\nname = \"chat\"\nsource = \"C:/m/chat.gguf\"\n\n\
         [[alias]]\nname = \" talk \"\nmodel = \" chat \"\n\n\
         [[alias]]\nname = \"ghost\"\nmodel = \"nowhere\"\n"
    );
    let settings = parse(Path::new("gateway.toml"), &text).unwrap();
    assert_eq!(
        settings.aliases,
        [
            Alias {
                name: "talk".to_owned(),
                model: "chat".to_owned()
            },
            Alias {
                name: "ghost".to_owned(),
                model: "nowhere".to_owned()
            },
        ]
    );
    let none = parse(Path::new("gateway.toml"), SERVER).unwrap();
    assert!(none.aliases.is_empty());
}
