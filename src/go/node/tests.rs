use super::*;

#[test]
fn abi_suffixes_round_trip() {
    for abi in [Abi::Abi0, Abi::Internal, Abi::Wrap] {
        assert!(abi.suffix().starts_with('.'));
    }
}
