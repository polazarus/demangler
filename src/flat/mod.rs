//! Trees of the backends whose symbols are a root and its parts.
//!
//! Such a tree is stored in its `Ast`. A [`Flat`] has a fixed number of parts at
//! most and needs no allocator; a [`Long`] allocates only for a long list.
//! `flat_nodes` gives both the same public `NodeRef` as a tree in an arena.

#[cfg(any(feature = "go", feature = "jni", feature = "ada", feature = "delphi"))]
use alloc::vec::Vec;

/// One node.
#[derive(Debug, Clone, Copy)]
pub struct Node<'a, K, D> {
    pub(crate) text: Option<&'a [u8]>,
    pub(crate) kind: K,
    pub(crate) data: D,
}

impl<'a, K, D> Node<'a, K, D> {
    pub(crate) const fn new(kind: K, data: D, text: Option<&'a [u8]>) -> Self {
        Self { text, kind, data }
    }
}

/// A root and up to `N` children, which have none.
#[cfg(any(feature = "objc", feature = "fortran", feature = "ocaml"))]
#[derive(Debug, Clone, Copy)]
pub struct Flat<'a, K, D, const N: usize> {
    pub(crate) root: Node<'a, K, D>,
    /// The children, then fillers.
    parts: [Node<'a, K, D>; N],
    len: usize,
}

#[cfg(any(feature = "objc", feature = "fortran", feature = "ocaml"))]
impl<'a, K: Copy, D: Copy, const N: usize> Flat<'a, K, D, N> {
    /// A tree of one node.
    pub(crate) const fn leaf(root: Node<'a, K, D>) -> Self {
        Self {
            root,
            parts: [root; N],
            len: 0,
        }
    }

    /// A tree whose root has the children `parts`, at most `N` of them.
    pub(crate) fn parent(
        kind: K,
        data: D,
        parts: impl IntoIterator<Item = Node<'a, K, D>>,
    ) -> Self {
        let mut tree = Self::leaf(Node::new(kind, data, None));
        for part in parts {
            debug_assert!(tree.len < N, "no room for a part");
            if let Some(slot) = tree.parts.get_mut(tree.len) {
                *slot = part;
                tree.len += 1;
            }
        }
        tree
    }

    /// The children of the root.
    pub(crate) fn parts(&self) -> &[Node<'a, K, D>] {
        self.parts.get(..self.len).unwrap_or_default()
    }
}

/// A root and its children, which have none. More than `N` are allocated.
#[cfg(any(feature = "go", feature = "jni", feature = "ada", feature = "delphi"))]
#[derive(Debug, Clone)]
pub struct Long<'a, K, D, const N: usize> {
    pub(crate) root: Node<'a, K, D>,
    parts: Parts<'a, K, D, N>,
}

