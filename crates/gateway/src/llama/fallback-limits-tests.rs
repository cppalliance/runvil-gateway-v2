use super::NOT_READ;
use super::Reading;
use super::for_card;
use crate::llama::server::Limits;
use std::time::Duration;
const GIB: u64 = 1 << 30;

fn limits(stall: u64, max: u64) -> Limits {
    Limits {
        stall: Duration::from_secs(stall),
        max: Duration::from_secs(max),
    }
}

#[test]
fn s13_36_other_readings_use_w_and_three_w_or_180_s_per_gib() {
    // The defaults (W 600 s, T 3600 s): a small model gets 3 × W.
    assert_eq!(
        for_card(NOT_READ, true, limits(600, 3600), GIB),
        limits(600, 1800)
    );
    // 15 GiB: 2700 s, more than 3 × W.
    assert_eq!(
        for_card(Reading::Error, true, limits(600, 3600), 15 * GIB),
        limits(600, 2700)
    );
    // Never above T.
    assert_eq!(
        for_card(Reading::Devices, true, limits(600, 3600), 40 * GIB),
        limits(600, 3600)
    );
    assert_eq!(
        for_card(Reading::NoDevice, false, limits(10, 20), 0),
        limits(10, 20)
    );
    // Half a GiB: 90 s.
    assert_eq!(
        for_card(NOT_READ, true, limits(20, 3600), GIB / 2),
        limits(20, 90)
    );
}

#[test]
fn s13_36_after_a_suspect_reading_the_first_window_is_at_most_300_s() {
    for reading in [Reading::Timeout, Reading::Crashed] {
        // First start: min(W, 300); total max(window, 60 s per GiB).
        assert_eq!(
            for_card(reading, true, limits(600, 3600), GIB),
            limits(300, 300)
        );
        assert_eq!(
            for_card(reading, true, limits(600, 3600), 10 * GIB),
            limits(300, 600)
        );
        assert_eq!(
            for_card(reading, true, limits(120, 3600), GIB),
            limits(120, 120)
        );
        // Later starts keep W.
        assert_eq!(
            for_card(reading, false, limits(600, 3600), GIB),
            limits(600, 600)
        );
        // Never above T.
        assert_eq!(
            for_card(reading, true, limits(600, 200), GIB),
            limits(300, 200)
        );
    }
}
