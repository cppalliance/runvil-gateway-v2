//! Docs made from the code (ENHANCEMENTS.md section 2): the OpenAPI
//! document `GET /openapi.json`, built from the route registry's
//! descriptions by [`openapi`]. A copy is kept in the repository
//! at `docs/openapi.json`, refreshed by `cargo xtask docs`.

pub(crate) mod config_schema;
pub(crate) mod openapi;
mod routes;

#[cfg(test)]
#[path = "docs-tests.rs"]
mod tests;
