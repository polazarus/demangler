//! What the Swift backend stores in an [`Arena`](arena::Arena), how its parsers
//! build it and how nodes are read back.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

use super::node::{
    Accessor, AttributeKind, AutoDiffCode, DeinitializerKind, GenericSpecializationKind, Global,
    GlobalOperand, KeyPathKind, Kind, LayoutCode, MacroRole, NodeData, NodeRef, ResumeStyle,
};
pub use crate::arena::List;
use crate::arena::{self, Links, Loan, NodeId, Place, Range, Room, child_list};

/// The Swift backend's [`Storage`](arena::Storage).
#[derive(Debug, Clone, Copy, Default)]
pub struct Swift;

impl arena::Storage for Swift {
    type Node = Node;
    type Text = String;
    type Symbol = str;
    type Scratch = Scratch;
}

pub(super) type Tree<'a> = arena::Tree<'a, Swift>;
/// Memory kept from one Swift symbol to the next.
pub type Pool = arena::Pool<Swift>;

child_list!(Swift);

/// Conservative fixed output bytes charged for every node, covering printer
/// labels and separators. The longest literal in the Swift printer is 62 bytes.
const PRINT_NODE_OVERHEAD: usize = 128;

/// Bytes one `IndexSubset` text byte can render as.
///
/// The printer writes one index per `S` byte as `<number>, `, and the parser
/// keeps at most 64 text bytes, so an index is at most two digits.
const INDEX_SUBSET_BYTE_FACTOR: usize = 4;

/// Rendered bytes charged per generic parameter name a
/// `DependentGenericParamCount` prints: a base-26 name of up to seven letters
/// for a `u32` index, up to ten depth digits and a `, ` separator.
const GENERIC_PARAM_BYTES: usize = 19;

/// One stored node.
#[derive(Debug, Clone, Copy)]
pub struct Node {
    /// The text, or the numbers of a payload that [has some](Data::has_numbers).
    text: Place,
    children: Range,
    data: Data,
    pub(super) kind: Kind,
}

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<Node>() <= 20);

/// The shape of a [`NodeData`], whose numbers are where the text would be.
#[derive(Debug, Clone, Copy)]
enum Data {
    // Those with numbers come first, so that one comparison tells them.
    Number,
    Index,
    IndexedGlobal(Global, Option<ResumeStyle>),
    None,
    Global(Global, Option<bool>),
    Accessor(Accessor),
    Impl(u8),
    MacroRole(MacroRole),
    AutoDiff(AutoDiffCode),
    GenericSpecialization(GenericSpecializationKind, bool),
    FunctionSignatureSpecialization(bool),
    FunctionSpec(bool),
    KeyPathThunk(KeyPathKind),
    Layout(LayoutCode),
    Deinitializer(DeinitializerKind),
    Attribute(AttributeKind),
}

