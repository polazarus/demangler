use alloc::string::String;

use super::*;

#[derive(Debug, Clone, Default)]
struct Plain;

impl Storage for Plain {
    type Node = Siblings;
    type Text = String;
    type Symbol = str;
    type Scratch = String;
}

/// The lengths around those where another byte of the count is needed.
#[test]
fn lists_of_every_length_are_kept_apart() {
    let mut arena = Arena::<Plain>::default();
    arena.clear();
    let none = arena.link_siblings([]);
    let ids = [none; 7].map(|node| arena.push(node));
    let lengths = [0, 1, 2, 255, 256, 257, 0, 0xFFFF, 0x1_0000, 0x1_0001, 3];
    let lists = lengths.map(|len| {
        let list = arena.link_siblings(ids.into_iter().cycle().take(len));
        (len, list)
    });
    for (len, list) in lists {
        let children = arena.siblings(list);
        assert_eq!(children.len(), len);
        let expected = ids.iter().cycle().take(len);
        assert!(children.iter().eq(expected), "{len} children");
    }
}
