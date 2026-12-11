use super::openapi::document;
use crate::http::registry::Access;
use crate::http::registry::ROUTES;
use crate::http::registry::Route;
use crate::http::registry::operation::Content;
use serde_json::Value;
/// The document for every route, as JSON.
fn made() -> Value {
    serde_json::from_str(&document(&ROUTES).unwrap()).unwrap()
}

/// `route`'s operation in `made`.
fn operation<'a>(made: &'a Value, route: &Route) -> &'a Value {
    let path = route.pattern.replace("{*", "{");
    &made["paths"][path.as_str()][route.method.to_ascii_lowercase().as_str()]
}

#[test]
fn e2_1_e2_5_every_route_is_in_the_document_exactly_once() {
    let made = made();
    let mut counted = 0;
    for (path, item) in made["paths"].as_object().unwrap() {
        let operations = item.as_object().unwrap();
        assert!(!operations.is_empty(), "{path}");
        counted += operations.len();
    }
    assert_eq!(counted, ROUTES.len());
    let mut ids: Vec<&str> = Vec::new();
    for route in ROUTES {
        let found = operation(&made, route);
        assert_eq!(
            found["operationId"], route.doc.id,
            "{} {}",
            route.method, route.pattern
        );
        assert!(
            !ids.contains(&route.doc.id),
            "{} is used twice",
            route.doc.id
        );
        ids.push(route.doc.id);
    }
}

#[test]
fn e2_1_the_document_is_the_same_each_time_and_names_no_address() {
    let first = document(&ROUTES).unwrap();
    assert_eq!(first, document(&ROUTES).unwrap());
    let made: Value = serde_json::from_str(&first).unwrap();
    assert!(made.get("servers").is_none());
    assert!(!first.contains("127.0.0.1"));
    assert_eq!(made["info"]["version"], env!("CARGO_PKG_VERSION"));
}

#[test]
fn e2_2_every_example_parses() {
    for route in ROUTES {
        let name = route.doc.id;
        if let Some(body) = &route.doc.body {
            serde_json::from_str::<Value>(body.example)
                .unwrap_or_else(|problem| panic!("{name}'s request example: {problem}"));
        }
        for answer in route.doc.answers {
            if let Content::Json { example, .. } | Content::JsonAs { example, .. } = answer.content
            {
                serde_json::from_str::<Value>(example).unwrap_or_else(|problem| {
                    panic!("{name}'s {} example: {problem}", answer.status)
                });
            }
        }
        for parameter in route.doc.query {
            assert!(!parameter.example.is_empty(), "{name}'s {}", parameter.name);
        }
    }
}

#[test]
fn e2_1_e2_2_marks_and_sign_in_follow_the_routes_access() {
    let made = made();
    for route in ROUTES {
        let found = operation(&made, route);
        let this_computer = !matches!(
            route.access,
            Access::Open | Access::KeyOrCookie | Access::KeyOrLoopbackTrust
        );
        assert_eq!(
            found["x-this-computer-only"], this_computer,
            "{}",
            route.pattern
        );
        let security = found["security"].as_array().unwrap();
        match route.access {
            Access::Open | Access::ThisComputerRouteChecks => assert!(security.is_empty()),
            Access::KeyOrCookie | Access::ThisComputerKeyOrCookie => {
                assert_eq!(security.len(), 3, "{}", route.pattern);
            }
            Access::ThisComputerCookieOnly => {
                assert_eq!(
                    found["security"],
                    serde_json::json!([{"cookie": []}]),
                    "{}",
                    route.pattern
                );
            }
            Access::ThisComputerNoKey
            | Access::KeyOrLoopbackTrust
            | Access::ThisComputerKeyless => {
                assert_eq!(security[0], serde_json::json!({}));
            }
        }
        for mark in ["x-applies", "x-restart", "x-destructive"] {
            assert!(found.get(mark).is_some(), "{} lacks {mark}", route.pattern);
        }
        assert!(found["responses"]["default"].is_object());
    }
}

