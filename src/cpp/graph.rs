//! What the C++ backend stores in an [`Arena`](arena::Arena), how its parsers
//! build it and how nodes are read back.

use alloc::borrow::Cow;
use alloc::rc::Rc;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::{self, Write as _};

use super::decode;
use super::node::{Kind, NodeRef};
use crate::arena::{self, Loan, NodeId, Range, Room, child_list, position};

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

/// Where a node's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    /// The node has none.
    None,
    /// In the symbol.
    Symbol,
    /// In the arena, where the parser wrote it.
    Generated,
}

/// One stored node.
#[derive(Debug, Clone, Copy)]
pub struct Node {
    text: Range,
    /// [`NO_SPAN`] for a node that has none.
    span: (u32, u32),
    children: Range,
    /// Structural printer depth (saturating).
    depth: u16,
    pub(super) kind: Kind,
    source: Source,
    /// The first child does not deepen the printer's stack.
    flat_prefix: bool,
}

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<Node>() <= 32);

/// An input is at most 16 MiB, so no real span starts here.
const NO_SPAN: (u32, u32) = (u32::MAX, u32::MAX);

/// Working memory of a parse, which no result needs.
#[derive(Debug, Default)]
pub struct Scratch {
    /// Nodes a back-reference may name, in order.
    pub(super) backrefs: Vec<NodeId>,
    /// The elements of every [`List`], each with the position of the next.
    links: Vec<(NodeId, u32)>,
    /// Array dimensions read before their element type.
    #[cfg(feature = "cpp-msvc")]
    pub(super) dimensions: Vec<u64>,
    /// The bytes of a string literal.
    #[cfg(feature = "cpp-msvc")]
    pub(super) literal: Vec<u8>,
    /// What each node costs to print.
    envelopes: Vec<Envelope>,
}

impl Room for Scratch {
    fn room(&self) -> usize {
        let room = self
            .backrefs
            .capacity()
            .max(self.links.capacity())
            .max(self.envelopes.capacity());
        #[cfg(feature = "cpp-msvc")]
        let room = room
            .max(self.dimensions.capacity())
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

/// A list of nodes under construction.
///
/// Its elements are linked in the graph's working memory, so several lists may
/// grow at once and one may be abandoned at any point.
#[derive(Debug, Clone, Copy, Default)]
pub struct List {
    first: u32,
    last: u32,
    len: u32,
}

impl List {
    pub(super) const fn new() -> Self {
        Self {
            first: 0,
            last: 0,
            len: 0,
        }
    }

    #[cfg(feature = "cpp-itanium")]
    pub(super) const fn is_empty(self) -> bool {
        self.len == 0
    }
}

/// Iterator over a [`List`].
struct ListIter<'g> {
    links: &'g [(NodeId, u32)],
    next: u32,
    left: u32,
}

impl Iterator for ListIter<'_> {
    type Item = NodeId;

    fn next(&mut self) -> Option<NodeId> {
        self.left = self.left.checked_sub(1)?;
        let (node, next) = *self.links.get(self.next as usize)?;
        self.next = next;
        Some(node)
    }
}

/// The children a parser gives a new node.
pub trait ChildIds {
    /// Store them in `tree`.
    fn link(self, tree: &mut Tree<'_>, scratch: &Scratch) -> Range;
}

impl<const N: usize> ChildIds for [NodeId; N] {
    fn link(self, tree: &mut Tree<'_>, _: &Scratch) -> Range {
        tree.arena_mut().link(self)
    }
}

impl ChildIds for List {
    fn link(self, tree: &mut Tree<'_>, scratch: &Scratch) -> Range {
        tree.arena_mut().link(ListIter {
            links: &scratch.links,
            next: self.first,
            left: self.len,
        })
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
}

impl<'a> Graph<'a> {
    /// An empty graph for `symbol`, in memory from `pool` when there is one.
    pub(super) fn new(symbol: &'a [u8], pool: Option<&Rc<Pool>>) -> Self {
        // Text is borrowed from the symbol only if all of it is UTF-8.
        // Otherwise every node's text is copied, which is rare.
        let symbol = core::str::from_utf8(symbol).unwrap_or_default();
        let mut tree = Tree::new(symbol, pool);
        tree.arena_mut().clear();
        let mut loan = Loan::new(pool);
        loan.scratch.backrefs.clear();
        loan.scratch.links.clear();
        #[cfg(feature = "cpp-msvc")]
        loan.scratch.dimensions.clear();
        Self { tree, loan }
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
        let links = &mut self.loan.scratch.links;
        let index = position(links.len());
        links.push((node, list.first));
        if list.len == 0 {
            list.last = index;
        }
        list.first = index;
        list.len += 1;
    }