impl Data {
    /// The zero payload a kind carries before a typed builder overrides it. Its numbers
    /// are zero.
    ///
    /// This is a direct port of the old kind-to-category mapping; keeping it
    /// makes a missed port visible in output rather than a compile error only
    /// where the kind requires a dedicated builder.
    #[expect(
        clippy::match_same_arms,
        reason = "the explicit kind list mirrors the reference category mapping"
    )]
    const fn default_for(kind: Kind) -> Self {
        match kind {
            Kind::Module
            | Kind::Identifier
            | Kind::BuiltinTypeName
            | Kind::BuiltinVector
            | Kind::TupleElementName
            | Kind::Suffix
            | Kind::InfixOperator
            | Kind::PrefixOperator
            | Kind::PostfixOperator
            | Kind::IndexSubset
            | Kind::ValueWitness => Self::None,
            Kind::Number
            | Kind::Integer
            | Kind::NegativeInteger
            | Kind::DependentGenericParamType
            | Kind::DependentGenericParamCount
            | Kind::FuncSpecNumber
            | Kind::FuncSpecKind
            | Kind::DroppedArgument
            | Kind::OpaqueReturnTypeIndex => Self::Number,
            Kind::ImplFunctionType
            | Kind::ImplPatternSubstitutions
            | Kind::ImplInvocationSubstitutions
            | Kind::ImplParameter
            | Kind::ImplResult
            | Kind::ImplYield
            | Kind::ImplErrorResult
            | Kind::ImplConvention
            | Kind::ImplDifferentiability
            | Kind::ImplSending
            | Kind::ImplIsolated
            | Kind::ImplImplicitLeading
            | Kind::ImplEscaping
            | Kind::ImplErasedIsolation
            | Kind::ImplNonisolatedNonsending
            | Kind::ImplCalledOnce
            | Kind::ImplDifferentiabilityKind
            | Kind::ImplCalleeConvention
            | Kind::ImplFunctionConvention
            | Kind::ImplCoroutineKind
            | Kind::ImplSendable
            | Kind::ImplAsync
            | Kind::ImplSendingResult => Self::Impl(0),
            Kind::AttachedMacroExpansion => Self::MacroRole(MacroRole::Accessor),
            Kind::AutoDiffFunctionKind | Kind::DifferentiableFunctionType => {
                Self::AutoDiff(AutoDiffCode::Forward)
            }
            Kind::GenericSpecialization => {
                Self::GenericSpecialization(GenericSpecializationKind::Generic, false)
            }
            Kind::FunctionSignatureSpecialization => Self::FunctionSignatureSpecialization(false),
            Kind::FuncSpecParam => Self::FunctionSpec(false),
            Kind::KeyPathThunkHelper => Self::KeyPathThunk(KeyPathKind::Getter),
            Kind::DependentGenericLayoutRequirement => Self::Layout(LayoutCode::UnknownLayout),
            Kind::Deinitializer => Self::Deinitializer(DeinitializerKind::Deinit),
            Kind::Attribute => Self::Attribute(AttributeKind::Objc),
            Kind::ExplicitClosure | Kind::ImplicitClosure | Kind::DefaultArgumentInitializer => {
                Self::Index
            }
            _ => Self::None,
        }
    }

    /// The shape of `data`, and its numbers.
    const fn pack(data: NodeData) -> (Self, [u32; 2]) {
        let mut numbers = [0; 2];
        let data = match data {
            NodeData::None => Self::None,
            NodeData::Number { value, len } => {
                numbers = [value, len];
                Self::Number
            }
            NodeData::Index(index) => {
                numbers = [index, 0];
                Self::Index
            }
            NodeData::Global { code, operand } => match operand {
                GlobalOperand::None => Self::Global(code, None),
                GlobalOperand::Directness(indirect) => Self::Global(code, Some(indirect)),
                GlobalOperand::Index(index) => {
                    numbers = [index, 0];
                    Self::IndexedGlobal(code, None)
                }
                GlobalOperand::IndexAndResume { index, style } => {
                    numbers = [index, 0];
                    Self::IndexedGlobal(code, Some(style))
                }
            },
            NodeData::Accessor(code) => Self::Accessor(code),
            NodeData::Impl { code } => Self::Impl(code),
            NodeData::MacroRole(role) => Self::MacroRole(role),
            NodeData::AutoDiff(code) => Self::AutoDiff(code),
            NodeData::GenericSpecialization {
                kind,
                representation_changed,
            } => Self::GenericSpecialization(kind, representation_changed),
            NodeData::FunctionSignatureSpecialization {
                representation_changed,
            } => Self::FunctionSignatureSpecialization(representation_changed),
            NodeData::FunctionSpec { is_return } => Self::FunctionSpec(is_return),
            NodeData::KeyPathThunk(kind) => Self::KeyPathThunk(kind),
            NodeData::Layout(code) => Self::Layout(code),
            NodeData::Deinitializer(kind) => Self::Deinitializer(kind),
            NodeData::Attribute(kind) => Self::Attribute(kind),
        };
        (data, numbers)
    }

    /// What was given to [`Self::pack`].
    #[inline]
    const fn unpack(self, [first, second]: [u32; 2]) -> NodeData {
        match self {
            Self::None => NodeData::None,
            Self::Number => NodeData::Number {
                value: first,
                len: second,
            },
            Self::Index => NodeData::Index(first),
            Self::IndexedGlobal(code, style) => NodeData::Global {
                code,
                operand: match style {
                    None => GlobalOperand::Index(first),
                    Some(style) => GlobalOperand::IndexAndResume {
                        index: first,
                        style,
                    },
                },
            },
            Self::Global(code, indirect) => NodeData::Global {
                code,
                operand: match indirect {
                    None => GlobalOperand::None,
                    Some(indirect) => GlobalOperand::Directness(indirect),
                },
            },
            Self::Accessor(code) => NodeData::Accessor(code),
            Self::Impl(code) => NodeData::Impl { code },
            Self::MacroRole(role) => NodeData::MacroRole(role),
            Self::AutoDiff(code) => NodeData::AutoDiff(code),
            Self::GenericSpecialization(kind, representation_changed) => {
                NodeData::GenericSpecialization {
                    kind,
                    representation_changed,
                }
            }
            Self::FunctionSignatureSpecialization(representation_changed) => {
                NodeData::FunctionSignatureSpecialization {
                    representation_changed,
                }
            }
            Self::FunctionSpec(is_return) => NodeData::FunctionSpec { is_return },
            Self::KeyPathThunk(kind) => NodeData::KeyPathThunk(kind),
            Self::Layout(code) => NodeData::Layout(code),
            Self::Deinitializer(kind) => NodeData::Deinitializer(kind),
            Self::Attribute(kind) => NodeData::Attribute(kind),
        }
    }

    /// True for a payload with numbers, whose node has no text.
    const fn has_numbers(self) -> bool {
        matches!(self, Self::Number | Self::Index | Self::IndexedGlobal(..))
    }
}

