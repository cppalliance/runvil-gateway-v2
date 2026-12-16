use super::CHECKS_PER_HOUR;
use super::Callers;
use super::Checked;
use super::HOUR;
use super::Kept;
use super::Key;
use super::MAX_CALLERS;
use super::MAX_KEPT;
use super::SHORT;
use super::Status;
use super::kept_for;
use std::net::IpAddr;
use std::net::Ipv4Addr;
use std::time::Duration;
use std::time::Instant;
fn key(n: usize) -> Key {
    let mut hash = [0; 32];
    hash[..8].copy_from_slice(&(n as u64).to_le_bytes());
    (hash, "https://huggingface.co".to_owned())
}

fn answer(status: Status, retry: Option<u64>) -> Checked {
    Checked {
        status,
        retry_after_seconds: retry,
    }
}

fn ip(n: u32) -> IpAddr {
    IpAddr::V4(Ipv4Addr::from(0x0a00_0000 + n))
}

#[test]
fn s17_10_valid_and_invalid_are_kept_an_hour_the_others_15_seconds_or_retry_after() {
    assert_eq!(HOUR, Duration::from_secs(3600));
    assert_eq!(SHORT, Duration::from_secs(15));
    let valid = answer(Status::Valid, None);
    let invalid = answer(Status::Invalid, None);
    let limited = answer(Status::RateLimited, Some(60));
    let unavailable = answer(Status::Unavailable, None);
    assert_eq!(kept_for(&valid, None), HOUR);
    assert_eq!(kept_for(&invalid, Some(99_999)), HOUR);
    assert_eq!(kept_for(&unavailable, None), SHORT);
    assert_eq!(kept_for(&unavailable, Some(5)), SHORT);
    assert_eq!(kept_for(&unavailable, Some(100)), Duration::from_secs(100));
    assert_eq!(kept_for(&limited, Some(60)), Duration::from_secs(60));
    assert_eq!(kept_for(&limited, None), SHORT);
    let now = Instant::now();
    let mut kept = Kept::default();
    kept.keep(key(1), valid, kept_for(&valid, None), now);
    kept.keep(key(2), unavailable, kept_for(&unavailable, None), now);
    assert_eq!(
        kept.get(&key(1), now + Duration::from_secs(3599)),
        Some(valid)
    );
    assert_eq!(kept.get(&key(1), now + HOUR), None);
    assert_eq!(
        kept.get(&key(2), now + Duration::from_secs(14)),
        Some(unavailable)
    );
    assert_eq!(kept.get(&key(2), now + SHORT), None);
    assert_eq!(kept.get(&key(3), now), None);
    // The same token at another address is another answer.
    let mut elsewhere = key(1);
    elsewhere.1 = "https://hf-mirror.example".to_owned();
    assert_eq!(kept.get(&elsewhere, now), None);
}

#[test]
fn s17_10_at_most_4096_answers_expired_ones_dropped_first() {
    assert_eq!(MAX_KEPT, 4096);
    let now = Instant::now();
    let valid = answer(Status::Valid, None);
    let mut kept = Kept::default();
    kept.keep(key(0), valid, SHORT, now);
    for n in 1..MAX_KEPT {
        kept.keep(key(n), valid, HOUR, now);
    }
    // Full: a new one is not kept.
    kept.keep(key(MAX_KEPT), valid, HOUR, now);
    assert_eq!(kept.get(&key(MAX_KEPT), now), None);
    assert_eq!(kept.get(&key(0), now), Some(valid));
    // Once the first has expired, it makes room.
    let later = now + SHORT;
    kept.keep(key(MAX_KEPT), valid, HOUR, later);
    assert_eq!(kept.get(&key(MAX_KEPT), later), Some(valid));
    assert_eq!(kept.get(&key(1), later), Some(valid));
}

#[test]
fn s17_10_three_checks_per_caller_address_in_any_hour() {
    assert_eq!(CHECKS_PER_HOUR, 3);
    let now = Instant::now();
    let mut callers = Callers::default();
    let minute = Duration::from_secs(60);
    for n in 0..3 {
        assert_eq!(callers.take(ip(1), now + minute * n), Ok(()));
    }
    // The fourth waits until the oldest is an hour old, plus 1 second.
    assert_eq!(callers.take(ip(1), now), Err(3601));
    assert_eq!(callers.take(ip(1), now + minute * 2), Err(3481));
    assert_eq!(callers.take(ip(1), now + minute * 10), Err(3001));
    // Another address has its own three.
    assert_eq!(callers.take(ip(2), now), Ok(()));
    // An hour after the oldest, one more.
    assert_eq!(callers.take(ip(1), now + HOUR), Ok(()));
    assert_eq!(callers.take(ip(1), now + HOUR), Err(61));
}

