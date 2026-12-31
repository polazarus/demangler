//! Child lists that take seven bytes in their node.

use super::{Arena, NodeId, Storage, position};

/// Where the children of a node are in the edges.
///
/// A node stores the two fields apart, so that no byte is lost between them.
#[derive(Debug, Clone, Copy)]
pub struct Siblings {
    /// The position of the first.
    pub(crate) start: u32,
    /// How many there are, in little-endian order.
    pub(crate) count: [u8; 3],
}

/// The most children a node may have. One with more would be past the hard ceiling
/// of expansion visits, so its symbol is rejected whether the rest is kept or not.
const MAX: usize = (1 << 24) - 1;

const _: () = assert!(MAX > crate::budget::HARD_EXPANSION_VISITS);

impl<S: Storage> Arena<S> {
    /// Store a list of children, which are nodes of this graph.
    pub(crate) fn link_siblings(&mut self, children: impl IntoIterator<Item = NodeId>) -> Siblings {
        let start = self.edges.len();
        self.edges.extend(children);
        let len = self.edges.len() - start;
        let [a, b, c, _] = position(len.min(MAX)).to_le_bytes();
        Siblings {
            start: position(start),
            count: [a, b, c],
        }
    }

    /// The children stored by [`Self::link_siblings`].
    pub(crate) fn siblings(&self, Siblings { start, count }: Siblings) -> &[NodeId] {
        let [a, b, c] = count;
        let len = u32::from_le_bytes([a, b, c, 0]) as usize;
        &self.edges[start as usize..][..len]
    }
}

#[cfg(test)]
mod tests;
