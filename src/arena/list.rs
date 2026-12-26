//! Lists of nodes under construction.

use alloc::vec::Vec;

use super::{NodeId, Room, position};

/// A list of nodes under construction.
///
/// Its elements are in a [`Links`], so several lists may grow at once and one
/// may be abandoned at any point.
#[derive(Debug, Clone, Copy, Default)]
pub struct List {
    first: u32,
    last: u32,
    len: u32,
}

impl List {
    pub(crate) const fn new() -> Self {
        Self {
            first: 0,
            last: 0,
            len: 0,
        }
    }

    #[cfg(any(
        feature = "cpp-itanium",
        feature = "swift",
        feature = "kotlin-native",
        feature = "d"
    ))]
    pub(crate) const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// The elements of every [`List`] of a parse, each with the position of the
/// next.
#[derive(Debug, Default)]
pub struct Links(pub(super) Vec<(NodeId, u32)>);

impl Room for Links {
    fn room(&self) -> usize {
        self.0.capacity()
    }
}

impl Links {
    /// Forget the elements of every list.
    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    /// Add `node` at the end of `list`.
    pub(crate) fn append(&mut self, list: &mut List, node: NodeId) {
        let index = position(self.0.len());
        self.0.push((node, 0));
        self.join(
            list,
            List {
                first: index,
                last: index,
                len: 1,
            },
        );
    }

    /// Add `node` at the start of `list`.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2", feature = "swift"))]
    pub(crate) fn prepend(&mut self, list: &mut List, node: NodeId) {
        let index = position(self.0.len());
        self.0.push((node, list.first));
        if list.len == 0 {
            list.last = index;
        }
        list.first = index;
        list.len += 1;
    }

    /// Move the elements of `tail` to the end of `list`.
    ///
    /// Neither `tail` nor a copy of `list` may grow afterwards.
    pub(crate) fn join(&mut self, list: &mut List, tail: List) {
        if tail.len == 0 {
            return;
        }
        if list.len == 0 {
            *list = tail;
            return;
        }
        if let Some(last) = self.0.get_mut(list.last as usize) {
            last.1 = tail.first;
        }
        list.last = tail.last;
        list.len += tail.len;
    }

    /// Take the first node out of `list`.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2", feature = "swift"))]
    pub(crate) fn pop_first(&self, list: &mut List) -> Option<NodeId> {
        let (node, next) = *self.0.get(list.first as usize)?;
        list.len = list.len.checked_sub(1)?;
        list.first = next;
        Some(node)
    }

    /// The nodes of `list` in order.
    pub(crate) fn iter(&self, list: List) -> impl Iterator<Item = NodeId> {
        let mut next = list.first;
        (0..list.len).map_while(move |_| {
            let (node, after) = *self.0.get(next as usize)?;
            next = after;
            Some(node)
        })
    }
}
