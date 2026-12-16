//! The wrong-key table (the owner's decision 620), on a clock the tests
//! choose: no test sleeps.

use super::CAP;
use super::Caller;
use super::Tries;
use axum::http::HeaderMap;
use axum::http::HeaderValue;
use std::net::IpAddr;
use std::time::Duration;
use std::time::Instant;
const MINUTE: Duration = Duration::from_secs(60);

fn caller(text: &str) -> Caller {
    Caller::Address(text.parse::<IpAddr>().unwrap())
}

/// `count` failures from `who`, one second apart from `at`; the lock the
/// last one gave, if any.
fn fail(tries: &Tries, who: Caller, at: Instant, count: u32) -> Option<Duration> {
    let mut locked = None;
    for n in 0..count {
        locked = tries.failed(who, at + Duration::from_secs(u64::from(n)));
    }
    locked
}

#[test]
fn d620_five_failures_within_ten_minutes_lock_the_address_for_a_minute() {
    let tries = Tries::default();
    let start = Instant::now();
    let who = caller("203.0.113.7");
    assert_eq!(fail(&tries, who, start, 4), None);
    assert_eq!(tries.locked(who, start + MINUTE), None);
    let fifth = start + 9 * MINUTE;
    assert_eq!(tries.failed(who, fifth), Some(MINUTE));
    assert_eq!(tries.locked(who, fifth), Some(MINUTE));
    assert_eq!(
        tries.locked(who, fifth + Duration::from_secs(20)),
        Some(Duration::from_secs(40))
    );
    assert_eq!(tries.locked(who, fifth + MINUTE), None);
    // Another address is not locked.
    assert_eq!(tries.locked(caller("203.0.113.8"), fifth), None);
}

#[test]
fn d620_failures_older_than_ten_minutes_no_longer_count() {
    let tries = Tries::default();
    let start = Instant::now();
    let who = caller("203.0.113.7");
    // Four failures, a minute apart.
    for n in 0..4 {
        assert_eq!(tries.failed(who, start + n * MINUTE), None);
    }
    // Ten minutes after the first, it no longer counts: four in the window.
    let later = start + 10 * MINUTE;
    assert_eq!(tries.failed(who, later), None);
    assert_eq!(tries.locked(who, later), None);
    // One more while the other four are within ten minutes locks it.
    assert_eq!(
        tries.failed(who, later + Duration::from_secs(30)),
        Some(MINUTE)
    );
}

#[test]
fn d620_each_further_lock_doubles_up_to_sixty_minutes() {
    let tries = Tries::default();
    let who = caller("203.0.113.7");
    let mut at = Instant::now();
    let mut lengths = Vec::new();
    for _ in 0..9 {
        let length = fail(&tries, who, at, 5).unwrap();
        lengths.push(length.as_secs() / 60);
        // The next tries start as the lock ends.
        at += Duration::from_secs(4) + length;
        assert_eq!(tries.locked(who, at), None);
    }
    assert_eq!(lengths, [1, 2, 4, 8, 16, 32, 60, 60, 60]);
}

#[test]
fn d620_the_doubling_is_forgotten_after_sixty_minutes_without_a_failure() {
    let tries = Tries::default();
    let who = caller("203.0.113.7");
    let start = Instant::now();
    assert_eq!(fail(&tries, who, start, 5), Some(MINUTE));
    // The lock ends a minute later; 59 minutes on, it still doubles.
    let soon = start + MINUTE + 59 * MINUTE;
    assert_eq!(fail(&tries, who, soon, 5), Some(2 * MINUTE));
    // 60 minutes after that lock ended with no failure: a minute again.
    let late = soon + Duration::from_secs(4) + 2 * MINUTE + 60 * MINUTE;
    assert_eq!(fail(&tries, who, late, 5), Some(MINUTE));
}

#[test]
fn d620_a_valid_key_forgets_the_failures_but_not_the_doubling() {
    let tries = Tries::default();
    let who = caller("203.0.113.7");
    let start = Instant::now();
    assert_eq!(fail(&tries, who, start, 4), None);
    tries.succeeded(who, start + Duration::from_secs(5));
    assert_eq!(tries.len(), 0);
    assert_eq!(fail(&tries, who, start + Duration::from_secs(6), 4), None);
    assert_eq!(tries.locked(who, start + MINUTE), None);
    // Locked once, a valid key later keeps the doubling.
    let at = start + 2 * MINUTE;
    assert_eq!(tries.failed(who, at), Some(MINUTE));
    tries.succeeded(who, at + 2 * MINUTE);
    assert_eq!(fail(&tries, who, at + 3 * MINUTE, 5), Some(2 * MINUTE));
}

