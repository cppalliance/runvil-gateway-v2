use super::NAMES;
use super::meaning;
use super::shape;
use crate::settings::schema::VERSION;
#[test]
fn e2_3_every_top_level_name_has_a_shape_and_words() {
    for name in NAMES {
        assert!(shape(name).is_some(), "{name} has a shape");
        assert!(
            meaning(name).is_some_and(|words| !words.is_empty()),
            "{name} has words"
        );
    }
    assert!(meaning(VERSION).is_some());
    assert!(shape("active_profile").is_none());
    assert!(meaning("active_profile").is_none());
}
