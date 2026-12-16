use super::check;
use crate::fixture::Fixture;

const MAIN: &str =
    "mod chat;\npub(crate) mod http;\nmod llama;\n#[cfg(test)]\nmod tests {\n    mod web;\n}\n";

/// A small `gateway` tree that keeps every rule.
const GOOD: &[(&str, &str)] = &[
    ("main.rs", MAIN),
    (
        "http.rs",
        "mod state;\npub(crate) mod registry;\nmod routes;\nuse registry::{ROUTES, Table};\nuse crate::http::state::AppState;\n\
         use self::registry::Route;\nuse self::registry::{self as reg};\nuse super::http::error;\n\
         #[cfg(test)]\nmod tests {\n    use crate::chat::Relay;\n    const A: &str = \"/a\";\n    const B: &str = \"/b\";\n}\n",
    ),
    (
        "http/state.rs",
        "use crate::chat::Relay;\npub(crate) struct AppState { chat: Relay, models: crate::llama::Models }\n",
    ),
    (
        "http/registry.rs",
        "use super::*;\nuse super::AppState;\nmod pattern;\n#[distributed_slice]\npub(crate) static ROUTES: [Route];\n#[distributed_slice]\npub(crate) static REFUSED_PATHS: [&[&str]];\n\
         fn f(state: AppState) { state.chat.send(); }\n",
    ),
    (
        "http/registry/pattern.rs",
        "use super::super::AppState;\nuse super::Route;\n",
    ),
    (
        "http/routes.rs",
        "#[distributed_slice(ROUTES)]\nstatic HEALTH: Route = Route { pattern: \"/health\", handler: health };\nfn health() {}\n",
    ),
    (
        "http-tests.rs",
        "use crate::chat::Relay;\nconst A: [&str; 2] = [\"/health\", \"/v1/models\"];\n",
    ),
    (
        "chat.rs",
        "mod routes;\n// \"/a\" \"/b\" in a comment\nconst UPSTREAM: &str = \"/v1/chat/completions\";\nconst ROOT: &str = \"/\";\n\
         const TYPES: [&str; 3] = [\"application/json\", \"text/event-stream\", \"text/plain\"];\n\
         const OTHER: [&str; 4] = [\"{}/{}\", \"ggml-org/llama.cpp\", \"HTTP/1.\", \"-_./\"];\n",
    ),
    (
        "chat/routes.rs",
        "#[distributed_slice(ROUTES)]\nstatic A: Route = Route { pattern: \"/v1/chat/completions\", handler: completions };\n\
         #[distributed_slice(crate::http::registry::ROUTES)]\nstatic B: Route = Route { pattern: \"/v1/chat/{*rest}\", handler: super::completions };\n\
         #[distributed_slice(ROUTES)]\nstatic C: Route = Route { pattern: \"/v1/c\", handler: crate::chat::c, access: Access::Key };\n\
         #[distributed_slice(ROUTES)]\nstatic D: Route = Route { handler: self::completions };\n\
         fn completions() {}\n",
    ),
    (
        "llama/routes.rs",
        "#[distributed_slice(REFUSED_PATHS)]\nstatic P: &[&str] = &[\"health\", \"slots/{*rest}\", \"v1/health\"];\n",
    ),
    (
        "llama/models/routes.rs",
        "#[distributed_slice(ROUTES)]\nstatic M: Route = Route { handler: super::super::super::llama::list };\n",
    ),
    (
        "llama.rs",
        "mod routes;\n#[distributed_slice(OTHER)]\nstatic X: u8 = 1;\n",
    ),
];

/// [`GOOD`] with `extra` files added or replaced (`(path under src, text)`).
fn tree(test: &str, extra: &[(&str, &str)]) -> Fixture {
    let fixture = Fixture::new(test);
    for (path, text) in GOOD {
        if !extra.iter().any(|(replaced, _)| replaced == path) {
            fixture.write(&format!("crates/gateway/src/{path}"), text);
        }
    }
    for (path, text) in extra {
        fixture.write(&format!("crates/gateway/src/{path}"), text);
    }
    fixture
}

/// The problems of `tree(test, extra)` are exactly one per `expected`
/// entry: `(file under src and line, text the problem contains)`.
fn assert_problems(test: &str, extra: &[(&str, &str)], expected: &[(&str, &str)]) {
    let fixture = tree(test, extra);
    let problems = check(fixture.root());
    assert_eq!(problems.len(), expected.len(), "{problems:#?}");
    for (place, text) in expected {
        let start = format!("crates/gateway/src/{place}: ");
        let found = problems
            .iter()
            .filter(|problem| problem.starts_with(&start) && problem.contains(text))
            .count();
        assert_eq!(found, 1, "{place} {text}: {problems:#?}");
    }
}

#[test]
fn passes_when_every_rule_is_kept() {
    assert_problems("registry-good", &[], &[]);
}

#[test]
fn fails_when_the_http_module_names_an_area() {
    assert_problems(
        "registry-names-area",
        &[
            (
                "http.rs",
                "use crate::chat::Relay;\nuse crate::http::error;\nuse crate::chatter;\nuse super::llama::X;\nuse super::{http, chat};\n",
            ),
            (
                "http/registry.rs",
                "use crate::{http::x, llama::models::Models};\nuse super::super::chat;\nuse super::routes;\nfn f() { llama::start(); }\n",
            ),
            (
                "http/registry/pattern.rs",
                "use self::super::super::super::llama;\nuse super::super::Gate;\n",
            ),
            ("http/auth.rs", "fn f() { crate::llama::start(); }\n"),
        ],
        &[
            ("http.rs:1", "names the area `chat`"),
            ("http.rs:4", "names the area `llama`"),
            ("http.rs:5", "names the area `chat`"),
            ("http/registry.rs:1", "names the area `llama`"),
            ("http/registry.rs:2", "names the area `chat`"),
            ("http/registry.rs:4", "names the area `llama`"),
            ("http/registry/pattern.rs:1", "names the area `llama`"),
            ("http/auth.rs:1", "names the area `llama`"),
        ],
    );
}

