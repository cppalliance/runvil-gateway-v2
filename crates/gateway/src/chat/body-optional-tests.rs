use super::any_order;
use serde_json::Value;
use serde_json::json;
fn changed(mut parameters: Value) -> Value {
    any_order(&mut parameters);
    parameters
}

fn any() -> Value {
    json!({"type": "object", "additionalProperties": true})
}

fn two_optional() -> Value {
    json!({"type": "object", "properties": {"a": {"type": "string"}, "b": {"type": "string"}}})
}

#[test]
fn s5_18_a_nested_object_with_two_optional_keys_accepts_any_object() {
    let sent = changed(json!({"type": "object", "properties": {"o": two_optional()}}));
    assert_eq!(
        sent["properties"]["o"],
        json!({
            "type": "object",
            "properties": {"a": {"type": "string"}, "b": {"type": "string"}},
            "anyOf": [any()]
        })
    );
    // Key order: the original keys, then `anyOf` last.
    let text = sent["properties"]["o"].to_string();
    assert!(text.find("\"type\"").unwrap() < text.find("anyOf").unwrap());
}

#[test]
fn s5_18_the_top_level_and_objects_with_fewer_optional_keys_are_not_changed() {
    let top = two_optional();
    assert_eq!(changed(top.clone()), top);
    let few = json!({"type": "object", "properties": {
        "one": {"type": "object", "properties": {"a": {}, "b": {}}, "required": ["a"]},
        "none": {"type": "object", "properties": {"a": {}, "b": {}}, "required": ["a", "b"]},
        "text": {"type": "string", "properties": {"a": {}, "b": {}}},
        "bare": {"type": "object"}
    }});
    assert_eq!(changed(few.clone()), few);
}

#[test]
fn s5_18_every_nested_place_counts() {
    for params in [
        json!({"patternProperties": {"x": two_optional()}}),
        json!({"dependentSchemas": {"x": two_optional()}}),
        json!({"items": two_optional()}),
        json!({"items": [two_optional()]}),
        json!({"prefixItems": [two_optional()]}),
        json!({"additionalProperties": two_optional()}),
        json!({"not": two_optional()}),
    ] {
        let done = changed(params.clone()).to_string();
        assert!(done.contains("anyOf"), "{params}: {done}");
    }
    // A missing type counts as an object.
    let sent = changed(json!({"properties": {"o": {"properties": {"a": {}, "b": {}}}}}));
    assert_eq!(sent["properties"]["o"]["anyOf"], json!([any()]));
}

#[test]
fn s5_18_a_ref_to_such_an_object_is_wrapped_and_the_definition_is_not() {
    let params = json!({"type": "object",
        "properties": {"o": {"$ref": "#/$defs/A", "description": "d", "title": "t", "x": 1}},
        "$defs": {"A": two_optional()}});
    let sent = changed(params.clone());
    assert_eq!(
        sent["properties"]["o"],
        json!({"description": "d", "title": "t", "anyOf": [
            any(), {"$ref": "#/$defs/A", "description": "d", "title": "t", "x": 1}]})
    );
    assert_eq!(sent["$defs"], params["$defs"]);
}

#[test]
fn s5_18_a_ref_loop_stops() {
    let params = json!({"properties": {"o": {"$ref": "#/$defs/A"}},
        "$defs": {"A": {"$ref": "#/$defs/B"}, "B": {"$ref": "#/$defs/A"}}});
    assert_eq!(changed(params.clone()), params);
    let own = json!({"properties": {"o": {"$ref": "#"}}});
    assert_eq!(changed(own.clone()), own);
}

#[test]
fn s5_18_a_ref_to_any_of_with_such_an_object_counts() {
    let params = json!({"properties": {"o": {"$ref": "#/$defs/A"}},
        "$defs": {"A": {"anyOf": [two_optional(), {"type": "null"}]}}});
    let sent = changed(params.clone());
    assert_eq!(sent["properties"]["o"]["anyOf"][0], any());
    assert_eq!(
        sent["properties"]["o"]["anyOf"][1],
        json!({"$ref": "#/$defs/A"})
    );
}