#[test]
fn e2_1_the_error_envelope_is_described() {
    let made = made();
    let envelope = &made["components"]["schemas"]["ErrorEnvelope"];
    assert_eq!(envelope["required"], serde_json::json!(["error"]));
    let detail = &made["components"]["schemas"]["ErrorDetail"];
    assert_eq!(
        detail["required"],
        serde_json::json!(["message", "type", "code"])
    );
}

#[test]
fn e2_1_e1_5_the_structured_list_of_problems_is_described() {
    let made = made();
    let detail = &made["components"]["schemas"]["ErrorDetail"];
    assert_eq!(
        detail["properties"]["errors"]["items"]["$ref"],
        "#/components/schemas/ErrorProblem"
    );
    let problem = &made["components"]["schemas"]["ErrorProblem"];
    assert_eq!(
        problem["required"],
        serde_json::json!(["pointer", "message", "hint"])
    );
}

#[test]
fn e2_1_the_key_in_the_sign_in_link_is_marked_write_only() {
    let made = made();
    let parameters = made["paths"]["/auth"]["get"]["parameters"]
        .as_array()
        .unwrap();
    assert_eq!(parameters[0]["name"], "key");
    assert_eq!(parameters[0]["schema"]["writeOnly"], true);
}

/// Whether `route` reads the caller's Hugging Face token header (S-3.8,
/// S-18.13): the download route, the load route (S-10.30) and every
/// Hugging Face route.
fn reads_the_token(route: &Route) -> bool {
    (route.method == "POST"
        && matches!(
            route.pattern,
            "/admin/downloads" | "/admin/load-model" | "/models/load"
        ))
        // Model details ask Hugging Face about a repo not on the computer
        // (S-9.18).
        || (route.method == "GET" && route.pattern == "/admin/model-info")
        // Saving the owner's token asks nothing of Hugging Face (S-17.8).
        || (route.pattern.starts_with("/admin/hf/") && route.pattern != "/admin/hf/token")
}

