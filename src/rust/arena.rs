//! Storage of the Rust node graph, and its reuse between symbols.
//!
//! An [`Arena`] holds one graph in three vectors, whose nodes refer to each
//! other by [`NodeId`]. A child is always built before its parent, so the graph
//! has no cycle and one pass in order can sum over it.
//!
//! A [`Tree`] owns its arena, so any number of trees may live at once and be
//! dropped in any order. One that came from a [`Pool`] goes back to it when the
//! tree is dropped, and the next symbol reuses its memory.

use alloc::rc::Rc;
use alloc::vec::Vec;
use core::cell::RefCell;
use core::fmt;

use super::node::{
    ConstValueKind, Envelope, ImplKind, Kind, Namespace, NodeData, NodeRef, PatternKind, Span,
};
use super::v0::{Production, basic_type};

/// Arenas a [`Pool`] keeps. A caller seldom has more results alive at once, and
/// one that kept thousands must not leave all their memory behind.
const MAX_POOLED: usize = 4;

/// The most elements a vector may have room for and still be kept. Ordinary
/// symbols stay far below it; the memory of a huge one is freed with its tree.
const MAX_KEPT: usize = 4096;

/// Symbol bytes that usually make at least one node.
const BYTES_PER_NODE: usize = 16;

/// The most nodes to make room for before any is parsed: a long symbol may
/// still be malformed at its start.
const MAX_ROOM: usize = 64;

/// The position of a node in its [`Arena`].
///
/// It is private to the backend. Where debug assertions are on, it also names
/// the graph it belongs to, and using it on another one panics.
#[derive(Debug, Clone, Copy)]
pub(super) struct NodeId {
    index: u32,
    #[cfg(all(debug_assertions, target_has_atomic = "32"))]
    graph: u32,
}

/// Bytes of the symbol or of the arena's generated text.
#[derive(Debug, Clone, Copy)]
pub(super) struct Range {
    start: u32,
    len: u32,
}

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
struct Node {
    value: u64,
    text: Text,
    /// [`NO_SPAN`] for a node that has none.
    span: Span,
    /// The children, as a range of the arena's edges.
    first_child: u32,
    children: u32,
    kind: Kind,
    data: Data,
}

/// An input is at most 16 MiB, so no real span starts here.
const NO_SPAN: Span = Span {
    start: u32::MAX,
    end: u32::MAX,
};

/// One graph.
#[derive(Debug, Clone, Default)]
pub(super) struct Arena {
    nodes: Vec<Node>,
    /// The child lists, each a run of its own.
    edges: Vec<NodeId>,
    text: Vec<u8>,
    #[cfg(all(debug_assertions, target_has_atomic = "32"))]
    graph: u32,
}

impl Arena {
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
    pub(super) fn clear(&mut self) {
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

    /// Store a node. `children` are nodes of this graph.
    pub(super) fn push(
        &mut self,
        kind: Kind,
        text: Text,
        span: Option<Span>,
        data: NodeData<'_>,
        children: &[NodeId],
    ) -> NodeId {
        let (data, value) = pack(data);
        let first_child = position(self.edges.len());
        self.edges.extend_from_slice(children);
        let id = NodeId {
            index: position(self.nodes.len()),
            #[cfg(all(debug_assertions, target_has_atomic = "32"))]
            graph: self.graph,
        };
        self.nodes.push(Node {
            value,
            text,
            span: span.unwrap_or(NO_SPAN),
            first_child,
            children: position(children.len()),
            kind,
            data,
        });
        id
    }

    /// Append to the generated text, and return where it is.
    pub(super) fn generate<E>(
        &mut self,
        write: impl FnOnce(&mut Vec<u8>) -> Result<(), E>,
    ) -> Result<Text, E> {
        let start = self.text.len();
        write(&mut self.text)?;
        Ok(Text::Generated(Range {
            start: position(start),
            len: position(self.text.len() - start),
        }))
    }

    fn node(&self, id: NodeId) -> &Node {
        #[cfg(all(debug_assertions, target_has_atomic = "32"))]
        assert_eq!(id.graph, self.graph, "a node of another graph");
        &self.nodes[id.index as usize]
    }

    fn children(&self, node: &Node) -> &[NodeId] {
        let first = node.first_child as usize;
        &self.edges[first..first + node.children as usize]
    }

    fn text<'t>(&'t self, symbol: &'t [u8], node: &Node) -> Option<&'t [u8]> {
        match node.text {
            Text::None => None,
            Text::Symbol(range) => Some(range.of(symbol)),
            Text::Generated(range) => Some(range.of(&self.text)),
            Text::BasicType => {
                let tag = *symbol.get(node.span.start as usize)?;
                Some(basic_type(tag)?.as_bytes())
            }
        }
    }
}

impl Range {
    pub(super) fn new(start: usize, len: usize) -> Self {
        Self {
            start: position(start),
            len: position(len),
        }
    }

