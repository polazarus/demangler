//! What the C++ backend stores in an [`Arena`](arena::Arena), how its parsers
//! build it and how nodes are read back.

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use super::decode;
use super::node::{Kind, NodeRef};
pub use crate::arena::List;
use crate::arena::{self, Links, Loan, NodeId, Place, Room, Siblings, child_list};

/// The C++ backend's [`Storage`](arena::Storage).
#[derive(Debug, Clone, Copy, Default)]
pub struct Cpp;

impl arena::Storage for Cpp {
    type Node = Node;
    type Text = String;
    type Symbol = str;
    type Scratch = Scratch;
}

pub(super) type Tree<'a> = arena::Tree<'a, Cpp>;
/// Memory kept from one C++ symbol to the next.
pub type Pool = arena::Pool<Cpp>;

child_list!(Cpp);

/// Conservative fixed output bytes charged for every node, covering printer
/// labels, separators and escaping. C++ printers have many short literals.
const PRINT_NODE_OVERHEAD: usize = 256;

/// One stored node.
#[derive(Debug, Clone, Copy)]
pub struct Node {
    text: Place,
    /// [`NO_SPAN`] for a node that has none.
    span: (u32, u32),
    /// The position of the children: see [`Siblings`].
    children: u32,
    pub(super) kind: Kind,
    /// The number of children.
    count: [u8; 3],
}

impl Node {
    const fn children(&self) -> Siblings {
        Siblings {
            start: self.children,
            count: self.count,
        }
    }
}

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<Node>() <= 24);

/// An input is at most 16 MiB, so no real span starts here.
const NO_SPAN: (u32, u32) = (u32::MAX, u32::MAX);

/// Working memory of a parse, which no result needs.
#[derive(Debug, Default)]
pub struct Scratch {
    /// Nodes a back-reference may name, in order.
    pub(super) backrefs: Vec<NodeId>,
    /// The elements of every [`List`].
    links: Links,
    /// Array dimensions read before their element type.
    #[cfg(feature = "cpp-msvc")]
    pub(super) dimensions: Vec<u64>,
    /// The bytes of a string literal.
    #[cfg(feature = "cpp-msvc")]
    pub(super) literal: Vec<u8>,
    /// Structural printer depth of each node (saturating), which only the Microsoft
    /// parser asks for.
    #[cfg(feature = "cpp-msvc")]
    depths: Vec<u16>,
    /// What each node costs to print.
    envelopes: Vec<Envelope>,
}

impl Room for Scratch {
    fn room(&self) -> usize {
        let room = self
            .backrefs
            .capacity()
            .max(self.links.room())
            .max(self.envelopes.capacity());
        #[cfg(feature = "cpp-msvc")]
        let room = room
            .max(self.dimensions.capacity())
            .max(self.depths.capacity())
            .max(self.literal.capacity());
        room
    }
}

/// Conservative printer envelope of a node.
///
/// Visits count a shared child once per reference and depth is the structural
/// nesting. Bytes are an upper bound. Every sum saturates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    /// Expanded printer visits.
    pub(super) visits: usize,
    /// Structural printer depth.
    pub(super) depth: u32,
    /// Conservative expanded output bytes.
    pub(super) bytes: usize,
}

