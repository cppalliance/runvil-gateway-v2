use super::FRACTION;
use super::NOT_BOOLEAN;
use super::NOT_WHOLE;
use super::boolean;
use super::whole;
use serde_json::json;
#[test]
fn s5_6_whole_numbers_are_read_from_numbers_booleans_and_digit_text() {
    assert_eq!(whole(&json!(3)), Ok(3));
    assert_eq!(whole(&json!(-4)), Ok(-4));
    assert_eq!(whole(&json!(2.0)), Ok(2));
    assert_eq!(whole(&json!(true)), Ok(1));
    assert_eq!(whole(&json!(false)), Ok(0));
    assert_eq!(whole(&json!(" 12 ")), Ok(12));
    assert_eq!(whole(&json!("+7")), Ok(7));
    assert_eq!(whole(&json!("-7")), Ok(-7));
    assert_eq!(whole(&json!(u64::MAX)), Ok(i64::MAX));
    assert_eq!(whole(&json!("99999999999999999999")), Ok(i64::MAX));
    assert_eq!(whole(&json!(1e300)), Ok(i64::MAX));
    assert_eq!(whole(&json!(-1e300)), Ok(i64::MIN));
    assert_eq!(whole(&json!(2.5)), Err(FRACTION));
    for not in [
        json!("2.5"),
        json!("x"),
        json!(""),
        json!("-"),
        json!(null),
        json!([1]),
        json!({}),
    ] {
        assert_eq!(whole(&not), Err(NOT_WHOLE), "{not}");
    }
    assert_eq!(FRACTION, "must be a whole number, not a fraction");
    assert_eq!(NOT_WHOLE, "must be a whole number");
}

#[test]
fn s5_6_booleans_are_read_from_booleans_zero_or_one_and_their_words() {
    for yes in [
        json!(true),
        json!(1),
        json!(1.0),
        json!("1"),
        json!("on"),
        json!(" T "),
        json!("TRUE"),
        json!("y"),
        json!("Yes"),
    ] {
        assert_eq!(boolean(&yes), Ok(true), "{yes}");
    }
    for no in [
        json!(false),
        json!(0),
        json!("0"),
        json!("OFF"),
        json!("f"),
        json!("false"),
        json!(" n"),
        json!("No"),
    ] {
        assert_eq!(boolean(&no), Ok(false), "{no}");
    }
    for not in [
        json!(2),
        json!(0.5),
        json!("maybe"),
        json!(""),
        json!(null),
        json!([]),
        json!({}),
    ] {
        assert_eq!(boolean(&not), Err(NOT_BOOLEAN), "{not}");
    }
    assert_eq!(NOT_BOOLEAN, "must be true or false");
}
