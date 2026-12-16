//! Slowing down repeated wrong-key tries through the public address (the
//! owner's decision 620; not in the spec). Only requests through the
//! public address's listener count (`http::Listener::Public`); the main
//! and home-network listeners are unchanged.
//!
//! The caller is the address Cloudflare names in `CF-Connecting-IP` on
//! every request through the tunnel: an IPv4 address as it is (an IPv4
//! address written as IPv6 counts as itself), an IPv6 one by its first 64
//! bits, since one IPv6 caller usually holds the whole /64. A request with
//! no such header, or one that can't be read, falls into one bucket shared
//! by all such requests.
//!
//! A failure is a request refused for its key: none, a wrong one, a
//! revoked one or an expired one (the 401). A valid key forgets the
//! address's failures, so a scope refusal (a 403 with a valid key) never
//! counts. After [`TRIES`] failures within [`WINDOW`], the address is
//! locked: every request from it is refused before its key is looked at,
//! for [`FIRST_LOCK`] the first time and twice as long each further time,
//! up to [`LONGEST_LOCK`]; the doubling is forgotten after [`FORGET`]
//! with no failure (counted from the end of the last lock, when that is
//! later). The table lives in memory only, holds at most [`CAP`]
//! addresses (the one touched longest ago goes first) and is emptied when
//! the public address stops. Every method takes the time now, so tests
//! choose it.

use axum::http::HeaderMap;
use std::collections::HashMap;
use std::fmt;
use std::net::IpAddr;
use std::net::Ipv6Addr;
use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::time::Duration;
use std::time::Instant;
/// The header in which Cloudflare names the caller's address.
pub(crate) const CALLER_HEADER: &str = "cf-connecting-ip";

/// How many failures within [`WINDOW`] lock an address.
pub(crate) const TRIES: usize = 5;

/// How far back failures count.
pub(crate) const WINDOW: Duration = Duration::from_mins(10);

/// The first lock's length.
pub(crate) const FIRST_LOCK: Duration = Duration::from_mins(1);

/// The longest lock.
pub(crate) const LONGEST_LOCK: Duration = Duration::from_hours(1);

/// How long with no failure before the doubling is forgotten.
pub(crate) const FORGET: Duration = Duration::from_hours(1);

/// The most addresses kept.
pub(crate) const CAP: usize = 10_000;

/// Who is trying.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Caller {
    /// An IPv4 address, or an IPv6 address's /64 (its last 64 bits zero).
    Address(IpAddr),
    /// No readable `CF-Connecting-IP`: one bucket for all such requests.
    Unknown,
}

impl Caller {
    /// The caller `headers` name: exactly one `CF-Connecting-IP` holding
    /// an address (spaces around it ignored), else [`Caller::Unknown`].
    pub(crate) fn of(headers: &HeaderMap) -> Self {
        let mut values = headers.get_all(CALLER_HEADER).iter();
        let (Some(value), None) = (values.next(), values.next()) else {
            return Self::Unknown;
        };
        let Ok(text) = value.to_str() else {
            return Self::Unknown;
        };
        match text.trim().parse::<IpAddr>() {
            Ok(address) => Self::Address(grouped(address.to_canonical())),
            Err(_) => Self::Unknown,
        }
    }
}

impl fmt::Display for Caller {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(IpAddr::V4(address)) => write!(f, "{address}"),
            Self::Address(IpAddr::V6(address)) => write!(f, "{address}/64"),
            Self::Unknown => f.write_str("an unknown address"),
        }
    }
}

/// `address`, an IPv6 one with its last 64 bits zero.
fn grouped(address: IpAddr) -> IpAddr {
    match address {
        IpAddr::V4(_) => address,
        IpAddr::V6(v6) => IpAddr::V6(Ipv6Addr::from(u128::from(v6) & !u128::from(u64::MAX))),
    }
}

