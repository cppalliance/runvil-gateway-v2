use serde_json::{Value, json};

use super::{operations, page_types};
use crate::fixture::Fixture;
use crate::ts_gen::generate;

fn document(operation: &Value) -> Value {
    json!({"paths": {"/a": {"get": operation}}})
}

fn good() -> Value {
    json!({
        "operationId": "list_a",
        "description": "Lists a. It changes nothing. Use b instead to change it.",
        "tags": ["A"],
        "x-applies": "none",
        "x-scope": "read",
        "x-restart": false,
        "x-destructive": false,
        "x-this-computer-only": true,
        "responses": {
            "200": {"content": {"application/json": {"schema": {}, "example": []}}},
            "default": {"content": {"application/json": {"schema": {}}}},
        },
    })
}

#[test]
fn e2_2_a_complete_operation_passes() {
    assert_eq!(operations(&document(&good())), Vec::<String>::new());
}

#[test]
fn e2_2_each_missing_part_is_a_problem() {
    let cases: [(&str, Value); 9] = [
        ("operationId", json!("ListA")),
        ("description", json!("")),
        ("tags", json!([])),
        ("x-applies", json!("later")),
        ("x-scope", json!("owner")),
        ("x-scope", Value::Null),
        ("x-restart", Value::Null),
        (
            "requestBody",
            json!({"content": {"application/json": {"schema": {}}}}),
        ),
        (
            "responses",
            json!({"200": {"content": {"application/json": {"schema": {}}}}}),
        ),
    ];
    for (field, value) in cases {
        let mut operation = good();
        if value.is_null() {
            operation.as_object_mut().unwrap().remove(field);
        } else {
            operation[field] = value;
        }
        let problems = operations(&document(&operation));
        assert_eq!(problems.len(), 1, "{field}: {problems:?}");
    }
}

#[test]
fn e2_2_an_operation_name_used_twice_is_a_problem() {
    let made = json!({"paths": {"/a": {"get": good()}, "/b": {"get": good()}}});
    assert_eq!(operations(&made).len(), 1);
}

#[test]
fn e2_5_the_page_types_must_be_exactly_the_generated_files() {
    let made = json!({"paths": {}, "components": {"schemas": {}}});
    let fixture = Fixture::new("page-types");
    fixture.write("docs/openapi.json", &made.to_string());
    for (name, text) in generate(&made).unwrap() {
        fixture.write(&format!("web/src/types/{name}"), &text);
    }
    assert_eq!(page_types(fixture.root()), Vec::<String>::new());
    fixture.write("web/src/types/api.ts", "// edited by hand\n");
    assert_eq!(page_types(fixture.root()).len(), 1);
    for (name, text) in generate(&made).unwrap() {
        fixture.write(&format!("web/src/types/{name}"), &text);
    }
    fixture.write("web/src/types/extra.ts", "export type Extra = string;\n");
    let problems = page_types(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].contains("extra.ts"), "{problems:?}");
}
