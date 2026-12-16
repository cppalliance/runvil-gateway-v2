use super::*;
use time::Date;
use time::Month;
#[test]
fn s13_24_update_available_rule() {
    // Empty or the same: no.
    assert!(!update_available("", "b2"));
    assert!(!update_available("b1", ""));
    assert!(!update_available("b12503", "b12503"));
    // By build number, never a downgrade.
    assert!(update_available("b12503", "b12600"));
    assert!(!update_available("b12600", "b12503"));
    assert!(update_available("b999", "b1000"));
    // The same number: yes only if the latest is not the plain b<number>.
    assert!(update_available("b12503", "b12503-hotfix"));
    assert!(!update_available("b12503-hotfix", "b12503"));
    // Either without a number: yes.
    assert!(update_available("v1.0", "b12503"));
    assert!(update_available("b12503", "latest"));
}

#[test]
fn s13_24_age_days_and_stale() {
    let today = Date::from_calendar_date(2026, Month::November, 21).unwrap();
    assert_eq!(age_days("2026-11-18T08:28:45Z", today), Some(3));
    assert_eq!(age_days("2026-11-21T23:59:59Z", today), Some(0));
    assert_eq!(age_days("2025-11-21T00:00:00Z", today), Some(365));
    assert_eq!(age_days("not a date", today), None);
    assert_eq!(age_days("2026-13-01T00:00:00Z", today), None);
    assert!(stale(true, Some(3)));
    assert!(!stale(true, Some(2)));
    assert!(!stale(false, Some(30)));
    assert!(!stale(true, None));
}
