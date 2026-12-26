//! The node of the backends that need nothing special: a kind, a payload, a run
//! of bytes and children.
//!
//! A backend names its [`Vocabulary`], and `plain_nodes` gives it a public
//! `NodeRef` with the methods every backend's has.

use alloc::vec::Vec;
use core::fmt::Debug;
use core::marker::PhantomData;

use super::{Arena, Links, NodeId, Pool, Range, Shareable, Storage, Tree};

/// What a backend's nodes are, and what they carry.
pub trait Vocabulary: Debug + Clone + Copy + Default + Shareable {
    /// What a node is.
    type Kind: Debug + Clone + Copy + PartialEq + Shareable;
    /// What a node carries besides text and children.
    type Data: Debug + Clone + Copy + Shareable;
}

/// The [`Storage`] of plain nodes.
#[derive(Debug, Clone, Copy, Default)]
pub struct Plain<V>(PhantomData<V>);

impl<V: Vocabulary> Storage for Plain<V> {
    type Node = Stored<V::Kind, V::Data>;
    type Text = Vec<u8>;
    type Symbol = [u8];
    type Scratch = Links;
}

/// One stored node.
#[derive(Debug, Clone, Copy)]
pub struct Stored<K, D> {
    /// Bytes of the symbol, or [`NO_TEXT`].
    text: Range,
    pub(crate) children: Range,
    pub(crate) data: D,
    pub(crate) kind: K,
}

/// An input is at most 16 MiB, so no real text starts here.
const NO_TEXT: Range = Range {
    start: u32::MAX,
    len: 0,
};

impl<'a, V: Vocabulary> Tree<'a, Plain<V>> {
    /// An empty graph for `symbol`, in memory from `pool` when there is one.
    pub(crate) fn begin(symbol: &'a [u8], pool: Option<&Pool<Plain<V>>>) -> Self {
        let mut tree = Self::new(symbol, pool);
        tree.arena_mut().clear();
        tree
    }

    /// Store a node with neither text nor children.
    pub(crate) fn leaf(&mut self, kind: V::Kind, data: V::Data) -> NodeId {
        self.store(kind, data, NO_TEXT, [])
    }

    /// Store a node with text, which is part of the symbol.
    pub(crate) fn text(&mut self, kind: V::Kind, data: V::Data, text: &[u8]) -> NodeId {
        self.text_parent(kind, data, text, [])
    }

    /// Store a node with children.
    pub(crate) fn parent(
        &mut self,
        kind: V::Kind,
        data: V::Data,
        children: impl IntoIterator<Item = NodeId>,
    ) -> NodeId {
        self.store(kind, data, NO_TEXT, children)
    }

    /// Store a node with text, which is part of the symbol, and children.
    pub(crate) fn text_parent(
        &mut self,
        kind: V::Kind,
        data: V::Data,
        text: &[u8],
        children: impl IntoIterator<Item = NodeId>,
    ) -> NodeId {
        let start = text
            .as_ptr()
            .addr()
            .wrapping_sub(self.symbol().as_ptr().addr());
        debug_assert!(
            start <= self.symbol().len() && text.len() <= self.symbol().len() - start,
            "text from outside the symbol"
        );
        self.store(kind, data, Range::new(start, text.len()), children)
    }

    fn store(
        &mut self,
        kind: V::Kind,
        data: V::Data,
        text: Range,
        children: impl IntoIterator<Item = NodeId>,
    ) -> NodeId {
        let arena = self.arena_mut();
        let children = arena.link(children);
        arena.push(Stored {
            text,
            children,
            data,
            kind,
        })
    }

    /// The kind of the node `id`.
    pub(crate) fn kind(&self, id: NodeId) -> V::Kind {
        self.arena().node(id).kind
    }

    /// The text of the node `id`, if it has any.
    pub(crate) fn text_of(&self, id: NodeId) -> Option<&'a [u8]> {
        self.symbol().get(self.arena().node(id).text.bounds())
    }
}