impl Node {
    /// Where the text is.
    const fn text(&self) -> Place {
        if self.data.has_numbers() {
            Place::NONE
        } else {
            self.text
        }
    }

    /// The typed payload.
    #[inline]
    pub(super) const fn data(&self) -> NodeData {
        self.data.unpack(self.text.numbers())
    }
}

/// Working memory of a parse, which no result needs.
#[derive(Debug, Default)]
pub struct Scratch {
    /// Operands of the stable grammar's operators.
    pub(super) stack: Vec<NodeId>,
    /// Nodes a substitution may name, in order.
    subs: Vec<NodeId>,
    /// Where the words an identifier may repeat are in the input.
    words: Vec<Range>,
    /// The elements of every [`List`].
    links: Links,
    /// Entries of a lowered function type that wait for their type.
    pub(super) entries: Vec<Builder>,
    /// Parameters of a function specialization that wait for their payload.
    pub(super) params: Vec<Param>,
    /// What each node costs to print.
    envelopes: Vec<Envelope>,
    name: NameBuffer,
}

/// Where a name that is not in the input as it is gets put together.
#[derive(Debug, Default)]
pub struct NameBuffer {
    pub(super) text: Vec<u8>,
    /// The code points of a Punycode name.
    pub(super) points: Vec<u32>,
}

impl Room for Scratch {
    fn room(&self) -> usize {
        self.stack
            .capacity()
            .max(self.subs.capacity())
            .max(self.words.capacity())
            .max(self.links.room())
            .max(self.entries.capacity())
            .max(self.params.capacity())
            .max(self.envelopes.capacity())
            .max(self.name.text.capacity())
            .max(self.name.points.capacity())
    }
}

/// One function-signature specialization parameter under construction.
///
/// Its payloads are popped from the operand stack only after every parameter
/// has been read.
#[derive(Debug, Clone, Copy)]
pub struct Param {
    pub(super) is_return: bool,
    /// Its kinds, each followed by its operands, last first.
    pub(super) reversed: List,
}

