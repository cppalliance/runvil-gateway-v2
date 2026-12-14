//! Focused tests compile the production parsing and session ownership
//! modules directly, without the unrelated executable's unit tests.

#[path = "speech/realtime/registry.rs"]
mod registry;
#[path = "chat/sse.rs"]
mod sse;
