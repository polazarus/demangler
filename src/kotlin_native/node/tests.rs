use super::*;

#[test]
fn variance_keywords_are_complete() {
    assert_eq!(Variance::Out.as_str(), "out");
    assert_eq!(Variance::In.as_str(), "in");
}