    /// Take the first node out of `list`.
    #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    pub(super) fn pop_first(&self, list: &mut List) -> Option<NodeId> {
        let (node, next) = *self.loan.scratch.links.get(list.first as usize)?;
        list.len = list.len.checked_sub(1)?;
        list.first = next;
        Some(node)
    }

    /// Add `node` at the end of `list`.
    pub(super) fn append(&mut self, list: &mut List, node: NodeId) {
        let links = &mut self.loan.scratch.links;
        let index = position(links.len());
        links.push((node, 0));
        if list.len == 0 {
            list.first = index;
        } else if let Some(last) = links.get_mut(list.last as usize) {
            last.1 = index;
        }
        list.last = index;
        list.len += 1;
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
    ///
    /// With `flat_prefix` the first child does not deepen the printer's stack:
    /// the printer walks a scope chain's prefix in a loop.
    pub(super) fn push(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        span: Option<core::ops::Range<u32>>,
        children: impl ChildIds,
        flat_prefix: bool,
    ) -> NodeId {
        let (source, text) = text.map_or_else(
            || (Source::None, Range::new(0, 0)),
            |text| self.store_text(text),
        );
        let children = children.link(&mut self.tree, &self.loan.scratch);
        let arena = self.tree.arena_mut();
        let mut depth = 1_u16;
        for (index, &child) in arena.edges(children).iter().enumerate() {
            let frame = u16::from(!(flat_prefix && index == 0));
            depth = depth.max(arena.node(child).depth.saturating_add(frame));
        }
        arena.push(Node {
            text,
            span: span.map_or(NO_SPAN, |span| (span.start, span.end)),
            children,
            depth,
            kind,
            source,
            flat_prefix,
        })
    }

    fn store_text(&mut self, text: Text<'_>) -> (Source, Range) {
        match text {
            Text::Plain(text) => self.store_str(text),
            Text::Bytes(bytes) => match decode(bytes) {
                Cow::Borrowed(text) => self.store_str(text),
                Cow::Owned(text) => self.store_str(&text),
            },
            Text::Join(pieces) => {
                let out = self.tree.arena_mut().text_mut();
                let start = out.len();
                out.extend(pieces);
                (Source::Generated, Range::new(start, out.len() - start))
            }
            Text::Format(text) => self.store_formatted(text),
            #[cfg(any(feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Text::Show(text) => self.store_formatted(format_args!("{text}")),
            #[cfg(feature = "cpp-msvc")]
            Text::Same(node) => {
                let node = self.tree.arena().node(node);
                (node.source, node.text)
            }
        }
    }

    fn store_formatted(&mut self, text: fmt::Arguments<'_>) -> (Source, Range) {
        let out = self.tree.arena_mut().text_mut();
        let start = out.len();
        // A `String` never fails to grow.
        let _ = out.write_fmt(text);
        (Source::Generated, Range::new(start, out.len() - start))
    }

    /// Store `text`: where it is if that is in the symbol, else as a copy.
    fn store_str(&mut self, text: &str) -> (Source, Range) {
        let symbol = self.tree.symbol();
        let start = text.as_ptr().addr().wrapping_sub(symbol.as_ptr().addr());
        if start <= symbol.len() && text.len() <= symbol.len() - start {
            return (Source::Symbol, Range::new(start, text.len()));
        }
        let out = self.tree.arena_mut().text_mut();
        let start = out.len();
        out.push_str(text);
        (Source::Generated, Range::new(start, text.len()))
    }

    /// The finished tree, and what printing `root` costs at most.
    pub(super) fn finish(mut self, root: NodeId) -> (Tree<'a>, Envelope) {
        let envelope = envelope(&self.tree, root, &mut self.loan.scratch.envelopes);
        (self.tree, envelope)
    }
}

/// What printing `root` costs at most.
///
/// Children come before their parents, so one pass up to `root` has every
/// child's cost before it is needed.
fn envelope(tree: &Tree<'_>, root: NodeId, done: &mut Vec<Envelope>) -> Envelope {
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
        let children = arena.edges(node.children).iter().enumerate();
        let envelope = children.fold(own, |sum, (index, child)| {
            let child = done[child.index()];
            let frame = u32::from(!(node.flat_prefix && index == 0));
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
        match node.source {
            Source::None => None,
            Source::Symbol => self.tree.symbol().get(node.text.bounds()),
            Source::Generated => self.tree.arena().text().get(node.text.bounds()),
        }
    }

    pub(super) fn stored_span(self) -> Option<core::ops::Range<u32>> {
        let (start, end) = self.stored().span;
        ((start, end) != NO_SPAN).then_some(start..end)
    }

    pub(super) fn stored_children(self) -> Children<'t> {
        Children {
            tree: self.tree,
            ids: self.tree.arena().edges(self.stored().children),
        }
    }

    /// Structural printer depth.
    #[cfg(feature = "cpp-msvc")]
    pub(super) fn print_depth(self) -> usize {
        usize::from(self.stored().depth)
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
