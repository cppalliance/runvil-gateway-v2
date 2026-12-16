use super::*;
use reqwest::header::HeaderMap;
use reqwest::header::HeaderValue;
use std::time::Duration;
use std::time::Instant;
fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.insert(*name, HeaderValue::from_static(value));
    }
    map
}

#[test]
fn s13_9_rate_limit_is_recognised() {
    let none = headers(&[]);
    assert_eq!(rate_limit(429, &none, b"", 0), Some(DEFAULT));
    assert_eq!(
        rate_limit(403, &headers(&[("retry-after", "30")]), b"", 0),
        Some(Duration::from_secs(30))
    );
    assert_eq!(
        rate_limit(403, &headers(&[("x-ratelimit-remaining", "0")]), b"", 0),
        Some(DEFAULT)
    );
    assert_eq!(
        rate_limit(403, &none, b"API Rate Limit exceeded for 1.2.3.4", 0),
        Some(DEFAULT)
    );
    assert_eq!(
        rate_limit(
            403,
            &none,
            b"You have triggered an ABUSE DETECTION mechanism",
            0
        ),
        Some(DEFAULT)
    );
    // Only in the first 2048 bytes.
    let mut late = vec![b' '; 2048];
    late.extend_from_slice(b"rate limit");
    assert_eq!(rate_limit(403, &none, &late, 0), None);
    // A plain 403, another status, or remaining requests: no hold.
    assert_eq!(rate_limit(403, &none, b"forbidden", 0), None);
    assert_eq!(
        rate_limit(403, &headers(&[("x-ratelimit-remaining", "5")]), b"", 0),
        None
    );
    assert_eq!(
        rate_limit(500, &headers(&[("retry-after", "30")]), b"", 0),
        None
    );
    assert_eq!(rate_limit(404, &none, b"rate limit", 0), None);
}

#[test]
fn s13_9_hold_length_and_never_shortened() {
    let reset = headers(&[
        ("x-ratelimit-remaining", "0"),
        ("x-ratelimit-reset", "1100"),
    ]);
    assert_eq!(
        rate_limit(403, &reset, b"", 1000),
        Some(Duration::from_secs(100))
    );
    // A reset already past is a hold of 0.
    assert_eq!(rate_limit(403, &reset, b"", 2000), Some(Duration::ZERO));
    // A number that cannot be read: 15 minutes.
    assert_eq!(
        rate_limit(429, &headers(&[("retry-after", "soon")]), b"", 0),
        Some(DEFAULT)
    );
    assert_eq!(
        rate_limit(429, &headers(&[("x-ratelimit-reset", "never")]), b"", 0),
        Some(DEFAULT)
    );
    // At most an hour.
    assert_eq!(
        rate_limit(429, &headers(&[("retry-after", "99999")]), b"", 0),
        Some(LONGEST)
    );

    let hold = Hold::default();
    let now = Instant::now();
    assert_eq!(hold.remaining_at(now), None);
    hold.start_at(now, Duration::from_secs(600));
    hold.start_at(now, Duration::from_secs(60));
    assert_eq!(hold.remaining_at(now), Some(Duration::from_secs(600)));
    hold.start_at(now, Duration::from_secs(7200));
    assert_eq!(hold.remaining_at(now), Some(LONGEST));
    assert_eq!(hold.remaining_at(now + LONGEST), None);
    assert_eq!(
        hold_text(Duration::from_millis(59_100)),
        "GitHub is rate limiting the Gateway's requests; asking again in 60 s"
    );
}