#[test]
fn d620_requests_with_no_readable_address_share_one_bucket() {
    let mut headers = HeaderMap::new();
    assert_eq!(Caller::of(&headers), Caller::Unknown);
    for bad in [
        "",
        "not an address",
        "203.0.113.7, 198.51.100.1",
        "203.0.113.7:443",
        "[2001:db8::1]:443",
        "2001:db8::1%2",
    ] {
        headers.insert("cf-connecting-ip", HeaderValue::from_static(bad));
        assert_eq!(Caller::of(&headers), Caller::Unknown, "{bad}");
    }
    headers.insert(
        "cf-connecting-ip",
        HeaderValue::from_bytes(b"203.0.113.\xff").unwrap(),
    );
    assert_eq!(Caller::of(&headers), Caller::Unknown);
    // Two of them: unreadable too.
    headers.insert("cf-connecting-ip", HeaderValue::from_static("203.0.113.7"));
    headers.append("cf-connecting-ip", HeaderValue::from_static("203.0.113.8"));
    assert_eq!(Caller::of(&headers), Caller::Unknown);
    // All of them count together.
    let tries = Tries::default();
    let start = Instant::now();
    assert_eq!(fail(&tries, Caller::Unknown, start, 5), Some(MINUTE));
    assert!(
        tries
            .locked(Caller::Unknown, start + Duration::from_secs(5))
            .is_some()
    );
    assert_eq!(Caller::Unknown.to_string(), "an unknown address");
}

#[test]
fn d620_an_ipv6_caller_counts_by_its_64_and_mapped_ipv4_as_ipv4() {
    let of = |text: &'static str| {
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_static(text));
        Caller::of(&headers)
    };
    assert_eq!(of(" 203.0.113.7 "), caller("203.0.113.7"));
    assert_eq!(of("::ffff:203.0.113.7"), caller("203.0.113.7"));
    assert_eq!(of("2001:db8:1:2:aaaa::1"), caller("2001:db8:1:2::"));
    assert_eq!(
        of("2001:db8:1:2:ffff:ffff:ffff:ffff"),
        caller("2001:db8:1:2::")
    );
    assert_ne!(of("2001:db8:1:3::1"), caller("2001:db8:1:2::"));
    assert_eq!(of("2001:db8:1:2::9").to_string(), "2001:db8:1:2::/64");
    assert_eq!(of("203.0.113.7").to_string(), "203.0.113.7");
    // Five addresses of one /64 lock all of it.
    let tries = Tries::default();
    let start = Instant::now();
    for n in 1..=5u64 {
        let text = format!("2001:db8:1:2::{n}");
        let mut headers = HeaderMap::new();
        headers.insert("cf-connecting-ip", HeaderValue::from_str(&text).unwrap());
        let locked = tries.failed(Caller::of(&headers), start + Duration::from_secs(n));
        assert_eq!(locked.is_some(), n == 5, "{text}");
    }
    assert!(
        tries
            .locked(of("2001:db8:1:2:ffff::1"), start + Duration::from_secs(6))
            .is_some()
    );
    assert_eq!(
        tries.locked(of("2001:db8:1:3::1"), start + Duration::from_secs(6)),
        None
    );
}

#[test]
fn d620_the_table_keeps_at_most_ten_thousand_addresses_dropping_the_oldest() {
    let tries = Tries::default();
    let start = Instant::now();
    let address = |n: u32| Caller::Address(IpAddr::from(n.to_be_bytes()));
    // The first address is locked, then 9,999 others fail once each.
    assert_eq!(fail(&tries, address(0), start, 5), Some(MINUTE));
    for n in 1..u32::try_from(CAP).unwrap() {
        assert_eq!(
            tries.failed(address(n), start + Duration::from_secs(10)),
            None
        );
    }
    assert_eq!(tries.len(), CAP);
    assert!(
        tries
            .locked(address(0), start + Duration::from_secs(10))
            .is_some()
    );
    // One more: the one touched longest ago goes.
    let more = address(u32::try_from(CAP).unwrap());
    tries.failed(more, start + Duration::from_secs(11));
    assert_eq!(tries.len(), CAP);
    assert_eq!(
        tries.locked(address(0), start + Duration::from_secs(11)),
        None
    );
}

#[test]
fn d620_clearing_forgets_every_address() {
    let tries = Tries::default();
    let who = caller("203.0.113.7");
    let start = Instant::now();
    assert_eq!(fail(&tries, who, start, 5), Some(MINUTE));
    tries.clear();
    assert_eq!(tries.len(), 0);
    assert_eq!(tries.locked(who, start + Duration::from_secs(5)), None);
}
