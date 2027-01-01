//! Storage of a backend's node graph, and its reuse between symbols.
//!
//! An [`Arena`] holds one graph in three vectors, whose nodes refer to each
//! other by [`NodeId`]. A child is always built before its parent, so the graph
//! has no cycle and one pass in order can sum over it. What a node holds is up
//! to the backend: see [`Storage`].
//!
//! A [`Tree`] owns its arena, so any number of trees may live at once and be
//! dropped in any order. One that came from a [`Pool`] goes back to it when the
//! tree is dropped, and the next symbol reuses its memory.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Debug;
use core::panic::{RefUnwindSafe, UnwindSafe};

#[cfg(any(feature = "_cpp", feature = "rust", feature = "swift"))]
mod envelope;
#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]
mod list;
#[cfg(target_has_atomic = "ptr")]
mod lock;
#[cfg(any(feature = "kotlin-native", feature = "d"))]
mod plain;
#[cfg(target_has_atomic = "ptr")]
mod pool;
#[cfg(not(target_has_atomic = "ptr"))]
#[path = "no_pool.rs"]
mod pool;
#[cfg(feature = "_cpp")]
mod siblings;
mod text;

#[cfg(any(feature = "_cpp", feature = "rust", feature = "swift"))]
pub use envelope::Envelope;
#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]
pub use list::Links;
#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]
pub use list::List;
#[cfg(any(feature = "kotlin-native", feature = "d"))]
pub use plain::Mark;
#[cfg(any(feature = "kotlin-native", feature = "d"))]
pub(crate) use plain::plain_nodes;
#[cfg(any(feature = "kotlin-native", feature = "d"))]
pub use plain::{Plain, Vocabulary};
use pool::Lease;
pub use pool::{Loan, Pool, SharedPool};
#[cfg(feature = "_cpp")]
pub use siblings::Siblings;
pub use text::Place;

#[cfg(target_has_atomic = "ptr")]
/// Arenas a [`Pool`] keeps. A caller seldom has more results alive at once, and
/// one that kept thousands must not leave all their memory behind.
pub const MAX_POOLED: usize = 4;

#[cfg(target_has_atomic = "ptr")]
/// The most elements a vector may have room for and still be kept. Ordinary
/// symbols stay far below it; the memory of a huge one is freed with its tree.
pub const MAX_KEPT: usize = 4096;

/// Symbol bytes that usually make at least one node.
const BYTES_PER_NODE: usize = 16;

/// The most nodes to make room for before any is parsed: a long symbol may
/// still be malformed at its start.
const MAX_ROOM: usize = 64;

/// Plain data, which any thread may use, also after a panic.
pub trait Shareable: Send + Sync + UnwindSafe + RefUnwindSafe + 'static {}

impl<T: Send + Sync + UnwindSafe + RefUnwindSafe + 'static> Shareable for T {}

/// What one backend stores.
pub trait Storage: Debug + Clone + Default + Shareable {
    /// One node.
    type Node: Debug + Clone + Copy + Shareable;
    /// Text the parser wrote because the symbol does not spell it.
    type Text: Buffer + Shareable;
    /// The symbol, as the backend reads it.
    type Symbol: ?Sized + Debug + AsRef<[u8]> + Sync + RefUnwindSafe;
    /// Working memory of a parse, which no result needs.
    type Scratch: Debug + Default + Room + Shareable;
}

/// Memory that may be kept for the next symbol.
pub trait Room {
    /// The most elements any of its vectors has room for.
    #[cfg_attr(
        not(target_has_atomic = "ptr"),
        expect(dead_code, reason = "no memory is kept there")
    )]
    fn room(&self) -> usize;
}

/// A growing text.
pub trait Buffer: Room + Debug + Clone + Default {
    /// Remove the text, keeping the memory.
    fn clear(&mut self);
}

impl Room for Vec<u8> {
    fn room(&self) -> usize {
        self.capacity()
    }
}

impl Buffer for Vec<u8> {
    fn clear(&mut self) {
        self.clear();
    }
}

impl Room for String {
    fn room(&self) -> usize {
        self.capacity()
    }
}

impl Buffer for String {
    fn clear(&mut self) {
        self.clear();
    }
}

/// For a backend whose parser writes no text.
#[cfg(any(feature = "kotlin-native", feature = "d"))]
impl Room for () {
    fn room(&self) -> usize {
        0
    }
}

#[cfg(any(feature = "kotlin-native", feature = "d"))]
impl Buffer for () {
    fn clear(&mut self) {}
}