/// The children of a [`Long`].
#[cfg(any(feature = "go", feature = "jni", feature = "ada", feature = "delphi"))]
#[derive(Debug, Clone)]
enum Parts<'a, K, D, const N: usize> {
    /// The first `len`, then fillers.
    Few { nodes: [Node<'a, K, D>; N], len: u8 },
    /// More than `N`.
    Many(Vec<Node<'a, K, D>>),
}

#[cfg(any(feature = "go", feature = "jni", feature = "ada", feature = "delphi"))]
impl<'a, K: Copy, D: Copy, const N: usize> Long<'a, K, D, N> {
    /// A tree of one node so far.
    pub(crate) const fn new(root: Node<'a, K, D>) -> Self {
        const { assert!(N < u8::MAX as usize) }
        Self {
            root,
            parts: Parts::Few {
                nodes: [root; N],
                len: 0,
            },
        }
    }

    /// Add a child after the others.
    pub(crate) fn push(&mut self, part: Node<'a, K, D>) {
        match &mut self.parts {
            Parts::Few { nodes, len } => {
                if let Some(slot) = nodes.get_mut(usize::from(*len)) {
                    *slot = part;
                    *len += 1;
                    return;
                }
                let mut many = Vec::with_capacity(2 * N);
                many.extend_from_slice(nodes);
                many.push(part);
                self.parts = Parts::Many(many);
            }
            Parts::Many(many) => many.push(part),
        }
    }

    /// The children of the root.
    pub(crate) fn parts(&self) -> &[Node<'a, K, D>] {
        match &self.parts {
            Parts::Few { nodes, len } => nodes.get(..usize::from(*len)).unwrap_or_default(),
            Parts::Many(many) => many,
        }
    }
}

#[cfg(any(feature = "ada", feature = "delphi"))]
impl<K, D, const N: usize> crate::symbol::flat::Scopes for Long<'_, K, D, N>
where
    K: core::fmt::Debug + Copy + Send + Sync + core::panic::RefUnwindSafe,
    D: core::fmt::Debug + Copy + Send + Sync + core::panic::RefUnwindSafe,
{
    fn scope(&self, index: usize) -> &[u8] {
        let part = self.parts().get(index);
        part.and_then(|part| part.text).unwrap_or_default()
    }
}

/// Define the public `NodeRef`, `Children` and `ChildIter` of a backend, whose
/// module has `Kind` and `NodeData` in scope.
macro_rules! flat_nodes {
    () => {
        pub(super) type Stored<'t> = $crate::flat::Node<'t, Kind, NodeData>;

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
            pub(super) const fn root(node: &'t Stored<'t>, nodes: &'t [Stored<'t>]) -> Self {
                Self {
                    node,
                    children: Children { nodes },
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

/// Define the public `Ast` of a backend, whose module has `Tree`, `NodeRef` and
/// `printer` in scope. `with suffix` is for one that keeps the suffix which
/// [`split_clone_suffix`](crate::parse::split_clone_suffix) finds.
macro_rules! flat_ast {
    (@common $scheme:ident) => {
        impl core::fmt::Display for Ast<'_> {
            fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
                self.print(f)
            }
        }

        impl Ast<'_> {
            /// The root node.
            #[must_use]
            pub fn root(&self) -> NodeRef<'_> {
                NodeRef::root(&self.tree.root, self.tree.parts())
            }

            #[doc = concat!("The scheme this tree was parsed from: always [`crate::Scheme::", stringify!($scheme), "`].")]
            #[must_use]
            pub const fn scheme(&self) -> $crate::Scheme {
                $crate::Scheme::$scheme
            }
        }
    };
    ($(#[$doc:meta])* $scheme:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug)]
        pub struct Ast<'a> {
            tree: Tree<'a>,
        }

        impl Ast<'_> {
            /// Write the text into `out`, without a print cap.
            pub(crate) fn print<W: $crate::role::Sink + ?Sized>(&self, out: &mut W) -> core::fmt::Result {
                printer::print(self.root(), out)
            }
        }

        $crate::flat::flat_ast!(@common $scheme);
    };
    ($(#[$doc:meta])* $scheme:ident with suffix) => {
        $(#[$doc])*
        #[derive(Clone, Debug)]
        pub struct Ast<'a> {
            tree: Tree<'a>,
            suffix: &'a str,
        }

        impl<'a> Ast<'a> {
            /// Write the text into `out`, without a print cap.
            pub(crate) fn print<W: $crate::role::Sink + ?Sized>(&self, out: &mut W) -> core::fmt::Result {
                printer::print(self.root(), out)?;
                $crate::parse::write_clone_suffix(out, self.suffix)
            }

            /// What GCC or LLVM added to the name of a copy or part of a function, such as
            /// `.cold` or `.part.0`. It is printed in parentheses.
            ///
            /// Empty for most symbols.
            #[must_use]
            pub const fn suffix(&self) -> &'a str {
                self.suffix
            }
        }

        $crate::flat::flat_ast!(@common $scheme);
    };
}

pub(crate) use {flat_ast, flat_nodes};

#[cfg(all(
    test,
    any(feature = "go", feature = "jni", feature = "ada", feature = "delphi")
))]
mod tests;
