use super::*;
use alloc::vec::Vec;

/// A long tree gives back what it got, whether its parts are inline or not.
#[test]
fn long_trees_keep_every_part_in_order() {
    let node = |kind| Node::new(kind, (), None);
    let mut tree = Long::<u8, (), 3>::new(node(0));
    let mut expected = Vec::new();
    for kind in 1..=10 {
        assert_eq!(matches!(tree.parts, Parts::Few { .. }), expected.len() <= 3);
        tree.push(node(kind));
        expected.push(kind);
        let kinds: Vec<u8> = tree.parts().iter().map(|part| part.kind).collect();
        assert_eq!(kinds, expected);
        let copy = tree.clone();
        let kinds: Vec<u8> = copy.parts().iter().map(|part| part.kind).collect();
        assert_eq!(kinds, expected);
    }
    assert_eq!(tree.root.kind, 0);
}
