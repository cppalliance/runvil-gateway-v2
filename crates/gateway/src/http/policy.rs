//! Transport and security policy (`HttpPolicy` and `PublicTunnelGuard`) used by
//! `http::dispatch` across the main, home-network, and public-tunnel listeners.
//!
//! Contains only the 9 security/transport fields of the HTTP pipeline and zero
//! domain services.

use super::sites::AllowList;
use axum::http::HeaderMap;
use std::fmt;
use std::net::IpAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Identifies a caller arriving through the public tunnel listener (`CF-Connecting-IP`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum PublicCaller {
    /// IPv4 address, or IPv6 /64 prefix.
    Address(IpAddr),
    /// Missing or unparseable `CF-Connecting-IP` header.
    Unknown,
}

impl fmt::Display for PublicCaller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(IpAddr::V4(address)) => write!(f, "{address}"),
            Self::Address(IpAddr::V6(address)) => write!(f, "{address}/64"),
            Self::Unknown => f.write_str("an unknown address"),
        }
    }
}

/// Origin, `Host`, and wrong-key lockout checks for the public tunnel listener,
/// allowing `http` to enforce public-address policy without importing `tunnel`.
pub(crate) trait PublicTunnelGuard: fmt::Debug + Send + Sync {
    /// Whether `origin` matches the running public address.
    fn is_origin(&self, origin: &[u8]) -> bool;

    /// Whether `authority` matches the running public address `Host`.
    fn admits_host(&self, authority: &[u8]) -> bool;

    /// Checks whether the caller in `headers` is currently locked out at `now`.
    fn admit_caller(&self, headers: &HeaderMap, now: Instant) -> Result<PublicCaller, Duration>;

    /// Clears wrong-key failure history for `caller` after a valid key.
    fn note_success(&self, caller: PublicCaller, now: Instant);

    /// Records a wrong-key attempt for `caller`, returning the new lock duration if locked.
    fn note_failure(&self, caller: PublicCaller, now: Instant) -> Option<Duration>;
}

/// Transport and authentication policy enforced before dispatching to any route.
pub(crate) struct HttpPolicy {
    /// Main listener port.
    pub(crate) port: u16,
    /// Primary Gateway bearer key (redacted in `Debug`).
    key: String,
    /// Scoped named API keys checked after the primary key.
    pub(crate) named_keys: Arc<gateway_secrets::NamedKeys>,
    /// Per-run sign-in cookie signer/verifier.
    pub(crate) session: gateway_secrets::Session,
    /// Whether loopback `Host` header validation applies on the main listener.
    pub(crate) check_host: bool,
    /// Whether loopback callers without credentials may use `KeyOrLoopbackTrust` routes.
    pub(crate) trust_loopback: bool,
    /// Maximum request body size in bytes (`[server] max_request_mb`), updated atomically on apply.
    request_limit: AtomicUsize,
    /// Configured cross-origin website allowlist (`[server] cors_origins`).
    pub(crate) allowed_sites: AllowList,
    /// Public-tunnel `Host`, `Origin`, and wrong-key lockout guard.
    pub(crate) public_tunnel: Arc<dyn PublicTunnelGuard>,
}

impl fmt::Debug for HttpPolicy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("HttpPolicy")
            .field("port", &self.port)
            .field("key", &"<redacted>")
            .field("named_keys", &self.named_keys)
            .field("session", &self.session)
            .field("check_host", &self.check_host)
            .field("trust_loopback", &self.trust_loopback)
            .field("request_limit", &self.request_limit())
            .field("allowed_sites", &self.allowed_sites)
            .field("public_tunnel", &self.public_tunnel)
            .finish()
    }
}

impl HttpPolicy {
    #[expect(
        clippy::too_many_arguments,
        reason = "constructs all 9 HTTP policy fields once at startup"
    )]
    pub(crate) fn new(
        port: u16,
        key: impl Into<String>,
        named_keys: Arc<gateway_secrets::NamedKeys>,
        session: gateway_secrets::Session,
        check_host: bool,
        trust_loopback: bool,
        request_limit: usize,
        allowed_sites: AllowList,
        public_tunnel: Arc<dyn PublicTunnelGuard>,
    ) -> Self {
        Self {
            port,
            key: key.into(),
            named_keys,
            session,
            check_host,
            trust_loopback,
            request_limit: AtomicUsize::new(request_limit),
            allowed_sites,
            public_tunnel,
        }
    }

    /// Primary Gateway bearer key.
    pub(crate) fn key(&self) -> &str {
        &self.key
    }

    /// Current maximum request body size in bytes.
    pub(crate) fn request_limit(&self) -> usize {
        self.request_limit.load(Ordering::Relaxed)
    }

    /// Atomically updates the maximum request body size in bytes on config apply.
    pub(crate) fn set_request_limit(&self, bytes: usize) {
        self.request_limit.store(bytes, Ordering::Relaxed);
    }
}
