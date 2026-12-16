use super::safe;
use serde_json::Value;
use serde_json::json;
fn made_safe(mut schema: Value) -> Value {
    safe(&mut schema);
    schema
}

#[test]
fn s5_17_patterns_are_kept_only_between_caret_and_dollar() {
    let schema = json!({"type": "object", "properties": {
        "a": {"type": "string", "pattern": "^[a-z]+$"},
        "b": {"type": "string", "pattern": "[a-z]+"},
        "c": {"type": "string", "pattern": "^[a-z]+"},
        "d": {"type": "string", "pattern": "[a-z]+$"},
        "pattern": {"type": "string"},
        "e": {"type": "string", "pattern": 5}
    }});
    assert_eq!(
        made_safe(schema),
        json!({"type": "object", "properties": {
            "a": {"type": "string", "pattern": "^[a-z]+$"},
            "b": {"type": "string"},
            "c": {"type": "string"},
            "d": {"type": "string"},
            "pattern": {"type": "string"},
            "e": {"type": "string", "pattern": 5}
        }})
    );
}

#[test]
fn s5_17_limits_above_what_the_grammar_engine_takes_are_removed() {
    let cut = |key: &str, value: Value| made_safe(json!({key: value, "type": "x"}));
    for (key, kept, removed) in [
        ("maxItems", json!(1997), json!(1998)),
        ("maxLength", json!(1999), json!(2000)),
        ("minItems", json!(2000), json!(2001)),
        ("minLength", json!(1999), json!(2000)),
    ] {
        assert_eq!(cut(key, kept.clone()), json!({key: kept, "type": "x"}));
        assert_eq!(cut(key, removed), json!({"type": "x"}), "{key}");
    }
    assert_eq!(cut("maxItems", json!(1997.5)), json!({"type": "x"}));
    assert_eq!(
        cut("maxItems", json!(1997.0)),
        json!({"maxItems": 1997.0, "type": "x"})
    );
}

#[test]
fn s5_17_a_minimum_above_its_maximum_removes_both() {
    assert_eq!(
        made_safe(json!({"minItems": 10, "maxItems": 5, "minLength": 3, "maxLength": 9})),
        json!({"minLength": 3, "maxLength": 9})
    );
    assert_eq!(
        made_safe(json!({"minLength": 10, "maxLength": 5, "minItems": 5, "maxItems": 5})),
        json!({"minItems": 5, "maxItems": 5})
    );
    // After the limits: the larger one is already gone, nothing else is.
    assert_eq!(
        made_safe(json!({"minItems": 10, "maxItems": 5000})),
        json!({"minItems": 10})
    );
}

#[test]
fn s5_17_every_place_a_schema_can_sit_is_followed() {
    let bad = || json!({"pattern": "x", "maxLength": 5000});
    let mut schema = json!({});
    for key in [
        "properties",
        "patternProperties",
        "$defs",
        "definitions",
        "dependentSchemas",
    ] {
        schema[key] = json!({"k": bad()});
    }
    for key in [
        "additionalProperties",
        "contains",
        "contentSchema",
        "if",
        "then",
        "else",
        "items",
        "not",
        "propertyNames",
        "unevaluatedItems",
        "unevaluatedProperties",
    ] {
        schema[key] = bad();
    }
    schema["allOf"] = json!([bad()]);
    schema["anyOf"] = json!([bad(), {"properties": {"deep": bad()}}]);
    schema["oneOf"] = json!([bad()]);
    schema["prefixItems"] = json!([bad(), bad()]);
    let done = made_safe(schema).to_string();
    assert!(!done.contains("\"pattern\":"), "{done}");
    assert!(!done.contains("5000"), "{done}");
    // `items` as a list.
    assert_eq!(
        made_safe(json!({"items": [bad(), {"type": "string"}]})),
        json!({"items": [{}, {"type": "string"}]})
    );
}

#[test]
fn s5_17_values_and_other_keywords_are_never_changed() {
    let schema = json!({
        "$ref": "#/$defs/x", "format": "date", "minimum": 5000, "maximum": 1,
        "enum": [{"pattern": "x", "maxItems": 9999}], "const": {"pattern": "y"},
        "default": {"pattern": "x", "maxLength": 9999},
        "examples": [{"pattern": "x"}], "required": ["pattern"],
        "properties": {"p": {"default": {"minItems": 9999}}}
    });
    assert_eq!(made_safe(schema.clone()), schema);
}

#[test]
fn s5_17_anything_but_an_object_is_left_alone() {
    assert_eq!(made_safe(json!(true)), json!(true));
    assert_eq!(made_safe(json!("x")), json!("x"));
    let schema = json!({"items": true, "properties": {"a": true}});
    assert_eq!(made_safe(schema.clone()), schema);
}