#[test]
fn s5_18_all_of_parts_add_up() {
    let part = |name: &str| json!({"properties": {name: {}}});
    let sent =
        changed(json!({"properties": {"o": {"type": "object", "allOf": [part("a"), part("b")]}}}));
    assert_eq!(sent["properties"]["o"]["anyOf"], json!([any()]));
    let single = json!({"properties": {"o": {"type": "object", "allOf": [part("a")]}}});
    assert_eq!(changed(single.clone()), single);
    // A part may be a reference.
    let params = json!({"properties": {"o": {"allOf": [{"$ref": "#/$defs/A"}, part("b")]}},
        "$defs": {"A": {"properties": {"a": {}}}}});
    assert!(changed(params)["properties"]["o"]["anyOf"].is_array());
    // The parts themselves are never changed.
    let sent = changed(json!({"properties": {"o": {"allOf": [two_optional()]}}}));
    assert_eq!(sent["properties"]["o"]["allOf"], json!([two_optional()]));
}

#[test]
fn s5_18_a_type_list_gets_one_schema_per_other_type() {
    let object = json!({"type": ["object", "null", "string"], "description": "d", "title": "t",
        "nullable": true, "default": 1, "properties": {"a": {}, "b": {}}, "required": [],
        "minLength": 2, "additionalProperties": false});
    let sent = changed(json!({"properties": {"o": object.clone()}}));
    let mut expected = object;
    expected["anyOf"] =
        json!([any(), {"type": "null", "minLength": 2}, {"type": "string", "minLength": 2}]);
    assert_eq!(sent["properties"]["o"], expected);
}

#[test]
fn s5_18_any_of_and_one_of_become_a_short_schema() {
    for key in ["anyOf", "oneOf"] {
        let o = json!({"description": "d", "nullable": true, "title": "t", "type": "object",
            "properties": {"a": {}, "b": {}}, "required": ["x"], "default": 3, "maxProperties": 2,
            key: [{"type": "object"}]});
        let sent = changed(json!({"properties": {"o": o.clone()}}));
        assert_eq!(
            sent["properties"]["o"],
            json!({"description": "d", "nullable": true, "title": "t", "type": "object",
                "properties": {"a": {}, "b": {}}, "required": ["x"],
                "anyOf": [any(), o]}),
            "{key}"
        );
    }
}

#[test]
fn s5_18_branches_count_as_nested_only_when_their_parent_does() {
    let branches = json!({"anyOf": [two_optional(), {"type": "null"}]});
    let top = json!({"anyOf": [two_optional()], "properties": {}});
    assert_eq!(changed(top.clone()), top);
    let sent = changed(json!({"properties": {"o": branches}}));
    assert_eq!(sent["properties"]["o"]["anyOf"][0]["anyOf"], json!([any()]));
    assert_eq!(sent["properties"]["o"]["anyOf"][1], json!({"type": "null"}));
}

#[test]
fn s5_18_deeper_objects_under_definitions_and_all_of_are_found() {
    let params = json!({"$defs": {"D": {"properties": {"o": two_optional()}}},
        "allOf": [{"properties": {"p": two_optional()}}]});
    let sent = changed(params);
    assert!(sent["$defs"]["D"]["properties"]["o"]["anyOf"].is_array());
    assert!(sent["allOf"][0]["properties"]["p"]["anyOf"].is_array());
}

#[test]
fn s5_18_running_twice_changes_nothing_more() {
    let params = json!({"properties": {
        "o": two_optional(),
        "r": {"$ref": "#/$defs/A"},
        "t": {"type": ["object", "null"], "properties": {"a": {}, "b": {}}}},
        "$defs": {"A": two_optional()}});
    let once = changed(params);
    assert_eq!(changed(once.clone()), once);
}

#[test]
fn s5_18_many_definitions_pointing_at_each_other_are_followed_once() {
    // Twelve definitions, each an `anyOf` of references to all the others,
    // none holding an object with optional keys: a result, not a search of
    // every path.
    let count = 12;
    let mut defs = serde_json::Map::new();
    for index in 0..count {
        let branches: Vec<Value> = (0..count)
            .filter(|other| *other != index)
            .map(|other| json!({"$ref": format!("#/$defs/D{other}")}))
            .collect();
        defs.insert(format!("D{index}"), json!({"anyOf": branches}));
    }
    let params = json!({"properties": {"o": {"$ref": "#/$defs/D0"}}, "$defs": defs});
    assert_eq!(changed(params.clone()), params);
}