/// The position of a node in its [`Arena`].
///
/// It is private to the backends. Where debug assertions are on, it also names
/// the graph it belongs to, and using it on another one panics.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeId {
    index: u32,
    #[cfg(all(debug_assertions, target_has_atomic = "32"))]
    graph: u32,
}

impl NodeId {
    pub(crate) const fn index(self) -> usize {
        self.index as usize
    }
}

#[cfg(any(
    feature = "rust",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]
/// A run of bytes or of edges.
#[derive(Debug, Clone, Copy)]
pub struct Range {
    start: u32,
    len: u32,
}

#[cfg(any(
    feature = "rust",
    feature = "swift",
    feature = "kotlin-native",
    feature = "d"
))]
impl Range {
    pub(crate) fn new(start: usize, len: usize) -> Self {
        Self {
            start: position(start),
            len: position(len),
        }
    }

    pub(crate) const fn bounds(self) -> core::ops::Range<usize> {
        let start = self.start as usize;
        start..start + self.len as usize
    }
}

/// `value` as a stored position; budgets keep every one far below the limit.
pub fn position(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

/// One graph.
#[derive(Debug, Clone)]
pub struct Arena<S: Storage> {
    nodes: Vec<S::Node>,
    /// The child lists, each a run of its own.
    edges: Vec<NodeId>,
    text: S::Text,
    #[cfg(all(debug_assertions, target_has_atomic = "32"))]
    graph: u32,
}

impl<S: Storage> Default for Arena<S> {
    fn default() -> Self {
        Self {
            nodes: Vec::new(),
            edges: Vec::new(),
            text: S::Text::default(),
            #[cfg(all(debug_assertions, target_has_atomic = "32"))]
            graph: 0,
        }
    }
}

impl<S: Storage> Arena<S> {
    /// New memory with some room for the nodes of `symbol`.
    fn for_symbol(symbol: &[u8]) -> Self {
        let room = (symbol.len() / BYTES_PER_NODE).min(MAX_ROOM);
        Self {
            nodes: Vec::with_capacity(room),
            edges: Vec::with_capacity(room),
            ..Self::default()
        }
    }

    /// Start an empty graph, keeping the memory.
    pub(crate) fn clear(&mut self) {
        self.nodes.clear();
        self.edges.clear();
        self.text.clear();
        #[cfg(all(debug_assertions, target_has_atomic = "32"))]
        {
            use core::sync::atomic::{AtomicU32, Ordering};
            static GRAPHS: AtomicU32 = AtomicU32::new(0);
            self.graph = GRAPHS.fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Store a node whose children, if any, were stored by [`Self::link`].
    pub(crate) fn push(&mut self, node: S::Node) -> NodeId {
        let id = self.id(position(self.nodes.len()));
        self.nodes.push(node);
        id
    }

    /// The ID of this graph with the position `index`.
    const fn id(&self, index: u32) -> NodeId {
        NodeId {
            index,
            #[cfg(all(debug_assertions, target_has_atomic = "32"))]
            graph: self.graph,
        }
    }

    #[cfg(any(
        feature = "rust",
        feature = "swift",
        feature = "kotlin-native",
        feature = "d"
    ))]
    /// Store a list of children, which are nodes of this graph.
    pub(crate) fn link(&mut self, children: impl IntoIterator<Item = NodeId>) -> Range {
        let start = self.edges.len();
        self.edges.extend(children);
        Range::new(start, self.edges.len() - start)
    }

    pub(crate) fn node(&self, id: NodeId) -> &S::Node {
        #[cfg(all(debug_assertions, target_has_atomic = "32"))]
        assert_eq!(id.graph, self.graph, "a node of another graph");
        &self.nodes[id.index()]
    }

    /// Every node up to `root`, children first.
    #[cfg(any(feature = "_cpp", feature = "rust", feature = "swift"))]
    pub(crate) fn nodes_to(&self, root: NodeId) -> &[S::Node] {
        &self.nodes[..=root.index()]
    }

    #[cfg(any(
        feature = "rust",
        feature = "swift",
        feature = "kotlin-native",
        feature = "d"
    ))]
    pub(crate) fn edges(&self, range: Range) -> &[NodeId] {
        &self.edges[range.bounds()]
    }

    #[cfg(any(feature = "_cpp", feature = "rust", feature = "swift"))]
    pub(crate) const fn text(&self) -> &S::Text {
        &self.text
    }

    #[cfg(any(feature = "_cpp", feature = "rust", feature = "swift"))]
    pub(crate) const fn text_mut(&mut self) -> &mut S::Text {
        &mut self.text
    }

    #[cfg(target_has_atomic = "ptr")]
    fn room(&self) -> usize {
        self.nodes
            .capacity()
            .max(self.edges.capacity())
            .max(self.text.room())
    }
}

