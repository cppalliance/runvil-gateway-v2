//! R-25: every route signed up, with its method and access, and the
//! path pieces each pattern gives. Split from `http-tests.rs` to keep it
//! under 500 lines.

use super::registry::Access;
use super::registry::Found;
use super::registry::Params;
use super::tests::real_table;
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "the table lists every route signed up, one entry each"
)]
fn r25_every_route_is_signed_up_with_its_method_and_access() {
    let table = real_table();
    let mut found: Vec<_> = table
        .routes()
        .map(|route| (route.method, route.pattern, route.access))
        .collect();
    found.sort_by_key(|(method, pattern, _)| (*pattern, *method));
    let mut expected = vec![
        ("GET", "/health", Access::Open),
        ("GET", "/openapi.json", Access::KeyOrCookie),
        ("GET", "/admin/schema", Access::KeyOrCookie),
        ("GET", "/v1/models", Access::KeyOrLoopbackTrust),
        ("GET", "/v1/models/", Access::KeyOrLoopbackTrust),
        ("GET", "/v1/models/{*id}", Access::KeyOrLoopbackTrust),
        ("POST", "/v1/chat/completions", Access::KeyOrLoopbackTrust),
        (
            "POST",
            "/v1/chat/completions/count_tokens",
            Access::KeyOrLoopbackTrust,
        ),
        ("POST", "/v1/completions", Access::KeyOrLoopbackTrust),
        ("POST", "/v1/embeddings", Access::KeyOrCookie),
        ("POST", "/v1/rerank", Access::KeyOrCookie),
        ("POST", "/v1/responses", Access::KeyOrLoopbackTrust),
        ("POST", "/v1/messages", Access::KeyOrLoopbackTrust),
        (
            "POST",
            "/v1/messages/count_tokens",
            Access::KeyOrLoopbackTrust,
        ),
        ("POST", "/tokenize", Access::KeyOrLoopbackTrust),
        ("POST", "/detokenize", Access::KeyOrLoopbackTrust),
        ("GET", "/props", Access::KeyOrLoopbackTrust),
        ("GET", "/props/", Access::KeyOrLoopbackTrust),
        ("GET", "/metrics", Access::KeyOrCookie),
        ("GET", "/metrics/", Access::KeyOrCookie),
        ("GET", "/slots", Access::KeyOrCookie),
        ("GET", "/slots/", Access::KeyOrCookie),
        // llama-server's router routes (S-4.13).
        ("GET", "/models", Access::KeyOrLoopbackTrust),
        ("GET", "/models/", Access::KeyOrLoopbackTrust),
        ("POST", "/models/load", Access::KeyOrCookie),
        ("POST", "/models/unload", Access::KeyOrCookie),
        ("POST", "/v1/tools/web_search", Access::KeyOrLoopbackTrust),
        ("GET", "/v1/realtime", Access::KeyOrCookie),
        ("GET", "/admin/profiles", Access::KeyOrCookie),
        ("POST", "/admin/switch-profile", Access::KeyOrCookie),
        ("GET", "/admin/status", Access::KeyOrCookie),
        ("GET", "/admin/progress", Access::KeyOrCookie),
        ("POST", "/admin/queue/cancel", Access::KeyOrCookie),
        ("POST", "/admin/queue/cancel-pending", Access::KeyOrCookie),
        ("GET", "/admin/system", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/llama/update",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/llama/backend",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/llama/install",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/llama/update",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/llama/backend",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/llama/release-notes",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/llama/options",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/library", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/model-info", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/model-chat-template", Access::KeyOrCookie),
        ("GET", "/admin/logs", Access::ThisComputerCookieOnly),
        ("GET", "/admin/logs/sources", Access::ThisComputerCookieOnly),
        ("GET", "/admin/logs/export", Access::ThisComputerCookieOnly),
        ("GET", "/admin/requests", Access::ThisComputerCookieOnly),
        (
            "GET",
            "/admin/requests/{id}",
            Access::ThisComputerCookieOnly,
        ),
        ("DELETE", "/admin/requests", Access::ThisComputerCookieOnly),
        (
            "POST",
            "/admin/library/remove",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/library/remove-preview",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/model-path", Access::ThisComputerKeyOrCookie),
        ("POST", "/admin/reveal", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/orphans", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/folders", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/folders/suggested",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/caches", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/cloud-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/cloud-models/refresh",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/caches/{key}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/caches/clear",
            Access::ThisComputerKeyOrCookie,
        ),
        ("POST", "/admin/load-model", Access::KeyOrCookie),
        ("POST", "/admin/unload-model", Access::KeyOrCookie),
        ("GET", "/admin/load-progress", Access::KeyOrCookie),
        ("POST", "/admin/validate-chat-template", Access::KeyOrCookie),
        ("POST", "/admin/validate-model", Access::KeyOrCookie),
        ("GET", "/admin/embedding-model", Access::KeyOrCookie),
        ("GET", "/admin/embedding-model/resolve", Access::KeyOrCookie),
        ("POST", "/admin/embedding-model/unload", Access::KeyOrCookie),
        ("GET", "/admin/hf/search", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/hf/token", Access::ThisComputerKeyOrCookie),
        ("PUT", "/admin/hf/token", Access::ThisComputerKeyOrCookie),
        ("DELETE", "/admin/hf/token", Access::ThisComputerKeyOrCookie),
        (
            "POST",
            "/admin/hf/token/validate",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/hf/model/{owner}/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/hf/model/{owner}/{name}/versions",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/hf/model/{owner}/{name}/readme",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/hf/relay/{tag}/{*path}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "HEAD",
            "/admin/hf/relay/{tag}/{*path}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("POST", "/admin/downloads", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/downloads", Access::ThisComputerKeyOrCookie),
        (
            "DELETE",
            "/admin/downloads/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/endpoints", Access::ThisComputerKeyOrCookie),
        (
            "POST",
            "/admin/endpoints/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/endpoints/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        // E-1.10.
        (
            "GET",
            "/admin/endpoints/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PATCH",
            "/admin/endpoints/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        // E-1.14.
        ("GET", "/admin/secrets", Access::ThisComputerKeyOrCookie),
        (
            "PUT",
            "/admin/secrets/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/secrets/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        // E-1.9.
        ("GET", "/admin/models", Access::ThisComputerKeyOrCookie),
        ("POST", "/admin/models", Access::ThisComputerKeyOrCookie),
        ("PUT", "/admin/models", Access::ThisComputerKeyOrCookie),
        ("PATCH", "/admin/models", Access::ThisComputerKeyOrCookie),
        ("DELETE", "/admin/models", Access::ThisComputerKeyOrCookie),
        // E-1.13.
        ("GET", "/admin/stt-models", Access::ThisComputerKeyOrCookie),
        ("POST", "/admin/stt-models", Access::ThisComputerKeyOrCookie),
        ("PUT", "/admin/stt-models", Access::ThisComputerKeyOrCookie),
        (
            "PATCH",
            "/admin/stt-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/stt-models",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/config", Access::ThisComputerKeyOrCookie),
        ("PUT", "/admin/config", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/config-pending",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/config-dirty",
            Access::ThisComputerKeyOrCookie,
        ),
        // E-1.19.
        ("GET", "/admin/config-log", Access::ThisComputerKeyOrCookie),
        (
            "POST",
            "/admin/config-revert",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/config-apply",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/env", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/local-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "POST",
            "/admin/local-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PUT",
            "/admin/local-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PATCH",
            "/admin/local-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/local-models",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "GET",
            "/admin/settings/{section}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PUT",
            "/admin/settings/{section}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PATCH",
            "/admin/settings/{section}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("GET", "/admin/aliases", Access::ThisComputerKeyOrCookie),
        ("POST", "/admin/aliases", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/aliases/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PUT",
            "/admin/aliases/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PATCH",
            "/admin/aliases/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/aliases/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("POST", "/admin/profiles", Access::ThisComputerKeyOrCookie),
        (
            "GET",
            "/admin/profiles/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PUT",
            "/admin/profiles/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "PATCH",
            "/admin/profiles/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        (
            "DELETE",
            "/admin/profiles/{name}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("POST", "/admin/api-keys", Access::ThisComputerKeyOrCookie),
        ("GET", "/admin/api-keys", Access::ThisComputerKeyOrCookie),
        (
            "DELETE",
            "/admin/api-keys/{id}",
            Access::ThisComputerKeyOrCookie,
        ),
        ("POST", "/admin/identity", Access::ThisComputerKeyless),
        ("POST", "/shutdown", Access::ThisComputerKeyOrCookie),
        ("GET", "/auth", Access::ThisComputerRouteChecks),
        ("GET", "/config", Access::ThisComputerNoKey),
        ("GET", "/config/", Access::ThisComputerNoKey),
        ("GET", "/config/{*rest}", Access::ThisComputerNoKey),
        ("GET", "/docs", Access::ThisComputerNoKey),
    ];
    expected.sort_by_key(|(method, pattern, _)| (*pattern, *method));
    assert_eq!(found, expected);
    for (method, pattern, access) in expected {
        let path = pattern
            .replace("{*rest}", "app.js")
            .replace("{tag}", "0123456789ab")
            .replace("{*path}", "api/models")
            .replace("{*id}", "org/name:Q4_K_M")
            .replace("{owner}", "Qwen")
            .replace("{name}", "Qwen3-4B-GGUF")
            .replace("{id}", "7")
            .replace("{key}", "hf_hub")
            .replace("{section}", "server");
        let Found::Route(route, params) = table.find(method, &path) else {
            panic!("{method} {path} is not found");
        };
        assert_eq!(
            (route.method, route.pattern, route.access),
            (method, pattern, access)
        );
        if path == pattern {
            assert_eq!(params, Params::default());
        } else if pattern.contains("{owner}") {
            assert_eq!(params.get("owner"), Some("Qwen"));
            assert_eq!(params.get("name"), Some("Qwen3-4B-GGUF"));
        } else if pattern.contains("{name}") {
            assert_eq!(params.get("name"), Some("Qwen3-4B-GGUF"));
        } else if pattern.contains("{*id}") {
            assert_eq!(params.get("id"), Some("org/name:Q4_K_M"));
        } else if pattern.contains("{id}") {
            assert_eq!(params.get("id"), Some("7"));
        } else if pattern.contains("{key}") {
            assert_eq!(params.get("key"), Some("hf_hub"));
        } else if pattern.contains("{section}") {
            assert_eq!(params.get("section"), Some("server"));
        } else if pattern.contains("{tag}") {
            assert_eq!(params.get("tag"), Some("0123456789ab"));
            assert_eq!(params.get("path"), Some("api/models"));
        } else {
            assert_eq!(params.get("rest"), Some("app.js"));
        }
    }
}
