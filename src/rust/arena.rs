//! What the Rust backend stores in an [`Arena`], and how nodes are read back.

use alloc::vec::Vec;
use core::fmt;

use super::node::{
    ConstValueKind, Envelope, ImplKind, Kind, Namespace, NodeData, NodeRef, PatternKind, Span,
};
use super::v0::{Production, basic_type};
use crate::arena::{self, NodeId, Range, Room, child_list};

/// The Rust backend's [`Storage`](arena::Storage).
#[derive(Debug, Clone, Copy, Default)]
pub struct Rust;

impl arena::Storage for Rust {
    type Node = Node;
    type Text = Vec<u8>;
    type Symbol = [u8];
    type Scratch = Scratch;
}

pub(super) type Arena = arena::Arena<Rust>;
pub(super) type Tree<'a> = arena::Tree<'a, Rust>;

child_list!(Rust);

/// Where a node's text is.
#[derive(Debug, Clone, Copy)]
pub(super) enum Text {
    /// The node has none.
    None,
    /// Bytes of the symbol.
    Symbol(Range),
    /// Bytes the parser decoded into the arena.
    Generated(Range),
    /// The basic type whose tag is the node's first byte.
    BasicType,
}

/// The shape of a node's payload; [`Node::value`] holds its number.
#[derive(Debug, Clone, Copy)]
enum Data {
    None,
    Disambiguator,
    Namespace(u8),
    Impl(ImplKind),
    Mutability(bool),
    Lifetime,
    Hash(bool),
    Const(ConstValueKind),
    Binder,
    /// The node's text is the ABI.
    Function {
        is_unsafe: bool,
        ret_elided: bool,
    },
    Pattern(PatternKind),
}

/// One stored node.
#[derive(Debug, Clone, Copy)]
pub struct Node {
    value: u64,
    text: Text,
    /// [`NO_SPAN`] for a node that has none.
    span: Span,
    children: Range,
    kind: Kind,
    data: Data,
}

/// An input is at most 16 MiB, so no real span starts here.
const NO_SPAN: Span = Span {
    start: u32::MAX,
    end: u32::MAX,
};

impl Arena {
    /// Store a node. `children` are nodes of this graph.
    pub(super) fn push_node(
        &mut self,
        kind: Kind,
        text: Text,
        span: Option<Span>,
        data: NodeData<'_>,
        children: &[NodeId],
    ) -> NodeId {
        let (data, value) = pack(data);
        let children = self.link(children.iter().copied());
        self.push(Node {
            value,
            text,
            span: span.unwrap_or(NO_SPAN),
            children,
            kind,
            data,
        })
    }

    /// Append to the generated text, and return where it is.
    pub(super) fn generate<E>(
        &mut self,
        write: impl FnOnce(&mut Vec<u8>) -> Result<(), E>,
    ) -> Result<Text, E> {
        let text = self.text_mut();
        let start = text.len();
        write(text)?;
        Ok(Text::Generated(Range::new(start, text.len() - start)))
    }

    fn text_of<'t>(&'t self, symbol: &'t [u8], node: &Node) -> Option<&'t [u8]> {
        match node.text {
            Text::None => None,
            Text::Symbol(range) => Some(&symbol[range.bounds()]),
            Text::Generated(range) => Some(&self.text()[range.bounds()]),
            Text::BasicType => {
                let tag = *symbol.get(node.span.start as usize)?;
                Some(basic_type(tag)?.as_bytes())
            }
        }
    }
}

/// Split a payload into its shape and its number. An ABI is stored as text.
const fn pack(data: NodeData<'_>) -> (Data, u64) {
    match data {
        NodeData::None => (Data::None, 0),
        NodeData::Disambiguator(value) => (Data::Disambiguator, value),
        // A tag is one ASCII letter.
        NodeData::Namespace(namespace) => (Data::Namespace(namespace.tag() as u8), 0),
        NodeData::Impl(kind) => (Data::Impl(kind), 0),
        NodeData::Mutability(mutable) => (Data::Mutability(mutable), 0),
        NodeData::Lifetime(index) => (Data::Lifetime, index),
        NodeData::Hash(is_hash) => (Data::Hash(is_hash), 0),
        NodeData::Const(kind) => (Data::Const(kind), 0),
        NodeData::Binder(count) => (Data::Binder, count),
        NodeData::Function {
            binder,
            is_unsafe,
            abi: _,
            ret_elided,
        } => (
            Data::Function {
                is_unsafe,
                ret_elided,
            },
            binder,
        ),
        NodeData::Pattern(kind) => (Data::Pattern(kind), 0),
    }
}