/// One symbol's graph.
#[derive(Debug)]
pub struct Tree<'a, S: Storage> {
    lease: Lease<S>,
    symbol: &'a S::Symbol,
}

impl<S: Storage> Clone for Tree<'_, S> {
    fn clone(&self) -> Self {
        Self {
            lease: self.lease.clone(),
            symbol: self.symbol,
        }
    }
}

impl<'a, S: Storage> Tree<'a, S> {
    /// An empty graph, in memory from `pool` when there is one.
    pub(crate) fn new(symbol: &'a S::Symbol, pool: Option<&Pool<S>>) -> Self {
        let arena = pool
            .and_then(Pool::take_arena)
            .unwrap_or_else(|| Arena::for_symbol(symbol.as_ref()));
        Self {
            lease: Lease::new(arena, pool),
            symbol,
        }
    }

    pub(crate) const fn arena(&self) -> &Arena<S> {
        &self.lease.arena
    }

    pub(crate) const fn arena_mut(&mut self) -> &mut Arena<S> {
        &mut self.lease.arena
    }

    pub(crate) const fn symbol(&self) -> &'a S::Symbol {
        self.symbol
    }

    /// The finished tree, without spare memory if the caller seems to keep its
    /// results.
    pub(crate) fn settled(mut self) -> Self {
        self.lease.settle();
        self
    }
}

/// Define the public `Children` and `ChildIter` of a backend, whose module has
/// `NodeRef { tree, id }` in scope and names its [`Storage`].
macro_rules! child_list {
    ($storage:ty) => {
        /// The children of a node, in order.
        #[derive(Clone, Copy)]
        pub struct Children<'t> {
            tree: &'t $crate::arena::Tree<'t, $storage>,
            ids: &'t [$crate::arena::NodeId],
        }

        impl<'t> Children<'t> {
            /// The number of children.
            #[must_use]
            pub const fn len(self) -> usize {
                self.ids.len()
            }

            /// True when there are none.
            #[must_use]
            pub const fn is_empty(self) -> bool {
                self.ids.is_empty()
            }

            /// The child at `index`.
            #[must_use]
            pub fn get(self, index: usize) -> Option<NodeRef<'t>> {
                self.ids.get(index).map(|&id| NodeRef {
                    tree: self.tree,
                    id,
                })
            }

            /// The first child.
            #[must_use]
            pub fn first(self) -> Option<NodeRef<'t>> {
                self.get(0)
            }

            /// The last child.
            #[must_use]
            pub fn last(self) -> Option<NodeRef<'t>> {
                self.get(self.ids.len().checked_sub(1)?)
            }

            /// The children, one by one.
            #[must_use]
            pub fn iter(self) -> ChildIter<'t> {
                ChildIter {
                    tree: self.tree,
                    ids: self.ids.iter(),
                }
            }
        }

        impl core::fmt::Debug for Children<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_list().entries(self.iter()).finish()
            }
        }

        impl<'t> IntoIterator for Children<'t> {
            type Item = NodeRef<'t>;
            type IntoIter = ChildIter<'t>;

            fn into_iter(self) -> Self::IntoIter {
                self.iter()
            }
        }

        /// Iterator over [`Children`].
        #[derive(Clone)]
        pub struct ChildIter<'t> {
            tree: &'t $crate::arena::Tree<'t, $storage>,
            ids: core::slice::Iter<'t, $crate::arena::NodeId>,
        }

        impl core::fmt::Debug for ChildIter<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_list().entries(self.clone()).finish()
            }
        }

        impl<'t> Iterator for ChildIter<'t> {
            type Item = NodeRef<'t>;

            fn next(&mut self) -> Option<Self::Item> {
                self.ids.next().map(|&id| NodeRef {
                    tree: self.tree,
                    id,
                })
            }

            fn size_hint(&self) -> (usize, Option<usize>) {
                self.ids.size_hint()
            }
        }

        impl DoubleEndedIterator for ChildIter<'_> {
            fn next_back(&mut self) -> Option<Self::Item> {
                self.ids.next_back().map(|&id| NodeRef {
                    tree: self.tree,
                    id,
                })
            }
        }

        impl ExactSizeIterator for ChildIter<'_> {}
        impl core::iter::FusedIterator for ChildIter<'_> {}
    };
}

pub(crate) use child_list;

#[cfg(test)]
mod tests;