/// Conservative printer envelope of a node.
///
/// Visits count a shared child once per reference and depth is the structural
/// nesting; both are exact. Bytes are an upper bound: a node's own text is
/// charged at the factor its printer expands it by, every kind contributes a
/// fixed [`PRINT_NODE_OVERHEAD`] charge for its labels and separators, and the
/// children add their own charges. Every sum saturates.
#[derive(Debug, Clone, Copy, Default)]
pub struct Envelope {
    /// Expanded printer visits.
    pub(super) visits: usize,
    /// Structural printer depth.
    pub(super) depth: u16,
    /// Conservative expanded output bytes.
    pub(super) bytes: usize,
}

/// One node under construction.
#[derive(Debug, Clone, Copy)]
pub struct Builder {
    /// As in a [`Node`].
    text: Place,
    children: List,
    data: Data,
    kind: Kind,
}

impl Builder {
    /// Replace the payload.
    pub(super) const fn set_data(&mut self, data: NodeData) {
        let (data, numbers) = Data::pack(data);
        if data.has_numbers() {
            self.text = Place::from_numbers(numbers);
        } else if self.data.has_numbers() {
            self.text = Place::NONE;
        }
        self.data = data;
    }

    /// Set the secondary number value.
    pub(super) const fn set_len(&mut self, len: u32) {
        if matches!(self.data, Data::Number) {
            let [value, _] = self.text.numbers();
            self.text = Place::from_numbers([value, len]);
        }
    }
}

/// A graph under construction: its nodes, the substitutions and words the
/// symbol may repeat, and the node budget.
pub struct Context<'a> {
    tree: Tree<'a>,
    loan: Loan<Swift>,
    /// The bytes after the mangling prefix.
    input: &'a [u8],
    nodes: usize,
    node_budget: usize,
    failed: bool,
}

impl<'a> Context<'a> {
    /// An empty graph for `input`, in memory from `pool` when there is one,
    /// with a node budget.
    pub(super) fn new(input: &'a [u8], node_budget: usize, pool: Option<&Pool>) -> Self {
        // Text is borrowed from the symbol only if all of it is UTF-8.
        // Otherwise every node's text is copied, which is rare.
        let symbol = core::str::from_utf8(input).unwrap_or_default();
        let mut tree = Tree::new(symbol, pool);
        tree.arena_mut().clear();
        let mut loan = Loan::new(pool);
        let scratch = &mut loan.scratch;
        scratch.stack.clear();
        scratch.subs.clear();
        scratch.words.clear();
        scratch.links.clear();
        scratch.entries.clear();
        scratch.params.clear();
        Self {
            tree,
            loan,
            input,
            nodes: 0,
            node_budget,
            failed: false,
        }
    }

    /// The finished tree, and what printing `root` costs at most.
    pub(super) fn finish(mut self, root: NodeId) -> (Tree<'a>, Envelope) {
        let envelope = envelope(&self.tree, root, &mut self.loan.scratch.envelopes);
        (self.tree, envelope)
    }

    // ---- budget --------------------------------------------------------

    /// Whether the node budget was exceeded.
    pub(super) const fn failed(&self) -> bool {
        self.failed
    }

    const fn charge(&mut self) {
        self.charge_many(1);
    }

    /// Charge `count` nodes built elsewhere, such as by a nested payload parse.
    pub(super) const fn charge_many(&mut self, count: usize) {
        self.nodes = self.nodes.saturating_add(count);
        if self.nodes > self.node_budget {
            self.failed = true;
        }
    }

    /// Nodes charged so far.
    pub(super) const fn used(&self) -> usize {
        self.nodes
    }

    /// Nodes this parse may still allocate.
    pub(super) const fn remaining(&self) -> usize {
        self.node_budget.saturating_sub(self.nodes)
    }

    // ---- reading -------------------------------------------------------