    pub(super) fn of(self, bytes: &[u8]) -> &[u8] {
        let start = self.start as usize;
        &bytes[start..start + self.len as usize]
    }
}

/// `value` as a stored position; budgets keep every one far below the limit.
fn position(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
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
pub(super) struct Scratch {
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

/// Memory a [`crate::Demangler`] keeps from one symbol to the next.
#[derive(Debug, Default)]
pub struct Pool {
    arenas: RefCell<[Option<Arena>; MAX_POOLED]>,
    scratch: RefCell<Scratch>,
}

impl Pool {
    fn take_arena(&self) -> Option<Arena> {
        let mut arenas = self.arenas.borrow_mut();
        arenas.iter_mut().find_map(Option::take)
    }

    /// Keep `arena`, unless it is oversized or the pool is full.
    fn give_arena(&self, arena: Arena) {
        if arena.nodes.capacity().max(arena.edges.capacity()) > MAX_KEPT
            || arena.text.capacity() > MAX_KEPT
        {
            return;
        }
        let mut arenas = self.arenas.borrow_mut();
        if let Some(slot) = arenas.iter_mut().find(|slot| slot.is_none()) {
            *slot = Some(arena);
        }
    }

    pub(super) fn take_scratch(&self) -> Scratch {
        self.scratch.take()
    }

    pub(super) fn give_scratch(&self, scratch: Scratch) {
        // Every table is bounded by the symbol's bytes or by its nodes.
        let largest = scratch.cached.capacity().max(scratch.envelopes.capacity());
        if largest.max(scratch.elements.capacity()) > MAX_KEPT {
            return;
        }
        *self.scratch.borrow_mut() = scratch;
    }
}

/// An arena, and the pool to return it to.
#[derive(Debug, Default)]
struct Lease {
    arena: Arena,
    pool: Option<Rc<Pool>>,
}

impl Clone for Lease {
    fn clone(&self) -> Self {
        Self {
            arena: self.arena.clone(),
            pool: self.pool.clone(),
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        // The last holder of the pool has nobody to keep the memory for.
        if let Some(pool) = &self.pool
            && Rc::strong_count(pool) > 1
        {
            pool.give_arena(core::mem::take(&mut self.arena));
        }
    }
}

/// One symbol's graph.
#[derive(Debug, Clone)]
pub(super) struct Tree<'a> {
    lease: Lease,
    symbol: &'a [u8],
}

impl<'a> Tree<'a> {
    /// An empty graph, in memory from `pool` when there is one.
    pub(super) fn new(symbol: &'a [u8], pool: Option<&Rc<Pool>>) -> Self {
        let arena = pool
            .and_then(|pool| pool.take_arena())
            .unwrap_or_else(|| Arena::for_symbol(symbol));
        Self {
            lease: Lease {
                arena,
                pool: pool.cloned(),
            },
            symbol,
        }
    }

    pub(super) const fn arena_mut(&mut self) -> &mut Arena {
        &mut self.lease.arena
    }

    pub(super) const fn node(&self, id: NodeId) -> NodeRef<'_> {
        NodeRef { tree: self, id }
    }

    /// What printing `root` costs at most.
    ///
    /// Children come before their parents, so one pass up to `root` has every
    /// child's cost before it is needed.
    pub(super) fn envelope(&self, root: NodeId, scratch: &mut Scratch) -> Envelope {
        let arena = &self.lease.arena;
        let done = &mut scratch.envelopes;
        done.clear();
        done.reserve(root.index as usize + 1);
        for node in &arena.nodes[..=root.index as usize] {
            let children = arena.children(node).iter();
            let envelope = Envelope::new(
                node.kind,
                arena.text(self.symbol, node).map_or(0, <[u8]>::len),
                match node.data {
                    Data::Function { .. } | Data::Binder => node.value,
                    _ => 0,
                },
                children.map(|child| done[child.index as usize]),
            );
            done.push(envelope);
        }
        done.last().copied().unwrap_or_default()
    }
}

impl<'t> NodeRef<'t> {
    const fn arena(self) -> &'t Arena {
        &self.tree.lease.arena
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
        self.arena().text(self.tree.symbol, node)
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
            ids: self.arena().children(self.stored()),
        }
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
                abi: self.arena().text(self.tree.symbol, node),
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

/// The children of a node, in order.
#[derive(Clone, Copy)]
pub struct Children<'t> {
    tree: &'t Tree<'t>,
    ids: &'t [NodeId],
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
        self.ids.get(index).map(|&id| self.tree.node(id))
    }

    /// The first child.
    #[must_use]
    pub fn first(self) -> Option<NodeRef<'t>> {
        self.get(0)
    }

    /// The last child.
    #[must_use]
    pub fn last(self) -> Option<NodeRef<'t>> {
        self.ids.last().map(|&id| self.tree.node(id))
    }

    /// The children, one by one.
    #[must_use]
    pub fn iter(self) -> ChildIter<'t> {
        ChildIter {
            tree: self.tree,
            ids: self.ids.iter(),
        }
    }

    pub(super) fn split_first(self) -> Option<(NodeRef<'t>, Self)> {
        let (&first, ids) = self.ids.split_first()?;
        Some((self.tree.node(first), Self { ids, ..self }))
    }

    pub(super) fn split_last(self) -> Option<(NodeRef<'t>, Self)> {
        let (&last, ids) = self.ids.split_last()?;
        Some((self.tree.node(last), Self { ids, ..self }))
    }
}

impl fmt::Debug for Children<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
    tree: &'t Tree<'t>,
    ids: core::slice::Iter<'t, NodeId>,
}

impl fmt::Debug for ChildIter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.clone()).finish()
    }
}

impl<'t> Iterator for ChildIter<'t> {
    type Item = NodeRef<'t>;

    fn next(&mut self) -> Option<Self::Item> {
        self.ids.next().map(|&id| self.tree.node(id))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.ids.size_hint()
    }
}

impl DoubleEndedIterator for ChildIter<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        self.ids.next_back().map(|&id| self.tree.node(id))
    }
}

impl ExactSizeIterator for ChildIter<'_> {}
impl core::iter::FusedIterator for ChildIter<'_> {}

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<Node>() <= 40);

#[cfg(test)]
mod tests;