/// Working memory of a parse, which no result needs.
#[derive(Debug, Default)]
pub struct Scratch {
    /// Children of the productions being parsed, innermost last.
    pub(super) stack: Vec<NodeId>,
    /// One past the `cache` entry of each offset in a v0 symbol; zero when
    /// nothing was parsed there. Few offsets start a production, so the
    /// per-byte table holds an index rather than the entry.
    pub(super) cached: Vec<u32>,
    /// The latest node parsed at each offset that has one, with the offset just
    /// past the production.
    pub(super) cache: Vec<(Production, NodeId, usize)>,
    /// The elements of a legacy path.
    pub(super) elements: Vec<Span>,
    /// What each node costs to print.
    envelopes: Vec<Envelope>,
}

impl Room for Scratch {
    fn room(&self) -> usize {
        // Every table is bounded by the symbol's bytes or by its nodes.
        self.cached
            .capacity()
            .max(self.envelopes.capacity())
            .max(self.elements.capacity())
    }
}

impl Tree<'_> {
    pub(super) const fn node(&self, id: NodeId) -> NodeRef<'_> {
        NodeRef { tree: self, id }
    }

    /// What printing `root` costs at most.
    ///
    /// Children come before their parents, so one pass up to `root` has every
    /// child's cost before it is needed.
    pub(super) fn envelope(&self, root: NodeId, scratch: &mut Scratch) -> Envelope {
        let arena = self.arena();
        let done = &mut scratch.envelopes;
        done.clear();
        done.reserve(root.index() + 1);
        for node in arena.nodes_to(root) {
            let children = arena.edges(node.children).iter();
            let envelope = Envelope::new(
                node.kind,
                arena.text_of(self.symbol(), node).map_or(0, <[u8]>::len),
                match node.data {
                    Data::Function { .. } | Data::Binder => node.value,
                    _ => 0,
                },
                children.map(|child| done[child.index()]),
            );
            done.push(envelope);
        }
        done.last().copied().unwrap_or_default()
    }
}

impl<'t> NodeRef<'t> {
    const fn arena(self) -> &'t Arena {
        self.tree.arena()
    }

    fn stored(self) -> &'t Node {
        self.arena().node(self.id)
    }

    /// The node kind.
    #[must_use]
    pub fn kind(self) -> Kind {
        self.stored().kind
    }

    /// The node's text bytes, if it has any.
    ///
    /// The bytes are not guaranteed to be UTF-8: an identifier copied from a
    /// symbol may hold arbitrary bytes, and the printer escapes them.
    #[must_use]
    pub fn text(self) -> Option<&'t [u8]> {
        let node = self.stored();
        // A function's stored text is its ABI, which `data` reports.
        if node.kind == Kind::Fn {
            return None;
        }
        self.arena().text_of(self.tree.symbol(), node)
    }

    /// The byte range this node was parsed from, if it has one.
    ///
    /// Backref targets keep the span of the bytes they were first parsed from.
    #[must_use]
    pub fn span(self) -> Option<Span> {
        Some(self.stored().span).filter(|span| *span != NO_SPAN)
    }

    /// The node's children, in the order documented on its [`Kind`].
    #[must_use]
    pub fn children(self) -> Children<'t> {
        Children {
            tree: self.tree,
            ids: self.arena().edges(self.stored().children),
        }
    }

    /// The child at `index`, if present.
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

    /// The typed payload.
    #[must_use]
    pub fn data(self) -> NodeData<'t> {
        let node = self.stored();
        match node.data {
            Data::None => NodeData::None,
            Data::Disambiguator => NodeData::Disambiguator(node.value),
            Data::Namespace(tag) => NodeData::Namespace(Namespace::from_tag(tag)),
            Data::Impl(kind) => NodeData::Impl(kind),
            Data::Mutability(mutable) => NodeData::Mutability(mutable),
            Data::Lifetime => NodeData::Lifetime(node.value),
            Data::Hash(is_hash) => NodeData::Hash(is_hash),
            Data::Const(kind) => NodeData::Const(kind),
            Data::Binder => NodeData::Binder(node.value),
            Data::Function {
                is_unsafe,
                ret_elided,
            } => NodeData::Function {
                binder: node.value,
                is_unsafe,
                abi: self.arena().text_of(self.tree.symbol(), node),
                ret_elided,
            },
            Data::Pattern(kind) => NodeData::Pattern(kind),
        }
    }
}

/// Two handles are equal when they are the same node of the same tree.
impl PartialEq for NodeRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self.stored(), other.stored())
    }
}

impl Eq for NodeRef<'_> {}

impl fmt::Debug for NodeRef<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Node")
            .field("kind", &self.kind())
            .field("text", &self.text())
            .field("span", &self.span())
            .field("data", &self.data())
            .field("children", &self.children())
            .finish()
    }
}

impl<'t> Children<'t> {
    pub(super) fn split_first(self) -> Option<(NodeRef<'t>, Self)> {
        let (_, ids) = self.ids.split_first()?;
        Some((self.first()?, Self { ids, ..self }))
    }

    pub(super) fn split_last(self) -> Option<(NodeRef<'t>, Self)> {
        let (_, ids) = self.ids.split_last()?;
        Some((self.last()?, Self { ids, ..self }))
    }
}

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<Node>() <= 40);

#[cfg(test)]
mod tests;