    pub(super) const fn node(&self, id: NodeId) -> NodeRef<'_> {
        NodeRef {
            tree: &self.tree,
            id,
        }
    }

    pub(super) fn kind(&self, id: NodeId) -> Kind {
        self.node(id).kind()
    }

    /// The child of `id` at `index`.
    pub(super) fn child(&self, id: NodeId, index: usize) -> Option<NodeId> {
        self.node(id).child(index).map(|child| child.id)
    }

    pub(super) fn child_count(&self, id: NodeId) -> usize {
        self.node(id).child_count()
    }

    /// The first child of `id` that is of `kind`.
    pub(super) fn find_child(&self, id: NodeId, kind: Kind) -> Option<NodeId> {
        let mut children = self.node(id).children().iter();
        children
            .find(|child| child.kind() == kind)
            .map(|child| child.id)
    }

    // ---- lists ---------------------------------------------------------

    /// Working memory of the parse.
    pub(super) const fn scratch(&mut self) -> &mut Scratch {
        &mut self.loan.scratch
    }

    /// Operands of the stable grammar's operators.
    pub(super) const fn stack(&self) -> &Vec<NodeId> {
        &self.loan.scratch.stack
    }

    /// Add `node` at the end of `list`.
    pub(super) fn append(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.links.append(list, node);
    }

    /// Add `node` at the start of `list`.
    pub(super) fn prepend(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.links.prepend(list, node);
    }

    /// Move the elements of `tail` to the end of `list`; `tail` is used up.
    pub(super) fn join(&mut self, list: &mut List, tail: List) {
        self.loan.scratch.links.join(list, tail);
    }

    /// Take the first node out of `list`.
    pub(super) fn pop_first(&self, list: &mut List) -> Option<NodeId> {
        self.loan.scratch.links.pop_first(list)
    }

    // ---- building ------------------------------------------------------

    #[inline]
    const fn builder_with(&mut self, kind: Kind, data: NodeData) -> Builder {
        let (data, numbers) = Data::pack(data);
        self.packed_builder(kind, data, numbers)
    }

    const fn packed_builder(&mut self, kind: Kind, data: Data, numbers: [u32; 2]) -> Builder {
        self.charge();
        Builder {
            text: if data.has_numbers() {
                Place::from_numbers(numbers)
            } else {
                Place::NONE
            },
            children: List::new(),
            data,
            kind,
        }
    }

    /// A structural builder with the kind's default payload.
    pub(super) const fn builder(&mut self, kind: Kind) -> Builder {
        self.packed_builder(kind, Data::default_for(kind), [0; 2])
    }

    /// A text-bearing builder.
    pub(super) fn builder_text(&mut self, kind: Kind, text: &str) -> Builder {
        let mut builder = self.builder(kind);
        self.set_text(&mut builder, text);
        builder
    }

    /// A builder whose text is assembled.
    pub(super) fn builder_format(&mut self, kind: Kind, text: fmt::Arguments<'_>) -> Builder {
        let mut builder = self.builder(kind);
        debug_assert!(!builder.data.has_numbers(), "{kind:?} has numbers");
        builder.text = self.tree.store_formatted(text);
        builder
    }

    /// A numeric builder.
    pub(super) const fn builder_value(&mut self, kind: Kind, value: u32) -> Builder {
        self.builder_with(kind, NodeData::Number { value, len: 0 })
    }

    /// An indexed-entity builder.
    pub(super) const fn builder_index(&mut self, kind: Kind, index: u32) -> Builder {
        self.builder_with(kind, NodeData::Index(index))
    }

    /// A global wrapper builder.
    pub(super) const fn builder_global(&mut self, code: Global, operand: GlobalOperand) -> Builder {
        self.builder_with(Kind::Global, NodeData::Global { code, operand })
    }

    /// An accessor-coded builder.
    pub(super) const fn builder_accessor(&mut self, kind: Kind, code: Accessor) -> Builder {
        self.builder_with(kind, NodeData::Accessor(code))
    }

    /// An impl-code builder.
    pub(super) const fn builder_impl(&mut self, kind: Kind, code: u8) -> Builder {
        self.builder_with(kind, NodeData::Impl { code })
    }

    /// A macro-role builder.
    pub(super) const fn builder_macro_role(&mut self, kind: Kind, role: MacroRole) -> Builder {
        self.builder_with(kind, NodeData::MacroRole(role))
    }

    /// An autodiff builder.
    pub(super) const fn builder_autodiff(&mut self, kind: Kind, code: AutoDiffCode) -> Builder {
        self.builder_with(kind, NodeData::AutoDiff(code))
    }

    /// A generic-specialization builder.
    pub(super) const fn builder_generic_specialization(
        &mut self,
        kind: GenericSpecializationKind,
        representation_changed: bool,
    ) -> Builder {
        self.builder_with(
            Kind::GenericSpecialization,
            NodeData::GenericSpecialization {
                kind,
                representation_changed,
            },
        )
    }

    /// A function-signature specialization builder.
    pub(super) const fn builder_function_signature_specialization(
        &mut self,
        representation_changed: bool,
    ) -> Builder {
        self.builder_with(
            Kind::FunctionSignatureSpecialization,
            NodeData::FunctionSignatureSpecialization {
                representation_changed,
            },
        )
    }

    /// A function-spec parameter builder.
    pub(super) const fn builder_function_spec(&mut self, is_return: bool) -> Builder {
        self.builder_with(Kind::FuncSpecParam, NodeData::FunctionSpec { is_return })
    }

    /// A key-path thunk builder.
    pub(super) const fn builder_keypath(&mut self, kind: KeyPathKind) -> Builder {
        self.builder_with(Kind::KeyPathThunkHelper, NodeData::KeyPathThunk(kind))
    }

    /// A layout requirement builder.
    pub(super) fn builder_layout(&mut self, code: u8) -> Option<Builder> {
        let code = LayoutCode::from_byte(code)?;
        Some(self.builder_with(
            Kind::DependentGenericLayoutRequirement,
            NodeData::Layout(code),
        ))
    }

    /// A deinitializer builder.
    pub(super) const fn builder_deinit(&mut self, kind: DeinitializerKind) -> Builder {
        self.builder_with(Kind::Deinitializer, NodeData::Deinitializer(kind))
    }

    /// A function-attribute builder.
    pub(super) const fn builder_attribute(&mut self, kind: AttributeKind) -> Builder {
        self.builder_with(Kind::Attribute, NodeData::Attribute(kind))
    }

    /// Replace the text of a node under construction.
    pub(super) fn set_text(&mut self, node: &mut Builder, text: &str) {
        debug_assert!(!node.data.has_numbers(), "{:?} has numbers", node.kind);
        node.text = self.tree.store_str(text);
    }

    /// Append a child.
    pub(super) fn push(&mut self, node: &mut Builder, child: NodeId) {
        self.append(&mut node.children, child);
    }

    /// Append a child when present.
    pub(super) fn push_opt(&mut self, node: &mut Builder, child: Option<NodeId>) {
        if let Some(child) = child {
            self.push(node, child);
        }
    }

    /// Append the elements of `children`, which is used up.
    pub(super) fn push_list(&mut self, node: &mut Builder, children: List) {
        self.join(&mut node.children, children);
    }

    /// Store the node.
    pub(super) fn build(&mut self, node: Builder) -> NodeId {
        let children = self.loan.scratch.links.iter(node.children);
        let arena = self.tree.arena_mut();
        let children = arena.link(children);
        arena.push(Node {
            text: node.text,
            children,
            data: node.data,
            kind: node.kind,
        })
    }

    /// Copy `id` with a different kind, preserving payload and children.
    ///
    /// The copy is a new node, so it is charged to the node budget.
    pub(super) fn relabel(&mut self, id: NodeId, kind: Kind) -> NodeId {
        self.charge();
        let arena = self.tree.arena_mut();
        let node = *arena.node(id);
        arena.push(Node { kind, ..node })
    }

    /// Copy `id` with a replacement child list.
    pub(super) fn rebuild_with_children(&mut self, id: NodeId, children: List) -> NodeId {
        self.charge();
        let children = self.loan.scratch.links.iter(children);
        let arena = self.tree.arena_mut();
        let children = arena.link(children);
        let node = *arena.node(id);
        arena.push(Node { children, ..node })
    }

    /// Copy `id` with one more child; used only where the reference mutates a
    /// node that may already be shared.
    pub(super) fn append_child(&mut self, id: NodeId, child: NodeId) -> NodeId {
        let mut children = self.children_from(id, 0);
        self.append(&mut children, child);
        self.rebuild_with_children(id, children)
    }

    /// The children of `id` from `start` on, as a new list.
    pub(super) fn children_from(&mut self, id: NodeId, start: usize) -> List {
        let mut list = List::new();
        let mut index = start;
        while let Some(child) = self.child(id, index) {
            self.append(&mut list, child);
            index += 1;
        }
        list
    }

    // ---- substitutions and words ---------------------------------------

    /// Push a substitution. Every entry is a node the parse already charged or
    /// a reference consuming input, so the node and input budgets bound the
    /// table.
    pub(super) fn add_sub(&mut self, id: NodeId) {
        self.loan.scratch.subs.push(id);
    }

    /// Fetch a substitution.
    pub(super) fn sub(&self, index: usize) -> Option<NodeId> {
        self.loan.scratch.subs.get(index).copied()
    }

    /// Forget every substitution.
    pub(super) fn clear_subs(&mut self) {
        self.loan.scratch.subs.clear();
    }

    /// Borrow the empty name buffer, until [`Self::give_name`].
    pub(super) fn take_name(&mut self) -> NameBuffer {
        let mut name = core::mem::take(&mut self.loan.scratch.name);
        name.text.clear();
        name
    }

    /// Keep the memory of the name buffer for the next name.
    pub(super) fn give_name(&mut self, name: NameBuffer) {
        self.loan.scratch.name = name;
    }

    /// Remember a word by its place in the input.
    pub(super) fn add_word(&mut self, start: usize, len: usize) {
        self.loan.scratch.words.push(Range::new(start, len));
    }

    /// Word by index.
    pub(super) fn word(&self, index: usize) -> Option<&'a [u8]> {
        let word = self.loan.scratch.words.get(index)?;
        self.input.get(word.bounds())
    }
}

