use serde_json::Value;
#[test]
fn s2_3_the_documented_example_has_names_and_hints_only() {
    let example: Value =
        serde_json::from_str(include_str!("examples/list_env_variables.json")).unwrap();
    for variable in example["variables"].as_array().unwrap() {
        let mut keys: Vec<&str> = variable
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        keys.sort_unstable();
        assert_eq!(keys, ["hint", "name", "set", "used_by"]);
    }
}

#[test]
fn s2_6_the_documented_example_shows_secrets_only_as_stars_status_and_hint() {
    let example: Value = serde_json::from_str(include_str!("examples/get_config.json")).unwrap();
    assert_eq!(example["config"]["server"]["api_key"], "***");
    for (name, entry) in example["settings"].as_object().unwrap() {
        let secret = name.ends_with("api_key") || name == "hf.token";
        assert_eq!(entry.get("value").is_none(), secret, "{name}");
        assert_eq!(entry.get("status").is_some(), secret, "{name}");
    }
}
