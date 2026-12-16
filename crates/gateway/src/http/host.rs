//! Which names stand for this computer. While the
//! Gateway listens on a loopback address, a request must name this computer
//! and the port it listens on ([`admitted`]). Wherever that check does not
//! apply (the home-network listener, a main listener bound off loopback), a
//! `Host` naming anything else is still served, but earns nothing: only a
//! `Host` that names this computer ([`ThisComputer::own_host`]) can make an
//! `Origin` the Gateway's own or let a request in without a key.
//! This computer's own network address is the one the request
//! arrived at ([`Arrived`]): no list of every address is kept.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use axum::http::Request;
use axum::http::header::HOST;

/// The address on this computer a request's connection arrived at, put on
/// each request by the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Arrived(pub(crate) SocketAddr);

/// What names this computer for one request: the port of the listener it
/// came through (unknown: nothing names it) and the address it arrived at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::http) struct ThisComputer {
    /// The listener's port.
    pub(in crate::http) port: Option<u16>,
    /// The address on this computer the request arrived at.
    pub(in crate::http) own: Option<IpAddr>,
}

impl ThisComputer {
    /// Whether `authority` names this computer: `127.0.0.1`, `[::1]`,
    /// `localhost` (letter case ignored) or the address the request arrived
    /// at, with the listener's port written out.
    pub(crate) fn names(&self, authority: &[u8]) -> bool {
        self.port
            .is_some_and(|port| names(authority, port, self.own))
    }

    /// The request's `Host`, without surrounding spaces, when it names this
    /// computer: every `Host` header, and the authority of an absolute
    /// request target, must, and there must be a `Host` header.
    pub(crate) fn own_host<'r, B>(&self, request: &'r Request<B>) -> Option<&'r [u8]> {
        if let Some(authority) = request.uri().authority()
            && !self.names(authority.as_str().as_bytes())
        {
            return None;
        }
        let mut hosts = request.headers().get_all(HOST).iter();
        let first = hosts.next()?.as_bytes().trim_ascii();
        (self.names(first) && hosts.all(|host| self.names(host.as_bytes().trim_ascii())))
            .then_some(first)
    }
}

/// Whether `authority` (a `Host` header's value, or a request target's
/// authority) is `127.0.0.1:<port>`, `[::1]:<port>` or `localhost:<port>`
/// (letter case ignored for `localhost`).
pub(crate) fn admitted(authority: &[u8], port: u16) -> bool {
    names(authority, port, None)
}

/// Whether `authority` is one of the three names of [`admitted`], or `own`
/// (written as an IPv4 address, or an IPv6 one in brackets), with `port`.
fn names(authority: &[u8], port: u16, own: Option<IpAddr>) -> bool {
    let Some((host, named_port)) = split(authority) else {
        return false;
    };
    named_port == port
        && (host == b"127.0.0.1"
            || host == b"[::1]"
            || host.eq_ignore_ascii_case(b"localhost")
            || own.is_some_and(|own| {
                address(host).is_some_and(|named| named.to_canonical() == own.to_canonical())
            }))
}

/// `authority`'s host and the port written after its last `:`, when that
/// port is a number from 0 to 65535 written in digits only.
fn split(authority: &[u8]) -> Option<(&[u8], u16)> {
    let colon = authority.iter().rposition(|&byte| byte == b':')?;
    let (host, digits) = (authority.get(..colon)?, authority.get(colon + 1..)?);
    if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
        return None;
    }
    let port = std::str::from_utf8(digits).ok()?.parse::<u16>().ok()?;
    Some((host, port))
}

/// The address `host` writes: four numbers for IPv4 (no other form), an
/// IPv6 address in brackets.
fn address(host: &[u8]) -> Option<IpAddr> {
    let text = std::str::from_utf8(host).ok()?;
    match text
        .strip_prefix('[')
        .and_then(|rest| rest.strip_suffix(']'))
    {
        Some(inner) => inner.parse::<Ipv6Addr>().ok().map(IpAddr::V6),
        None => text.parse::<Ipv4Addr>().ok().map(IpAddr::V4),
    }
}

#[cfg(test)]
#[path = "host-tests.rs"]
mod tests;