/// How far a graph and its lists had grown.
#[derive(Debug, Clone, Copy)]
pub struct Mark {
    nodes: usize,
    edges: usize,
    links: usize,
}

impl<S: Storage> Arena<S> {
    /// The number of nodes stored, whether the root reaches them or not.
    #[cfg(test)]
    pub(crate) const fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Remember the present state of the graph and of `links`.
    pub(crate) const fn mark(&self, links: &Links) -> Mark {
        Mark {
            nodes: self.nodes.len(),
            edges: self.edges.len(),
            links: links.0.len(),
        }
    }

    /// Forget what was built since `mark`, so that a parser that backtracks
    /// uses no more memory than one that does not.
    ///
    /// No node or list from before `mark` may refer to what was built since.
    pub(crate) fn rewind(&mut self, links: &mut Links, mark: Mark) {
        self.nodes.truncate(mark.nodes);
        self.edges.truncate(mark.edges);
        links.0.truncate(mark.links);
    }
}

/// Define the public `NodeRef`, `Children` and `ChildIter` of a backend, whose
/// module has `Kind` and `NodeData` in scope and names its [`Vocabulary`].
macro_rules! plain_nodes {
    ($vocabulary:ty) => {
        /// Where the backend's nodes are.
        pub type Storage = $crate::arena::Plain<$vocabulary>;
        /// Memory kept from one symbol to the next.
        pub type Pool = $crate::arena::Pool<Storage>;
        pub(super) type Tree<'a> = $crate::arena::Tree<'a, Storage>;

        $crate::arena::child_list!(Storage);

        /// A handle to one immutable node, borrowed from its [`Ast`](super::Ast).
        ///
        /// It is two words and [`Copy`]. Two handles are equal when they are the
        /// same node of the same tree.
        #[derive(Clone, Copy)]
        pub struct NodeRef<'t> {
            pub(super) tree: &'t Tree<'t>,
            pub(super) id: $crate::arena::NodeId,
        }

        impl<'t> NodeRef<'t> {
            /// The node kind.
            #[must_use]
            pub fn kind(self) -> Kind {
                self.tree.kind(self.id)
            }

            /// The node's bytes as the symbol spells them, if it has any.
            ///
            /// They are not guaranteed to be UTF-8, and the scheme's own escapes
            /// are not decoded.
            #[must_use]
            pub fn text(self) -> Option<&'t [u8]> {
                self.tree.text_of(self.id)
            }

            /// The typed payload.
            #[must_use]
            pub fn data(self) -> NodeData {
                self.tree.arena().node(self.id).data
            }

            /// The node's children, in the order documented on its [`Kind`].
            #[must_use]
            pub fn children(self) -> Children<'t> {
                let arena = self.tree.arena();
                Children {
                    tree: self.tree,
                    ids: arena.edges(arena.node(self.id).children),
                }
            }

            /// The child at `index`.
            #[must_use]
            pub fn child(self, index: usize) -> Option<Self> {
                self.children().get(index)
            }

            /// The number of children.
            #[must_use]
            pub fn child_count(self) -> usize {
                self.children().len()
            }

            /// True when the node has no children.
            #[must_use]
            pub fn is_leaf(self) -> bool {
                self.children().is_empty()
            }
        }

        impl PartialEq for NodeRef<'_> {
            fn eq(&self, other: &Self) -> bool {
                core::ptr::eq(self.tree, other.tree) && self.id == other.id
            }
        }

        impl Eq for NodeRef<'_> {}

        impl core::fmt::Debug for NodeRef<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_struct("Node")
                    .field("kind", &self.kind())
                    .field("text", &self.text().map(<[u8]>::escape_ascii))
                    .field("data", &self.data())
                    .field("children", &self.children())
                    .finish()
            }
        }
    };
}

pub(crate) use plain_nodes;