/// The children a parser gives a new node.
pub trait ChildIds {
    /// Store them in `tree`.
    fn link(self, tree: &mut Tree<'_>, scratch: &Scratch) -> Siblings;
}

impl<const N: usize> ChildIds for [NodeId; N] {
    fn link(self, tree: &mut Tree<'_>, _: &Scratch) -> Siblings {
        tree.arena_mut().join(self)
    }
}

impl ChildIds for List {
    fn link(self, tree: &mut Tree<'_>, scratch: &Scratch) -> Siblings {
        tree.arena_mut().join(scratch.links.iter(self))
    }
}

/// Text a parser gives a new node.
#[derive(Clone, Copy)]
pub enum Text<'t> {
    /// Text that is stored as it is.
    Plain(&'t str),
    /// Identifier bytes, stored as [`decode`] spells them.
    Bytes(&'t [u8]),
    /// Pieces that are stored one after the other.
    Join([&'t str; 4]),
    /// Text to assemble.
    Format(fmt::Arguments<'t>),
    /// Text a value writes.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    Show(&'t dyn fmt::Display),
    /// The text of another node.
    #[cfg(feature = "cpp-msvc")]
    Same(NodeId),
}

/// A graph under construction.
#[derive(Debug)]
pub struct Graph<'a> {
    tree: Tree<'a>,
    loan: Loan<Cpp>,
    /// Constructor and destructor names not yet seen inside a named class.
    open_structors: usize,
    /// The printer walks the qualifiers of a [`Kind::NestedName`] in a loop, so
    /// its first child does not deepen the stack.
    pub(super) flat_scopes: bool,
}

impl<'a> Graph<'a> {
    /// An empty graph for `symbol`, in memory from `pool` when there is one.
    pub(super) fn new(symbol: &'a [u8], pool: Option<&Pool>) -> Self {
        // Text is borrowed from the symbol only if all of it is UTF-8.
        // Otherwise every node's text is copied, which is rare.
        let symbol = core::str::from_utf8(symbol).unwrap_or_default();
        let mut tree = Tree::new(symbol, pool);
        tree.arena_mut().clear();
        let mut loan = Loan::new(pool);
        loan.scratch.backrefs.clear();
        loan.scratch.links.clear();
        #[cfg(feature = "cpp-msvc")]
        {
            loan.scratch.dimensions.clear();
            loan.scratch.depths.clear();
        }
        Self {
            tree,
            loan,
            open_structors: 0,
            flat_scopes: false,
        }
    }

    pub(super) const fn node(&self, id: NodeId) -> NodeRef<'_> {
        NodeRef {
            tree: &self.tree,
            id,
        }
    }

    /// Nodes a back-reference may name.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-gnu-v2"))]
    pub(super) const fn backrefs(&mut self) -> &mut Vec<NodeId> {
        &mut self.loan.scratch.backrefs
    }

    /// Working memory of the parse.
    #[cfg(feature = "cpp-msvc")]
    pub(super) const fn scratch(&mut self) -> &mut Scratch {
        &mut self.loan.scratch
    }

    /// Add `node` at the start of `list`.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    pub(super) fn prepend(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.links.prepend(list, node);
    }

    /// Take the first node out of `list`.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    pub(super) fn pop_first(&self, list: &mut List) -> Option<NodeId> {
        self.loan.scratch.links.pop_first(list)
    }

    /// Add `node` at the end of `list`.
    pub(super) fn append(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.links.append(list, node);
    }

    /// A list that starts with `nodes`.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-gnu-v2"))]
    pub(super) fn list<const N: usize>(&mut self, nodes: [NodeId; N]) -> List {
        let mut list = List::new();
        for node in nodes {
            self.append(&mut list, node);
        }
        list
    }

    /// The children of `node` as a new list.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc"))]
    pub(super) fn child_list(&mut self, node: NodeId) -> List {
        let mut list = List::new();
        let mut index = 0;
        while let Some(child) = self.child(node, index) {
            self.append(&mut list, child);
            index += 1;
        }
        list
    }

    /// The child of `node` at `index`.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc"))]
    pub(super) fn child(&self, node: NodeId, index: usize) -> Option<NodeId> {
        self.node(node).child(index).map(|child| child.id)
    }

    /// Store a node.
    pub(super) fn push(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        span: Option<core::ops::Range<u32>>,
        children: impl ChildIds,
    ) -> NodeId {
        let text = text.map_or(Place::NONE, |text| self.store_text(text));
        let children = children.link(&mut self.tree, &self.loan.scratch);
        // A name with text is a finished one made again with its qualifiers.
        if text == Place::NONE || kind == Kind::CtorDtorName {
            self.count_structors(kind, children);
        }
        #[cfg(feature = "cpp-msvc")]
        if self.flat_scopes {
            self.push_depth(kind, children);
        }
        let arena = self.tree.arena_mut();
        arena.push(Node {
            text,
            span: span.map_or(NO_SPAN, |span| (span.start, span.end)),
            children: children.start,
            kind,
            count: children.count,
        })
    }

    /// Note how deep the printer goes for the node about to be stored.
    #[cfg(feature = "cpp-msvc")]
    fn push_depth(&mut self, kind: Kind, children: Siblings) {
        let flat_prefix = kind == Kind::NestedName;
        let depths = &mut self.loan.scratch.depths;
        let mut depth = 1_u16;
        for (index, child) in self.tree.arena().siblings(children).iter().enumerate() {
            let frame = u16::from(!(flat_prefix && index == 0));
            depth = depth.max(depths[child.index()].saturating_add(frame));
        }
        depths.push(depth);
    }

    /// Structural printer depth of a node of a Microsoft symbol.
    #[cfg(feature = "cpp-msvc")]
    pub(super) fn print_depth(&self, node: NodeId) -> usize {
        usize::from(self.loan.scratch.depths[node.index()])
    }

    /// Note a constructor or destructor name, or the class that names one.
    fn count_structors(&mut self, kind: Kind, children: Siblings) {
        if kind == Kind::CtorDtorName {
            self.open_structors += 1;
        } else if kind == Kind::NestedName
            && let &[class, name] = self.tree.arena().siblings(children)
            && is_structor(self.node(name))
            && is_named(self.node(class))
        {
            self.open_structors = self.open_structors.saturating_sub(1);
        }
    }

    /// True when a constructor or destructor may have no class to be named after,
    /// which only printing can tell.
    pub(super) const fn has_open_structor(&self) -> bool {
        self.open_structors > 0
    }

    fn store_text(&mut self, text: Text<'_>) -> Place {
        match text {
            Text::Plain(text) => self.tree.store_str(text),
            Text::Bytes(bytes) => match decode(bytes) {
                Cow::Borrowed(text) => self.tree.store_str(text),
                Cow::Owned(text) => self.tree.store_str(&text),
            },
            Text::Join(pieces) => {
                let out = self.tree.arena_mut().text_mut();
                let start = out.len();
                out.extend(pieces);
                Place::generated(start, out.len() - start)
            }
            Text::Format(text) => self.tree.store_formatted(text),
            #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Text::Show(text) => self.tree.store_formatted(format_args!("{text}")),
            #[cfg(feature = "cpp-msvc")]
            Text::Same(node) => self.tree.arena().node(node).text,
        }
    }

    /// The finished tree, and what printing `root` costs at most.
    pub(super) fn finish(mut self, root: NodeId) -> (Tree<'a>, Envelope) {
        let envelope = envelope(
            &self.tree,
            root,
            self.flat_scopes,
            &mut self.loan.scratch.envelopes,
        );
        (self.tree, envelope)
    }
}

/// True for the name of a constructor or destructor.
fn is_structor(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::CtorDtorName => true,
        Kind::UnqualifiedName | Kind::Name | Kind::AbiTag => node.child(0).is_some_and(is_structor),
        _ => false,
    }
}

