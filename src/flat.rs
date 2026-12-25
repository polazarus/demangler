//! Trees of the backends whose symbols are a root and a few parts.
//!
//! Such a tree is stored in its `Ast` and needs no allocator. `flat_nodes`
//! gives it the same public `NodeRef` as a tree in an arena.

/// One node.
#[derive(Debug, Clone, Copy)]
pub struct Node<'a, K, D> {
    pub(crate) text: Option<&'a [u8]>,
    pub(crate) kind: K,
    pub(crate) data: D,
}

/// A root and up to `N` children, which have none.
#[derive(Debug, Clone, Copy)]
pub struct Flat<'a, K, D, const N: usize> {
    pub(crate) root: Node<'a, K, D>,
    /// The children, then fillers.
    parts: [Node<'a, K, D>; N],
    len: usize,
}

impl<'a, K: Copy, D: Copy, const N: usize> Flat<'a, K, D, N> {
    /// A tree of one node with text.
    pub(crate) const fn leaf(kind: K, data: D, text: &'a [u8]) -> Self {
        let root = Node {
            text: Some(text),
            kind,
            data,
        };
        Self {
            root,
            parts: [root; N],
            len: 0,
        }
    }

    /// A tree whose root has the children `parts`.
    pub(crate) const fn parent(kind: K, data: D, parts: [Node<'a, K, D>; N]) -> Self {
        Self {
            root: Node {
                text: None,
                kind,
                data,
            },
            parts,
            len: N,
        }
    }

    /// The children of the root.
    pub(crate) fn parts(&self) -> &[Node<'a, K, D>] {
        self.parts.get(..self.len).unwrap_or_default()
    }
}

/// Define the public `NodeRef`, `Children` and `ChildIter` of a backend, whose
/// module has `Kind` and `NodeData` in scope.
macro_rules! flat_nodes {
    () => {
        type Stored<'t> = $crate::flat::Node<'t, Kind, NodeData>;

        /// A handle to one node, borrowed from its [`Ast`](super::Ast).
        ///
        /// It is [`Copy`]. Two handles are equal when they are the same node of the
        /// same tree.
        #[derive(Clone, Copy)]
        pub struct NodeRef<'t> {
            node: &'t Stored<'t>,
            children: Children<'t>,
        }

        impl<'t> NodeRef<'t> {
            pub(super) fn root<const N: usize>(
                tree: &'t $crate::flat::Flat<'_, Kind, NodeData, N>,
            ) -> Self {
                Self {
                    node: &tree.root,
                    children: Children {
                        nodes: tree.parts(),
                    },
                }
            }

            const fn leaf(node: &'t Stored<'t>) -> Self {
                Self {
                    node,
                    children: Children { nodes: &[] },
                }
            }

            /// The node kind.
            #[must_use]
            pub const fn kind(self) -> Kind {
                self.node.kind
            }

            /// The node's bytes as the symbol spells them, if it has any.
            ///
            /// They are not guaranteed to be UTF-8, and the scheme's own escapes
            /// are not decoded.
            #[must_use]
            pub const fn text(self) -> Option<&'t [u8]> {
                self.node.text
            }

            /// The typed payload.
            #[must_use]
            pub const fn data(self) -> NodeData {
                self.node.data
            }

            /// The node's children, in the order documented on its [`Kind`].
            #[must_use]
            pub const fn children(self) -> Children<'t> {
                self.children
            }

            /// The child at `index`.
            #[must_use]
            pub fn child(self, index: usize) -> Option<Self> {
                self.children.get(index)
            }

            /// The number of children.
            #[must_use]
            pub const fn child_count(self) -> usize {
                self.children.len()
            }

            /// True when the node has no children.
            #[must_use]
            pub const fn is_leaf(self) -> bool {
                self.children.is_empty()
            }
        }

        impl PartialEq for NodeRef<'_> {
            fn eq(&self, other: &Self) -> bool {
                core::ptr::eq(self.node, other.node)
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

        /// The children of a node, in order.
        #[derive(Clone, Copy)]
        pub struct Children<'t> {
            nodes: &'t [Stored<'t>],
        }

        impl<'t> Children<'t> {
            /// The number of children.
            #[must_use]
            pub const fn len(self) -> usize {
                self.nodes.len()
            }

            /// True when there are none.
            #[must_use]
            pub const fn is_empty(self) -> bool {
                self.nodes.is_empty()
            }

            /// The child at `index`.
            #[must_use]
            pub fn get(self, index: usize) -> Option<NodeRef<'t>> {
                self.nodes.get(index).map(NodeRef::leaf)
            }

            /// The first child.
            #[must_use]
            pub fn first(self) -> Option<NodeRef<'t>> {
                self.nodes.first().map(NodeRef::leaf)
            }

            /// The last child.
            #[must_use]
            pub fn last(self) -> Option<NodeRef<'t>> {
                self.nodes.last().map(NodeRef::leaf)
            }

            /// The children, one by one.
            #[must_use]
            pub fn iter(self) -> ChildIter<'t> {
                ChildIter {
                    nodes: self.nodes.iter(),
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
            nodes: core::slice::Iter<'t, Stored<'t>>,
        }

        impl core::fmt::Debug for ChildIter<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                f.debug_list().entries(self.clone()).finish()
            }
        }

        impl<'t> Iterator for ChildIter<'t> {
            type Item = NodeRef<'t>;

            fn next(&mut self) -> Option<Self::Item> {
                self.nodes.next().map(NodeRef::leaf)
            }

            fn size_hint(&self) -> (usize, Option<usize>) {
                self.nodes.size_hint()
            }
        }

        impl DoubleEndedIterator for ChildIter<'_> {
            fn next_back(&mut self) -> Option<Self::Item> {
                self.nodes.next_back().map(NodeRef::leaf)
            }
        }

        impl ExactSizeIterator for ChildIter<'_> {}
        impl core::iter::FusedIterator for ChildIter<'_> {}
    };
}

pub(crate) use flat_nodes;
