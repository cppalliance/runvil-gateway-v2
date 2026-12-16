//! Every route that changes something, for the security checks of
//! `security.rs` and `security/cross_site.rs`. Split from `security.rs` to
//!

/// Every route the Gateway serves that changes something, with a body
/// it would act on.
pub(super) const CHANGING: [(&str, &str, Option<&str>); 44] = [
    (
        "POST",
        "/v1/chat/completions",
        Some(r#"{"model": "m", "messages": [{"role": "user", "content": "hi"}]}"#),
    ),
    ("POST", "/admin/load-model", Some(r#"{"model": "m"}"#)),
    ("POST", "/admin/unload-model", Some(r#"{"model": "m"}"#)),
    (
        "POST",
        "/admin/downloads",
        Some(r#"{"source": "org/repo:Q4_K_M"}"#),
    ),
    ("DELETE", "/admin/downloads/1", None),
    (
        "POST",
        "/admin/library/remove",
        Some(r#"{"repo": "org/repo", "version": "Q4_K_M"}"#),
    ),
    (
        "POST",
        "/admin/library/remove-preview",
        Some(r#"{"repo": "org/repo"}"#),
    ),
    (
        "POST",
        "/admin/llama/install",
        Some(r#"{"backend": "cpu"}"#),
    ),
    ("POST", "/admin/llama/update", Some(r#"{"force": true}"#)),
    (
        "POST",
        "/admin/llama/backend",
        Some(r#"{"backend": "cpu"}"#),
    ),
    ("POST", "/admin/reveal", Some(r#"{"model": "org/repo"}"#)),
    (
        "POST",
        "/admin/caches/clear",
        Some(r#"{"keys": ["gateway_runtime"]}"#),
    ),
    (
        "PUT",
        "/admin/config",
        Some(r#"{"config": {"config-version": 0, "local": {"max_loaded_models": 3}}}"#),
    ),
    (
        "PUT",
        "/admin/settings/local",
        Some(r#"{"max_loaded_models": 3}"#),
    ),
    (
        "PATCH",
        "/admin/settings/local",
        Some(r#"{"max_loaded_models": 3}"#),
    ),
    (
        "POST",
        "/admin/local-models",
        Some(r#"{"name": "m", "source": "D:/m.gguf"}"#),
    ),
    (
        "PUT",
        "/admin/local-models?name=m",
        Some(r#"{"source": "D:/m.gguf"}"#),
    ),
    (
        "PATCH",
        "/admin/local-models?name=m",
        Some(r#"{"context": 4096}"#),
    ),
    ("DELETE", "/admin/local-models?name=m", None),
    (
        "POST",
        "/admin/models",
        Some(r#"{"name": "m", "context": 1, "endpoints": ["e"]}"#),
    ),
    (
        "PUT",
        "/admin/models?name=m",
        Some(r#"{"context": 1, "endpoints": ["e"]}"#),
    ),
    ("PATCH", "/admin/models?name=m", Some(r#"{"context": 1}"#)),
    ("DELETE", "/admin/models?name=m", None),
    (
        "POST",
        "/admin/stt-models",
        Some(r#"{"name": "s", "role": "interim", "source": "D:/s.bin"}"#),
    ),
    (
        "PUT",
        "/admin/stt-models?name=s",
        Some(r#"{"role": "interim", "source": "D:/s.bin"}"#),
    ),
    (
        "PATCH",
        "/admin/stt-models?name=s",
        Some(r#"{"role": "final"}"#),
    ),
    ("DELETE", "/admin/stt-models?name=s", None),
    (
        "PATCH",
        "/admin/endpoints/e",
        Some(r#"{"protocol": "openai"}"#),
    ),
    (
        "POST",
        "/admin/aliases",
        Some(r#"{"name": "a", "model": "m"}"#),
    ),
    ("PUT", "/admin/aliases/a", Some(r#"{"model": "m"}"#)),
    ("PATCH", "/admin/aliases/a", Some(r#"{"model": "m"}"#)),
    ("DELETE", "/admin/aliases/a", None),
    (
        "POST",
        "/admin/profiles",
        Some(r#"{"name": "p", "models": []}"#),
    ),
    ("PUT", "/admin/profiles/p", Some(r#"{"models": []}"#)),
    ("PATCH", "/admin/profiles/p", Some(r#"{"models": []}"#)),
    ("DELETE", "/admin/profiles/p", None),
    (
        "PUT",
        "/admin/hf/token",
        Some(r#"{"token": "hf_cross_site_token"}"#),
    ),
    ("DELETE", "/admin/hf/token", None),
    (
        "PUT",
        "/admin/secrets/hf.token",
        Some(r#"{"value": "hf_cross_site_secret"}"#),
    ),
    ("DELETE", "/admin/secrets/hf.token", None),
    ("POST", "/admin/hf/token/validate", None),
    ("POST", "/admin/config-revert", None),
    ("POST", "/admin/config-apply", None),
    ("POST", "/shutdown", None),
];