#[test]
fn fails_when_the_http_module_reaches_the_crate_root_another_way() {
    assert_problems(
        "registry-root-tricks",
        &[
            (
                "http.rs",
                "use crate as root;\nuse super::*;\nuse super as up;\nuse crate::{self as again};\n",
            ),
            (
                "http/registry.rs",
                "extern crate self as gw;\nuse super::super::*;\nuse super::*;\n",
            ),
        ],
        &[
            ("http.rs:1", "gives the crate root another name"),
            ("http.rs:2", "imports everything from the crate root"),
            ("http.rs:3", "gives the crate root another name"),
            ("http.rs:4", "gives the crate root another name"),
            ("http/registry.rs:1", "gives the crate root another name"),
            (
                "http/registry.rs:2",
                "imports everything from the crate root",
            ),
        ],
    );
}

#[test]
fn fails_when_a_route_is_signed_up_outside_its_areas_folder() {
    assert_problems(
        "registry-outside",
        &[
            (
                "chat.rs",
                "mod routes;\n#[distributed_slice(ROUTES)]\nstatic A: Route = Route { pattern: \"/a\" };\n",
            ),
            (
                "llama/paths.rs",
                "#[distributed_slice(crate::http::registry::REFUSED_PATHS)]\nstatic P: &[&str] = &[\"x\"];\n",
            ),
            (
                "routes.rs",
                "#[distributed_slice(ROUTES)]\nstatic A: Route = Route { pattern: \"/a\" };\n",
            ),
            (
                "web/routes.rs",
                "#[distributed_slice(ROUTES)]\nstatic A: Route = Route { pattern: \"/b\" };\n",
            ),
        ],
        &[
            (
                "chat.rs:2",
                "`distributed_slice(ROUTES)` outside a routes.rs in an area's own folder",
            ),
            (
                "llama/paths.rs:1",
                "`distributed_slice(REFUSED_PATHS)` outside a routes.rs",
            ),
            (
                "routes.rs:1",
                "`distributed_slice(ROUTES)` outside a routes.rs",
            ),
            (
                "web/routes.rs:1",
                "`distributed_slice(ROUTES)` outside a routes.rs",
            ),
        ],
    );
}

#[test]
fn fails_when_a_routes_file_signs_up_another_areas_handler() {
    assert_problems(
        "registry-other-handler",
        &[(
            "chat/routes.rs",
            "use crate::llama::list as models;\n\
             static A: Route = Route { handler: crate::llama::models::list };\n\
             static B: Route = Route { handler: llama::list };\n\
             static C: Route = Route { handler: models };\n\
             static D: Route = Route { handler: super::super::llama::list };\n\
             static E: Route = Route { handler: super::completions };\n\
             static F: Route = Route { handler: own };\nfn own() {}\n",
        )],
        &[
            (
                "chat/routes.rs:2",
                "the handler `crate::llama::models::list` is not this area's own code",
            ),
            ("chat/routes.rs:3", "the handler `llama::list` is not"),
            ("chat/routes.rs:4", "the handler `models` is not"),
            (
                "chat/routes.rs:5",
                "the handler `super::super::llama::list` is not",
            ),
        ],
    );
}

#[test]
fn fails_when_another_file_lists_route_paths() {
    assert_problems(
        "registry-list",
        &[
            (
                "llama/models.rs",
                "const PATHS: &[&str] = &[\"/v1/models\",\n    r\"/admin/{name}\", \"/1\", \"/\"];\n",
            ),
            (
                "llama/refused.rs",
                "const PATHS: &[&str] = &[\"v1/health\", \"audio/transcriptions\", \"application/json\"];\n",
            ),
            (
                "chat.rs",
                "mod routes;\n#[cfg(test)]\nmod tests {\n    const A: &str = \"/a\";\n    const B: &str = \"/b\";\n}\nconst C: &str = \"/c\";\nconst D: &str = \"d/e\";\n",
            ),
        ],
        &[
            (
                "llama/models.rs:1",
                "a list of route paths (`/v1/models`, `/admin/{name}`)",
            ),
            (
                "llama/refused.rs:1",
                "a list of route paths (`v1/health`, `audio/transcriptions`)",
            ),
            ("chat.rs:7", "a list of route paths (`/c`, `d/e`)"),
        ],
    );
}

#[test]
fn code_after_an_inline_test_module_is_checked() {
    assert_problems(
        "registry-after-tests",
        &[(
            "http.rs",
            "#[cfg(test)]\n#[expect(dead_code)]\npub(crate) mod tests {\n    use crate::chat;\n}\nuse crate::llama::X;\n",
        )],
        &[("http.rs:6", "names the area `llama`")],
    );
}

#[test]
fn fails_when_the_shared_state_does_more_than_hold_services() {
    assert_problems(
        "registry-gate",
        &[(
            "http/state.rs",
            "pub(crate) use crate::chat::Relay;\npub use crate::llama;\nuse crate::progress::Progress;\nconst P: &str = \"/v1/models\";\n",
        )],
        &[
            ("http/state.rs:1", "re-exports with `pub use`"),
            ("http/state.rs:2", "re-exports with `pub use`"),
            ("http/state.rs:4", "has the route path `/v1/models`"),
        ],
    );
}

#[test]
fn fails_when_the_gateway_source_is_missing() {
    let fixture = Fixture::new("registry-missing");
    let problems = check(fixture.root());
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert!(problems[0].starts_with("cannot list"), "{problems:?}");
}