#[test]
fn s17_10_at_most_4096_caller_addresses_then_3600() {
    assert_eq!(MAX_CALLERS, 4096);
    let now = Instant::now();
    let mut callers = Callers::default();
    for n in 0..4096 {
        assert_eq!(callers.take(ip(n), now), Ok(()));
    }
    assert_eq!(callers.take(ip(5000), now), Err(3600));
    // A tracked address still has checks left.
    assert_eq!(callers.take(ip(7), now), Ok(()));
    // Once the old ones are an hour old, they are dropped for new ones.
    assert_eq!(callers.take(ip(5000), now + HOUR), Ok(()));
}

#[test]
fn s3_15_what_is_kept_never_shows_a_hash() {
    let now = Instant::now();
    let mut kept = Kept::default();
    kept.keep(key(255), answer(Status::Valid, None), HOUR, now);
    let shown = format!("{kept:?}");
    assert!(!shown.contains("255"), "{shown}");
    assert!(!shown.contains("huggingface"), "{shown}");
}

#[test]
fn s17_10_every_loopback_address_is_one_caller() {
    let now = Instant::now();
    let mut callers = Callers::default();
    let loopbacks: Vec<IpAddr> = ["127.0.0.1", "127.0.0.2", "::1", "::ffff:127.0.0.3"]
        .iter()
        .map(|text| text.parse().unwrap())
        .collect();
    for caller in &loopbacks[..3] {
        assert_eq!(callers.take(*caller, now), Ok(()), "{caller}");
    }
    for caller in &loopbacks {
        assert_eq!(callers.take(*caller, now), Err(3601), "{caller}");
    }
    // Nor do they fill the table: they hold one place of the 4,096.
    for n in 0..4095 {
        assert_eq!(callers.take(ip(n), now), Ok(()));
    }
    assert_eq!(callers.take(ip(9000), now), Err(3600));
}

#[test]
fn s17_10_a_check_given_back_does_not_count() {
    let now = Instant::now();
    let mut callers = Callers::default();
    let second = now + Duration::from_secs(1);
    for made in [now, second, now] {
        assert_eq!(callers.take(ip(1), made), Ok(()));
    }
    assert!(callers.take(ip(1), second).is_err());
    callers.give_back(ip(1), second);
    assert_eq!(callers.take(ip(1), second), Ok(()));
    assert!(callers.take(ip(1), second).is_err());
    // Giving back what was never taken changes nothing.
    callers.give_back(ip(2), now);
    callers.give_back(ip(1), now + HOUR);
    assert!(callers.take(ip(1), second).is_err());
}

#[test]
fn s17_10_a_kept_wait_counts_down_and_never_below_1() {
    let now = Instant::now();
    let mut kept = Kept::default();
    let limited = answer(Status::RateLimited, Some(120));
    kept.keep(key(1), limited, kept_for(&limited, Some(120)), now);
    assert_eq!(kept.get(&key(1), now), Some(limited));
    assert_eq!(
        kept.get(&key(1), now + Duration::from_secs(100)),
        Some(answer(Status::RateLimited, Some(20)))
    );
    assert_eq!(
        kept.get(&key(1), now + Duration::from_millis(99_500)),
        Some(answer(Status::RateLimited, Some(21)))
    );
    assert_eq!(
        kept.get(&key(1), now + Duration::from_millis(119_500)),
        Some(answer(Status::RateLimited, Some(1)))
    );
    assert_eq!(kept.get(&key(1), now + Duration::from_secs(120)), None);
    // A wait shorter than the 15 seconds kept stays at 1 until then.
    let short = answer(Status::RateLimited, Some(5));
    kept.keep(key(2), short, kept_for(&short, Some(5)), now);
    assert_eq!(
        kept.get(&key(2), now + Duration::from_secs(10)),
        Some(answer(Status::RateLimited, Some(1)))
    );
    // An answer without a wait keeps none.
    let unknown = answer(Status::RateLimited, None);
    kept.keep(key(3), unknown, SHORT, now);
    assert_eq!(
        kept.get(&key(3), now + Duration::from_secs(5)),
        Some(unknown)
    );
}