impl fmt::Debug for Context<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Context")
            .field("subs", &self.loan.scratch.subs.len())
            .field("words", &self.loan.scratch.words.len())
            .finish_non_exhaustive()
    }
}

/// Rendered bytes one node's text can expand to.
///
/// Text is escaped when the parser stores it, so it normally prints verbatim.
/// An `IndexSubset` is the one kind whose printer writes more than its text:
/// one index per `S` byte.
const fn text_bytes(node: &Node) -> usize {
    let factor = match node.kind {
        Kind::IndexSubset => INDEX_SUBSET_BYTE_FACTOR,
        _ => 1,
    };
    node.text().len().saturating_mul(factor)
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
        let mut own = Envelope {
            visits: 1,
            depth: 1,
            bytes: text_bytes(node).saturating_add(PRINT_NODE_OVERHEAD),
        };
        // A parameter count prints one generic parameter name per counted
        // parameter, so its output is charged here rather than capped in the
        // printer.
        if node.kind == Kind::DependentGenericParamCount
            && let NodeData::Number { value, .. } = node.data()
        {
            let names = usize::try_from(value).unwrap_or(usize::MAX);
            own.visits = own.visits.saturating_add(names);
            own.bytes = own
                .bytes
                .saturating_add(names.saturating_mul(GENERIC_PARAM_BYTES));
        }
        let children = arena.edges(node.children).iter();
        done.push(children.fold(own, |sum, child| {
            let child = done[child.index()];
            Envelope {
                visits: sum.visits.saturating_add(child.visits),
                depth: sum.depth.max(child.depth.saturating_add(1)),
                bytes: sum.bytes.saturating_add(child.bytes),
            }
        }));
    }
    done.last().copied().unwrap_or_default()
}

impl<'t> NodeRef<'t> {
    pub(super) fn stored(self) -> &'t Node {
        self.tree.arena().node(self.id)
    }

    pub(super) fn stored_text(self) -> Option<&'t str> {
        let node = self.stored();
        self.tree.text_at(node.text())
    }

    pub(super) fn stored_children(self) -> Children<'t> {
        Children {
            tree: self.tree,
            ids: self.tree.arena().edges(self.stored().children),
        }
    }
}

#[cfg(test)]
mod tests;