#[test]
fn e2_1_the_hugging_face_token_header_is_documented_and_write_only() {
    let made = made();
    for route in ROUTES {
        let found = operation(&made, route);
        let headers: Vec<&Value> = found["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|parameter| parameter["in"] == "header")
            .collect();
        // The token is write-only; If-Match (E-1.2) is the one header that
        // carries no secret.
        for header in headers.iter().filter(|header| header["name"] != "If-Match") {
            assert_eq!(
                header["schema"]["writeOnly"], true,
                "{}: {header}",
                route.pattern
            );
        }
        let token = headers
            .iter()
            .any(|header| header["name"] == "X-Runvil-HF-Token");
        assert_eq!(
            token,
            reads_the_token(route),
            "{} {}",
            route.method,
            route.pattern
        );
    }
}

#[test]
fn e2_1_descriptions_have_no_runs_of_spaces() {
    for route in ROUTES {
        let doc = &route.doc;
        let texts = std::iter::once(doc.description).chain(
            doc.query
                .iter()
                .chain(doc.headers)
                .map(|parameter| parameter.description),
        );
        for text in texts {
            assert!(!text.contains("  "), "{}: {text}", doc.id);
        }
    }
}

#[test]
fn e2_1_s17_8_the_token_sent_to_be_saved_is_marked_write_only() {
    let made = made();
    let body = &made["paths"]["/admin/hf/token"]["put"]["requestBody"]["content"]["application/json"]
        ["schema"];
    let name = body["$ref"]
        .as_str()
        .and_then(|reference| reference.rsplit('/').next())
        .unwrap();
    let token = &made["components"]["schemas"][name]["properties"]["token"];
    assert_eq!(token["type"], "string", "{token}");
    assert_eq!(token["writeOnly"], true, "{token}");
}

#[test]
fn e2_2_every_path_parameter_has_a_description_and_an_example() {
    let made = made();
    for (path, item) in made["paths"].as_object().unwrap() {
        for (method, found) in item.as_object().unwrap() {
            let pieces = found["parameters"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|parameter| parameter["in"] == "path");
            for piece in pieces {
                let name = &piece["name"];
                let description = piece["description"].as_str().unwrap_or_default();
                assert!(!description.is_empty(), "{method} {path}: {name}");
                let example = piece["example"].as_str().unwrap_or_default();
                assert!(!example.is_empty(), "{method} {path}: {name}");
            }
        }
    }
}

/// Whether a field named `name` holds a key: `key`, `token`, `secret` or
/// `password`, or a name ending in `_key`, `_token`, `_secret` or
/// `_password` (decision 548).
fn names_a_key(name: &str) -> bool {
    ["key", "token", "secret", "password"]
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")))
}

/// The fields of `shape` (and of the shapes it names in the document)
/// whose names hold a key, with where each is; `seen` stops loops.
fn key_fields<'a>(
    made: &'a Value,
    shape: &'a Value,
    at: &str,
    seen: &mut Vec<String>,
    found: &mut Vec<(String, &'a Value)>,
) {
    if let Some(reference) = shape["$ref"].as_str() {
        if let Some(name) = reference.strip_prefix("#/components/schemas/")
            && !seen.iter().any(|known| known == name)
        {
            seen.push(name.to_owned());
            key_fields(made, &made["components"]["schemas"][name], at, seen, found);
        }
        return;
    }
    for (name, field) in shape["properties"].as_object().into_iter().flatten() {
        let place = format!("{at}/{name}");
        if names_a_key(name) {
            found.push((place.clone(), field));
        }
        key_fields(made, field, &place, seen, found);
    }
    for inner in ["items", "additionalProperties"] {
        if shape[inner].is_object() {
            key_fields(made, &shape[inner], at, seen, found);
        }
    }
    for list in ["anyOf", "oneOf", "allOf"] {
        for one in shape[list].as_array().into_iter().flatten() {
            key_fields(made, one, at, seen, found);
        }
    }
}

#[test]
fn e2_1_every_secret_field_of_a_request_body_is_write_only() {
    let made = made();
    let mut checked = 0;
    for (path, item) in made["paths"].as_object().unwrap() {
        for (method, found) in item.as_object().unwrap() {
            let shape = &found["requestBody"]["content"]["application/json"]["schema"];
            let mut fields = Vec::new();
            key_fields(&made, shape, "", &mut Vec::new(), &mut fields);
            for (place, field) in fields {
                assert_eq!(
                    field["writeOnly"], true,
                    "{method} {path}: {place}: {field}"
                );
                checked += 1;
            }
        }
    }
    // The connection's key (connect and change) and the Hugging Face token.
    assert!(checked >= 3, "{checked}");
}

#[test]
fn e2_1_a_merge_patch_body_requires_no_field() {
    // A PATCH body is a JSON merge patch (E-1.6 to E-1.12): every field may
    // be left out, so the document must mark none as required.
    let made = made();
    let mut checked = 0;
    for (path, item) in made["paths"].as_object().unwrap() {
        let shape = &item["patch"]["requestBody"]["content"]["application/json"]["schema"];
        if shape.is_null() {
            continue;
        }
        let resolved = match shape["$ref"].as_str() {
            Some(reference) => {
                let name = reference.trim_start_matches("#/components/schemas/");
                &made["components"]["schemas"][name]
            }
            None => shape,
        };
        let required = resolved["required"].as_array().map_or(0, Vec::len);
        assert_eq!(required, 0, "PATCH {path}: {}", resolved["required"]);
        checked += 1;
    }
    assert!(checked >= 6, "{checked}");
}

#[test]
fn e2_1_e2_5_committed_openapi_document_matches_routes() {
    let expected = include_str!("../../../docs/openapi.json").replace("\r\n", "\n");
    assert_eq!(document(&ROUTES).unwrap(), expected.trim_end());
}

#[test]
fn e2_2_the_path_words_name_pieces_of_the_routes_own_path() {
    for route in ROUTES {
        for words in route.doc.path {
            let piece = format!("{{{}}}", words.name);
            let rest = format!("{{*{}}}", words.name);
            assert!(
                route.pattern.contains(&piece) || route.pattern.contains(&rest),
                "{} {}: {}",
                route.method,
                route.pattern,
                words.name
            );
        }
    }
}
