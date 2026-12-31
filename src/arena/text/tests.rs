use super::*;

const INPUT: usize = crate::budget::HARD_INPUT;

/// The two texts are told apart anywhere an input may reach, also when empty.
#[test]
fn a_place_is_found_in_its_own_text() {
    for (start, len) in [
        (0, 0),
        (0, 3),
        (7, 0),
        (INPUT - 1, 1),
        (INPUT, 0),
        (0, INPUT),
    ] {
        let symbol = Place::symbol(start, len);
        let generated = Place::generated(start, len);
        assert_eq!(symbol.find("a", "b"), Some(("a", start, len)));
        assert_eq!(generated.find("a", "b"), Some(("b", start, len)));
        assert_ne!(symbol, generated);
        assert_ne!(symbol, Place::NONE);
        assert_ne!(generated, Place::NONE);
    }
    assert_eq!(Place::NONE.find("a", "b"), None);
}
