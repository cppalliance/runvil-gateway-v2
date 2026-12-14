//! The Gateway's log routes (`routes`) and in-memory request monitor
//! (`monitor`, S-21.14 to S-21.24). Log writing, rotation, secret masking,
//! cursor reads, and ZIP export live in `gateway-platform`.

pub(crate) mod monitor;
mod routes;