/// What is known of one caller.
#[derive(Debug)]
struct Entry {
    /// Its failures within [`WINDOW`], oldest first.
    failures: Vec<Instant>,
    /// Its last failure.
    last_failure: Instant,
    /// Until when it is locked, if it ever was.
    locked_until: Option<Instant>,
    /// How many locks since the doubling was last forgotten.
    locks: u32,
    /// When it was last touched, for dropping the oldest.
    touched: Instant,
}

impl Entry {
    /// Since when it has been quiet: its last failure, or the end of its
    /// last lock when that is later.
    fn quiet_since(&self) -> Instant {
        self.locked_until
            .map_or(self.last_failure, |until| until.max(self.last_failure))
    }
}

/// The table of wrong-key tries through the public address.
#[derive(Debug, Default)]
pub(in crate::tunnel) struct Tries {
    table: Mutex<HashMap<Caller, Entry>>,
}

impl Tries {
    fn table(&self) -> MutexGuard<'_, HashMap<Caller, Entry>> {
        self.table.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The caller `headers` name ([`Caller::of`]), unless it is locked at
    /// `now`: then how much longer.
    pub(crate) fn admit(&self, headers: &HeaderMap, now: Instant) -> Result<Caller, Duration> {
        let caller = Caller::of(headers);
        self.locked(caller, now).map_or(Ok(caller), Err)
    }

    /// How much longer `caller` is locked at `now`, if it is.
    pub(crate) fn locked(&self, caller: Caller, now: Instant) -> Option<Duration> {
        let table = self.table();
        let until = table.get(&caller)?.locked_until?;
        (until > now).then(|| until.duration_since(now))
    }

    /// Counts a failure from `caller` at `now`: the lock's length when it
    /// locks the caller.
    pub(crate) fn failed(&self, caller: Caller, now: Instant) -> Option<Duration> {
        let mut table = self.table();
        if !table.contains_key(&caller) && table.len() >= CAP {
            let oldest = table
                .iter()
                .min_by_key(|(_, entry)| entry.touched)
                .map(|(caller, _)| *caller);
            if let Some(oldest) = oldest {
                table.remove(&oldest);
            }
        }
        let entry = table.entry(caller).or_insert_with(|| Entry {
            failures: Vec::new(),
            last_failure: now,
            locked_until: None,
            locks: 0,
            touched: now,
        });
        entry.touched = now;
        if entry.locked_until.is_some_and(|until| until > now) {
            // A request let through just before the lock: already locked.
            return None;
        }
        if now.saturating_duration_since(entry.quiet_since()) >= FORGET {
            entry.locks = 0;
        }
        entry
            .failures
            .retain(|at| now.saturating_duration_since(*at) < WINDOW);
        entry.failures.push(now);
        entry.last_failure = now;
        if entry.failures.len() < TRIES {
            return None;
        }
        entry.failures.clear();
        let length = lock_length(entry.locks);
        entry.locks = entry.locks.saturating_add(1);
        entry.locked_until = Some(now + length);
        Some(length)
    }

    /// A valid key from `caller`: its failures are forgotten (the
    /// doubling is not).
    pub(crate) fn succeeded(&self, caller: Caller, now: Instant) {
        let mut table = self.table();
        let forget = match table.get_mut(&caller) {
            None => return,
            Some(entry) => {
                entry.failures.clear();
                entry.touched = now;
                entry.locks == 0
            }
        };
        if forget {
            table.remove(&caller);
        }
    }

    /// Forgets everything (the public address stopped).
    pub(crate) fn clear(&self) {
        self.table().clear();
    }

    /// How many callers are kept.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.table().len()
    }
}

/// The length of the lock after `locks` earlier ones.
fn lock_length(locks: u32) -> Duration {
    let times = 1u32.checked_shl(locks).unwrap_or(u32::MAX);
    FIRST_LOCK.saturating_mul(times).min(LONGEST_LOCK)
}

#[cfg(test)]
#[path = "tries-tests.rs"]
mod tests;
