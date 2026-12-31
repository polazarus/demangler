//! What the Rust backend stores in an [`Arena`], and how nodes are read back.

use alloc::vec::Vec;
use core::fmt;

use super::node::{
    ConstValueKind, Envelope, ImplKind, Kind, Namespace, NodeData, NodeRef, PatternKind, Span,
};
use super::v0::{Production, basic_type, number};
use crate::arena::{self, NodeId, Range, Room, child_list, position};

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

/// Where a node's text is: in the symbol, or in the arena if the parser decoded
/// it. The text of a [`Kind::BasicType`] is neither, but the name of its tag.
#[derive(Debug, Clone, Copy)]
pub(super) struct Text {
    /// [`Self::NONE`] has the largest; else [`Self::GENERATED`] is set for text
    /// in the arena.
    start: u32,
    len: u32,
}

impl Text {
    /// The node has none.
    pub(super) const NONE: Self = Self {
        start: u32::MAX,
        len: 0,
    };

    /// Far above any position: an input is at most 16 MiB, and the budgets keep
    /// decoded text near it.
    const GENERATED: u32 = 1 << 31;

    /// Bytes of the symbol.
    pub(super) fn symbol(start: usize, len: usize) -> Self {
        Self {
            start: position(start),
            len: position(len),
        }
    }

    /// Bytes the parser decoded into the arena.
    fn generated(start: usize, len: usize) -> Self {
        Self {
            start: position(start) | Self::GENERATED,
            len: position(len),
        }
    }
}

/// The shape of a node's payload. Its number, if any, is read again from the symbol:
/// see [`number`].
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
        let data = pack(data);
        let children = self.link(children.iter().copied());
        self.push(Node {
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
        Ok(Text::generated(start, text.len() - start))
    }

    fn text_of<'t>(&'t self, symbol: &'t [u8], node: &Node) -> Option<&'t [u8]> {
        if node.kind == Kind::BasicType {
            let tag = *symbol.get(node.span.start as usize)?;
            return Some(basic_type(tag)?.as_bytes());
        }
        let Text { start, len } = node.text;
        if start == Text::NONE.start {
            return None;
        }
        let (bytes, start) = if start & Text::GENERATED == 0 {
            (symbol, start)
        } else {
            (self.text().as_slice(), start & !Text::GENERATED)
        };
        Some(&bytes[start as usize..][..len as usize])
    }
}

/// The shape of a payload. The symbol keeps its number, and an ABI is stored as text.
const fn pack(data: NodeData<'_>) -> Data {
    match data {
        NodeData::None => Data::None,
        NodeData::Disambiguator(_) => Data::Disambiguator,
        // A tag is one ASCII letter.
        NodeData::Namespace(namespace) => Data::Namespace(namespace.tag() as u8),
        NodeData::Impl(kind) => Data::Impl(kind),
        NodeData::Mutability(mutable) => Data::Mutability(mutable),
        NodeData::Lifetime(_) => Data::Lifetime,
        NodeData::Hash(is_hash) => Data::Hash(is_hash),
        NodeData::Const(kind) => Data::Const(kind),
        NodeData::Binder(_) => Data::Binder,
        NodeData::Function {
            binder: _,
            is_unsafe,
            abi: _,
            ret_elided,
        } => Data::Function {
            is_unsafe,
            ret_elided,
        },
        NodeData::Pattern(kind) => Data::Pattern(kind),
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
                    Data::Function { .. } | Data::Binder => {
                        number(self.symbol(), node.kind, node.span)
                    }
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
        let number = || number(self.tree.symbol(), node.kind, node.span);
        match node.data {
            Data::None => NodeData::None,
            Data::Disambiguator => NodeData::Disambiguator(number()),
            Data::Namespace(tag) => NodeData::Namespace(Namespace::from_tag(tag)),
            Data::Impl(kind) => NodeData::Impl(kind),
            Data::Mutability(mutable) => NodeData::Mutability(mutable),
            Data::Lifetime => NodeData::Lifetime(number()),
            Data::Hash(is_hash) => NodeData::Hash(is_hash),
            Data::Const(kind) => NodeData::Const(kind),
            Data::Binder => NodeData::Binder(number()),
            Data::Function {
                is_unsafe,
                ret_elided,
            } => NodeData::Function {
                binder: number(),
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
const _: () = assert!(size_of::<Node>() <= 28);

#[cfg(test)]
mod tests;