/// True for a name that surely ends in an identifier.
fn is_named(mut node: NodeRef<'_>) -> bool {
    loop {
        let next = match node.kind() {
            Kind::Identifier => return true,
            Kind::UnqualifiedName | Kind::Name => node.child(0),
            Kind::NestedName => node.child(1),
            _ => None,
        };
        let Some(next) = next else {
            return false;
        };
        node = next;
    }
}

/// What printing `root` costs at most.
///
/// Children come before their parents, so one pass up to `root` has every
/// child's cost before it is needed.
fn envelope(
    tree: &Tree<'_>,
    root: NodeId,
    flat_scopes: bool,
    done: &mut Vec<Envelope>,
) -> Envelope {
    let arena = tree.arena();
    done.clear();
    done.reserve(root.index() + 1);
    for node in arena.nodes_to(root) {
        let own = Envelope {
            visits: 1,
            depth: 1,
            bytes: node
                .text
                .len()
                .saturating_mul(4)
                .saturating_add(PRINT_NODE_OVERHEAD),
        };
        let flat_prefix = flat_scopes && node.kind == Kind::NestedName;
        let children = arena.siblings(node.children()).iter().enumerate();
        let envelope = children.fold(own, |sum, (index, child)| {
            let child = done[child.index()];
            let frame = u32::from(!(flat_prefix && index == 0));
            Envelope {
                visits: sum.visits.saturating_add(child.visits),
                depth: sum.depth.max(child.depth.saturating_add(frame)),
                bytes: sum.bytes.saturating_add(child.bytes),
            }
        });
        done.push(envelope);
    }
    done.last().copied().unwrap_or_default()
}

impl<'t> NodeRef<'t> {
    pub(super) fn stored(self) -> &'t Node {
        self.tree.arena().node(self.id)
    }

    pub(super) fn stored_text(self) -> Option<&'t str> {
        let node = self.stored();
        self.tree.text_at(node.text)
    }

    pub(super) fn stored_span(self) -> Option<core::ops::Range<u32>> {
        let (start, end) = self.stored().span;
        ((start, end) != NO_SPAN).then_some(start..end)
    }

    pub(super) fn stored_children(self) -> Children<'t> {
        Children {
            tree: self.tree,
            ids: self.tree.arena().siblings(self.stored().children()),
        }
    }
}

impl Children<'_> {
    /// The children from `start` on.
    #[cfg(feature = "cpp-itanium")]
    pub(super) fn skip(self, start: usize) -> Self {
        Self {
            ids: self.ids.get(start..).unwrap_or_default(),
            ..self
        }
    }
}

#[cfg(test)]
mod tests;
