//! Swift mangling parser.
//!
//! Mirrors the reference demangler's operator machine: a postfix stream of
//! operators, each popping operands from a stack and pushing a node. Nodes own
//! their children as ordered slices. Input is read through [`Cursor`], which
//! owns the work and depth budgets; identifier text borrows the input bytes or
//! is stored as escaped `Cow` text.

use crate::BudgetKind;
use crate::arena::NodeId;
use crate::parse::Parser as _;
use crate::parse::{Cursor, Escape, decimal_length};
use crate::swift::ParseLimits;
use crate::swift::graph::{Builder, Context, List, Param, Pool};
use crate::swift::node::{
    Accessor, AttributeKind, AutoDiffCode, DeinitializerKind, GenericSpecializationKind, Global,
    GlobalOperand, KeyPathKind, Kind, LayoutCode, MacroRole, NodeData, NodeRef, ResumeStyle,
    accessor_code,
};
use crate::swift::text;

/// Parsing failure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure;

/// Generic requirement constraints (`R` operator).
#[derive(Clone, Copy)]
enum ReqConstraint {
    Protocol,
    SameType,
    BaseClass,
    Layout,
    SameShape,
    Inverse,
    ValueMarker,
    PackMarker,
}

/// Subject-kind part of a generic requirement code.
#[derive(Clone, Copy)]
enum ReqType {
    Generic,
    Assoc,
    CompoundAssoc,
    Substitution,
}

/// Result alias for the parser.
pub type PResult<T = NodeId> = Result<T, Failure>;

/// Swift demangling parser over a mangled name (prefix already stripped).
pub struct Parser<'a, 's> {
    input: Cursor<'a, 's>,
    pub(crate) context: Context<'a>,
    /// The budget this parse enforces.
    limits: ParseLimits,
    /// Start of the furthest operator that failed: the innermost one on the
    /// failing path, since an operator starts after the operators around it.
    fail_pos: Option<usize>,
    /// `_T` prefixes use the pre-stable function type layout, where parameter
    /// labels are embedded in tuple elements and no label list is popped.
    old_function_type: bool,
    /// Number of `Sg` optional layers built so far.
    optional_layers: u16,
    /// Number of iterative shared/owned/inout type wrappers built so far.
    wrapper_layers: u16,
}

impl<'a, 's> Parser<'a, 's> {
    /// Create a parser for the bytes after the mangling prefix, `input` over
    /// `rest`, in memory from `pool` when there is one.
    pub(crate) fn new(
        input: Cursor<'a, 's>,
        rest: &'a [u8],
        old_function_type: bool,
        limits: ParseLimits,
        pool: Option<&Pool>,
    ) -> Self {
        Self {
            input,
            context: Context::new(rest, limits.nodes(), pool),
            limits,
            fail_pos: None,
            old_function_type,
            optional_layers: 0,
            wrapper_layers: 0,
        }
    }

    /// Parse a complete mangled name and assemble its top-level node.
    /// Nodes charged so far, and whether the node budget ran out.
    pub(crate) const fn node_usage(&self) -> (usize, bool) {
        (self.context.used(), self.context.failed())
    }

    /// Record on the cursor state that `kind` stopped this parse.
    pub(crate) const fn exhaust(&mut self, kind: BudgetKind) {
        self.input.exhaust(kind);
    }

    /// The input offset a failed parse stopped at: the furthest failed
    /// operator, or the cursor when no operator failed.
    pub(crate) fn failure_offset(&self) -> usize {
        self.fail_pos.unwrap_or_else(|| self.input.pos())
    }

    pub(crate) fn parse(&mut self) -> PResult {
        let mut last_pos = usize::MAX;
        let mut stalled = 0_u8;
        while !self.input.remaining().is_empty() {
            let pos = self.input.pos();
            if pos == last_pos {
                stalled = stalled.saturating_add(1);
                if stalled > 4 {
                    return Err(Failure);
                }
            } else {
                stalled = 0;
                last_pos = pos;
            }
            if self.peek() == Some(b'.') {
                // Trailing text is an unmangled compiler suffix.
                let suffix = text::cow(self.input.remaining(), Escape::Verbatim);
                let node = self.alloc_text(Kind::Suffix, &suffix)?;
                self.push(node);
                let rest = self.input.remaining().len();
                self.advance(rest)?;
                break;
            }
            let node = self.operator()?;
            self.push(node);
        }
        let root = self.finish()?;
        if self.context.failed() {
            return Err(Failure);
        }
        Ok(root)
    }

    /// Wrap the nodes left on the stack in a top-level node.
    ///
    /// A `PartialApplyForwarder` (or its ObjC twin) among the attributes
    /// becomes the parent of everything after it, so the attribute list is
    /// rebuilt from the innermost forwarder outwards: the shared forwarder is
    /// copied with its children instead of being mutated.
    fn finish(&mut self) -> PResult {
        let suffix = self.pop_kind(Kind::Suffix);
        // Innermost first.
        let mut attributes = List::new();
        while let Some(id) = self.top() {
            let node = self.context.node(id);
            let is_attribute = matches!(
                node.kind(),
                Kind::Attribute
                    | Kind::GenericSpecialization
                    | Kind::FunctionSignatureSpecialization
            );
            if !is_attribute && !Self::is_function_attr(node) {
                break;
            }
            let _ = self.pop_any();
            self.context.prepend(&mut attributes, id);
        }
        if self.old_function_type && self.context.stack().len() > 1 {
            return Err(Failure);
        }
        // Operands attach to the innermost forwarder, or to the top level.
        let mut children = List::new();
        while let Some(id) = self.pop_any() {
            let node = if self.context.node(id).kind() == Kind::Type {
                self.context.child(id, 0)
            } else {
                Some(id)
            };
            if let Some(node) = node {
                self.context.prepend(&mut children, node);
            }
        }
        while let Some(attribute) = self.context.pop_first(&mut attributes) {
            if Self::is_forwarder(self.context.node(attribute)) {
                let forwarder = self.context.rebuild_with_children(attribute, children);
                children = List::new();
                self.context.append(&mut children, forwarder);
            } else {
                self.context.prepend(&mut children, attribute);
            }
        }
        if let Some(suffix) = suffix {
            self.context.append(&mut children, suffix);
        }
        if children.is_empty() {
            return Err(Failure);
        }
        let mut top = self.builder(Kind::TopLevel)?;
        self.context.push_list(&mut top, children);
        Ok(self.context.build(top))
    }

    /// True for the global wrappers that print as a prefix of their child.
    fn is_forwarder(id: NodeRef<'_>) -> bool {
        matches!(
            id.global_code(),
            Some(Global::PartialApplyForwarder | Global::PartialApplyObjcForwarder)
        )
    }

    /// True for nodes that print as prefixes of the symbol that follows them.
    fn is_function_attr(id: NodeRef<'_>) -> bool {
        match id.kind() {
            Kind::Attribute
            | Kind::GenericSpecialization
            | Kind::FunctionSignatureSpecialization => true,
            Kind::Global => matches!(
                id.global_code(),
                Some(
                    Global::PartialApplyForwarder
                        | Global::PartialApplyObjcForwarder
                        | Global::OutlinedVariable
                        | Global::OutlinedReadOnlyObject
                        | Global::OutlinedBridgedMethod
                        | Global::AccessibleFunctionRecord
                        | Global::MergedFunction
                        | Global::DistributedThunk
                        | Global::DistributedAccessor
                        | Global::DynamicallyReplaceableFunctionVar
                        | Global::DynamicallyReplaceableFunctionKey
                        | Global::DynamicallyReplaceableFunctionImpl
                        | Global::AsyncFunctionPointer
                        | Global::CoroFunctionPointer
                        | Global::BackDeploymentThunk
                        | Global::BackDeploymentFallback
                        | Global::BackDeploymentCopy
                        | Global::HasSymbolQuery
                        | Global::ResumePartialFunction
                        | Global::DirectMethodReferenceThunk
                        | Global::DefaultOverride
                )
            ),
            _ => false,
        }
    }

    // ---- input helpers -------------------------------------------------

    fn peek(&self) -> Option<u8> {
        self.input.peek()
    }

    /// Consume one byte, charging the work budget.
    fn next_byte(&mut self) -> Option<u8> {
        let bytes = self.input.advance(1).ok()?;
        bytes.first().copied()
    }

    fn next_if(&mut self, byte: u8) -> bool {
        if self.peek() != Some(byte) {
            return false;
        }
        self.input.advance(1).is_ok()
    }

    /// Consume `len` bytes.
    fn advance(&mut self, len: usize) -> PResult<()> {
        self.input.advance(len).map(|_| ()).map_err(|_| Failure)
    }

    /// Read a decimal number, or fail on an absent or overflowing number.
    fn decimal(&mut self) -> PResult<u32> {
        let value = decimal_length()
            .parse(&mut self.input)
            .map_err(|_| Failure)?;
        u32::try_from(value).map_err(|_| Failure)
    }

    /// Read a decimal number; `None` when absent or overflowing `u32`.
    fn natural(&mut self) -> Option<u32> {
        let start = self.input.pos();
        let mut value: u32 = 0;
        while let Some(byte) = self.peek() {
            if !byte.is_ascii_digit() {
                break;
            }
            value = value.checked_mul(10)?.checked_add(u32::from(byte - b'0'))?;
            if self.input.advance(1).is_err() {
                return None;
            }
        }
        if self.input.pos() == start {
            None
        } else {
            Some(value)
        }
    }

    /// Index encoding: `_` = 0, `N_` = N + 1.
    fn index(&mut self) -> Option<u32> {
        if self.next_if(b'_') {
            return Some(0);
        }
        let value = self.natural()?;
        if self.next_if(b'_') {
            value.checked_add(1)
        } else {
            None
        }
    }

    // ---- stack helpers -------------------------------------------------

    /// Push an operand. Every operand is a node the parse charged or a
    /// substitution reference consuming input, so the node and input budgets
    /// bound the stack.
    fn push(&mut self, id: NodeId) {
        self.context.scratch().stack.push(id);
    }

    fn pop_any(&mut self) -> Option<NodeId> {
        self.context.scratch().stack.pop()
    }

    /// The operand on top of the stack.
    fn top(&self) -> Option<NodeId> {
        self.context.stack().last().copied()
    }

    /// Pop the operand on top of the stack if its kind passes `test`.
    fn pop_if(&mut self, test: impl FnOnce(Kind) -> bool) -> Option<NodeId> {
        let id = self.top()?;
        if test(self.context.node(id).kind()) {
            self.pop_any()
        } else {
            None
        }
    }

    fn pop_kind(&mut self, kind: Kind) -> Option<NodeId> {
        self.pop_if(|top| top == kind)
    }

    fn pop_type(&mut self) -> Option<NodeId> {
        self.pop_kind(Kind::Type)
    }

    fn pop_type_child(&mut self) -> Option<NodeId> {
        let ty = self.pop_type()?;
        self.context.child(ty, 0)
    }

    fn pop_any_generic(&mut self) -> Option<NodeId> {
        let ty = self.pop_type()?;
        let child = self.context.child(ty, 0)?;
        self.context
            .node(child)
            .kind()
            .is_any_generic()
            .then_some(child)
    }

    fn pop_module(&mut self) -> Option<NodeId> {
        if let Some(id) = self.pop_kind(Kind::Identifier) {
            return Some(self.context.relabel(id, Kind::Module));
        }
        self.pop_kind(Kind::Module)
    }

    fn peek_context(&self) -> Option<Kind> {
        let id = self.top()?;
        Some(self.context.kind(id))
    }

    fn pop_context_any(&mut self) -> Option<NodeId> {
        if let Some(module) = self.pop_module() {
            return Some(module);
        }
        if let Some(id) = self.pop_any() {
            let kind = self.context.kind(id);
            if kind == Kind::Type {
                if let Some(child) = self.context.child(id, 0)
                    && self.context.kind(child).is_context()
                {
                    return Some(child);
                }
                self.push(id);
                return None;
            }
            if kind.is_context() {
                return Some(id);
            }
            self.push(id);
        }
        None
    }

    /// Pop a `FirstElementMarker`-terminated list through `pop`. The elements
    /// are popped last first; the list has them in their logical order.
    fn pop_list(&mut self, pop: fn(&mut Self) -> Option<NodeId>) -> Option<List> {
        let mut elements = List::new();
        loop {
            let first = self.pop_kind(Kind::FirstElementMarker).is_some();
            let element = pop(self)?;
            self.context.prepend(&mut elements, element);
            if first {
                return Some(elements);
            }
        }
    }

    /// Pop every type on top of the stack, into their logical order.
    fn pop_types(&mut self) -> List {
        self.pop_while(|kind| kind == Kind::Type)
    }

    /// Pop operands while their kind passes `test`, into their logical order.
    fn pop_while(&mut self, test: fn(Kind) -> bool) -> List {
        let mut elements = List::new();
        while let Some(element) = self.pop_if(test) {
            self.context.prepend(&mut elements, element);
        }
        elements
    }

    /// Pop an associated type name (`<protocol>.<name>` or bare name).
    fn pop_assoc_type_name(&mut self) -> Option<NodeId> {
        let protocol = if let Some(ty) = self.pop_type() {
            let child = self.context.child(ty, 0);
            if child.is_some_and(|child| self.context.kind(child) == Kind::Protocol) {
                Some(ty)
            } else {
                self.push(ty);
                None
            }
        } else {
            None
        };
        let name = self.pop_kind(Kind::Identifier)?;
        self.node_with_opt(Kind::DependentAssociatedTypeRef, &[Some(name), protocol])
            .ok()
    }

    fn pop_assoc_type_path(&mut self) -> Option<NodeId> {
        let mut path = self.builder(Kind::AssocTypePath).ok()?;
        let elements = self.pop_list(Self::pop_assoc_type_name)?;
        self.context.push_list(&mut path, elements);
        Some(self.context.build(path))
    }

    fn pop_assoc_conformance_subject(&mut self) -> Option<NodeId> {
        if let Some(ty) = self.pop_type() {
            let child = self.context.child(ty, 0);
            if child.is_some_and(|child| {
                matches!(
                    self.context.kind(child),
                    Kind::DependentGenericParamType | Kind::DependentMemberType
                )
            }) {
                return Some(ty);
            }
            self.push(ty);
        }
        self.pop_assoc_type_path()
    }

    fn pop_any_protocol_conformance_list(&mut self) -> Option<NodeId> {
        let mut list = self.builder(Kind::AnyProtocolConformanceList).ok()?;
        if self.pop_kind(Kind::EmptyList).is_some() {
            return Some(self.context.build(list));
        }
        let elements = self.pop_list(Self::pop_any)?;
        self.context.push_list(&mut list, elements);
        Some(self.context.build(list))
    }

    fn pop_retroactive_protocol_conformance_ref(&mut self) -> Option<NodeId> {
        let module = self.pop_module()?;
        let protocol = self.pop_protocol()?;
        self.node_with(
            Kind::ProtocolConformanceRefInOtherModule,
            &[protocol, module],
        )
        .ok()
    }

    fn pop_concrete_protocol_conformance(&mut self) -> Option<NodeId> {
        let conditionals = self.pop_any_protocol_conformance_list()?;
        let reference = if let Some(id) = self.pop_any() {
            if matches!(
                self.context.kind(id),
                Kind::ProtocolConformanceRefInTypeModule
                    | Kind::ProtocolConformanceRefInProtocolModule
            ) {
                id
            } else {
                self.push(id);
                self.pop_retroactive_protocol_conformance_ref()?
            }
        } else {
            self.pop_retroactive_protocol_conformance_ref()?
        };
        let ty = self.pop_type()?;
        self.node_with(
            Kind::ConcreteProtocolConformance,
            &[ty, reference, conditionals],
        )
        .ok()
    }

    /// Pop a protocol nominally, accepting an already-built protocol type.
    fn pop_protocol(&mut self) -> Option<NodeId> {
        if let Some(id) = self.pop_any() {
            if self.context.kind(id) == Kind::Type {
                let child = self.context.child(id, 0);
                if child.is_some_and(|child| self.context.kind(child) == Kind::Protocol) {
                    return Some(id);
                }
                self.push(id);
                return None;
            }
            if self.context.kind(id).is_nominal() {
                return Some(id);
            }
            self.push(id);
        }
        let name = self.pop_decl_name()?;
        let context = self.pop_context_any()?;
        let protocol = self.node_with(Kind::Protocol, &[context, name]).ok()?;
        self.wrap_type(protocol).ok()
    }

    /// Pop a protocol conformance record.
    fn pop_protocol_conformance(&mut self) -> Option<NodeId> {
        let signature = self.pop_kind(Kind::DependentGenericSignature);
        let module = self.pop_module()?;
        let protocol = self.pop_protocol()?;
        let ty = self.pop_type()?;
        let mut node = self.builder(Kind::ProtocolConformance).ok()?;
        if let Some(signature) = signature {
            let signature = self
                .typed(Kind::DependentGenericType, &[signature, ty])
                .ok()?;
            self.context.push(&mut node, signature);
        } else {
            self.context.push(&mut node, ty);
        }
        self.context.push(&mut node, protocol);
        self.context.push(&mut node, module);
        Some(self.context.build(node))
    }

    fn wrap_type(&mut self, child: NodeId) -> PResult {
        let mut ty = self.builder(Kind::Type)?;
        self.context.push(&mut ty, child);
        Ok(self.context.build(ty))
    }

    /// Start a node; the caller pushes children and calls `Builder::build`.
    fn builder(&mut self, kind: Kind) -> PResult<Builder> {
        let builder = self.context.builder(kind);
        self.check_budget(builder)
    }

    fn alloc(&mut self, kind: Kind) -> PResult {
        let builder = self.builder(kind)?;
        Ok(self.context.build(builder))
    }

    fn alloc_text(&mut self, kind: Kind, text: &str) -> PResult {
        let builder = self.context.builder_text(kind, text);
        self.finish_builder(builder)
    }

    /// Store a node that needs no children.
    fn finish_builder(&mut self, builder: Builder) -> PResult {
        self.check_budget(())?;
        Ok(self.context.build(builder))
    }

    const fn check_budget<T: Copy>(&self, value: T) -> PResult<T> {
        if self.context.failed() {
            Err(Failure)
        } else {
            Ok(value)
        }
    }

    /// Build a numeric node, charging it against the node budget.
    fn alloc_value(&mut self, kind: Kind, value: u32) -> PResult {
        let builder = self.context.builder_value(kind, value);
        self.finish_builder(builder)
    }

    /// Start a global wrapper; the caller pushes children and builds it.
    fn global_builder(&mut self, code: Global, operand: GlobalOperand) -> PResult<Builder> {
        let builder = self.context.builder_global(code, operand);
        self.check_budget(builder)
    }

    fn node_with(&mut self, kind: Kind, children: &[NodeId]) -> PResult {
        let mut node = self.builder(kind)?;
        for &child in children {
            self.context.push(&mut node, child);
        }
        Ok(self.context.build(node))
    }

    /// Like [`Self::node_with`], but absent children keep their position.
    fn node_with_opt(&mut self, kind: Kind, children: &[Option<NodeId>]) -> PResult {
        let mut node = self.builder(kind)?;
        for &child in children.iter().flatten() {
            self.context.push(&mut node, child);
        }
        Ok(self.context.build(node))
    }

    fn typed(&mut self, kind: Kind, children: &[NodeId]) -> PResult {
        let node = self.node_with(kind, children)?;
        self.wrap_type(node)
    }

    fn with_children(&mut self, kind: Kind, children: &[NodeId]) -> PResult {
        self.node_with(kind, children)
    }

    /// Like [`Self::with_children`], but absent children keep their position.
    fn with_children_opt(&mut self, kind: Kind, children: &[Option<NodeId>]) -> PResult {
        self.node_with_opt(kind, children)
    }

    // ---- operators -----------------------------------------------------

    fn enter(&mut self) -> PResult<()> {
        self.input.enter().map_err(|_| Failure)
    }

    const fn leave(&mut self) {
        self.input.leave();
    }

    fn operator(&mut self) -> PResult {
        self.enter()?;
        let start = self.input.pos();
        let result = self.operator_inner();
        if result.is_err() {
            self.fail_pos = Some(self.fail_pos.map_or(start, |pos| pos.max(start)));
        }
        self.leave();
        result
    }

    fn operator_inner(&mut self) -> PResult {
        let checkpoint = self.input.checkpoint();
        let Some(byte) = self.next_byte() else {
            return Err(Failure);
        };
        match byte {
            b'A' => self.multi_substitutions(),
            b'B' => self.builtin_type(),
            b'C' => self.any_generic_type(Kind::Class),
            b'D' => self.type_mangling(),
            b'E' => self.extension_context(),
            b'F' => self.plain_function(),
            b'G' => self.bound_generic_type(),
            b'H' => self.runtime_record(),
            b'I' => self.impl_function_type(),
            b'K' => Ok(self.alloc(Kind::ThrowsAnnotation)?),
            b'L' => self.local_identifier(),
            b'R' => self.generic_requirement(),
            b'l' => self.generic_signature(false),
            b'r' => self.generic_signature(true),
            b'M' => self.metatype_global(),
            b'N' => self.type_metadata(),
            b'O' => self.any_generic_type(Kind::Enum),
            b'P' => self.any_generic_type(Kind::Protocol),
            b'Q' => self.archetype(),
            b'S' => self.standard_substitution(),
            b'T' => self.thunk_or_specialization(),
            b'V' => self.any_generic_type(Kind::Structure),
            b'W' => self.witness(),
            b'X' => self.special_type(),
            b'Y' => self.type_annotation(),
            b'Z' => self.static_entity(),
            b'a' => self.any_generic_type(Kind::TypeAlias),
            b'c' => self.function_type(Kind::FunctionType),
            b'd' => Ok(self.alloc(Kind::VariadicMarker)?),
            b'f' => self.function_entity(),
            b'g' => self.retroactive_conformance(),
            b'h' => self.type_wrapper(Kind::Shared),
            b'i' => self.subscript(),
            b'm' => self.metatype_type(),
            b'n' => self.type_wrapper(Kind::Owned),
            b'o' => self.operator_identifier(),
            b'p' => self.protocol_list_type(),
            b'q' => self.generic_param_typed(),
            b's' => self.alloc_text(Kind::Module, "Swift"),
            b't' => self.tuple_type(),
            b'u' => self.generic_type(),
            b'v' => self.variable(),
            b'w' => self.value_witness(),
            b'x' => self.builtin_generic_param(0, 0),
            b'y' => Ok(self.alloc(Kind::EmptyList)?),
            b'z' => self.type_wrapper(Kind::InOut),
            b'_' => Ok(self.alloc(Kind::FirstElementMarker)?),
            b'$' => self.integer_type(),
            _ => {
                self.input.reset(checkpoint);
                self.identifier()
            }
        }
    }

    fn identifier(&mut self) -> PResult {
        let first = self.peek().ok_or(Failure)?;
        if !first.is_ascii_digit() {
            return Err(Failure);
        }
        let mut word_substs = false;
        let mut punycoded = false;
        if self.next_if(b'0') {
            if self.next_if(b'0') {
                punycoded = true;
            } else {
                word_substs = true;
            }
        }
        if !word_substs && !punycoded {
            let count = self.decimal()?;
            if count == 0 {
                return Err(Failure);
            }
            let count = usize::try_from(count).map_err(|_| Failure)?;
            let slice = self.input.advance(count).map_err(|_| Failure)?;
            self.collect_words(slice);
            // Identifier bytes: a length can split a UTF-8 sequence, so text
            // is escaped rather than decoded.
            let node = self.alloc_text(Kind::Identifier, &text::cow(slice, Escape::Identifier))?;
            self.context.add_sub(node);
            return Ok(node);
        }
        let mut assembled: [u8; 512] = [0; 512];
        let mut len = 0_usize;
        loop {
            while word_substs {
                let Some(byte) = self.peek() else { break };
                if !byte.is_ascii_alphabetic() {
                    break;
                }
                self.advance(1)?;
                let (index, last) = if byte.is_ascii_lowercase() {
                    (usize::from(byte - b'a'), false)
                } else {
                    (usize::from(byte - b'A'), true)
                };
                let bytes = self.context.word(index).ok_or(Failure)?;
                let end = len.checked_add(bytes.len()).ok_or(Failure)?;
                if end > assembled.len() {
                    return Err(Failure);
                }
                assembled[len..end].copy_from_slice(bytes);
                len = end;
                if last {
                    word_substs = false;
                }
            }
            if self.next_if(b'0') {
                break;
            }
            let count = self.decimal()?;
            if count == 0 {
                return Err(Failure);
            }
            let count = usize::try_from(count).map_err(|_| Failure)?;
            if punycoded {
                // A Punycode payload that starts with a digit or `_` carries an
                // extra `_` between its length and the payload; the length
                // counts only the payload (Mangling.rst, "Identifiers").
                let _ = self.next_if(b'_');
            }
            let slice = self.input.advance(count).map_err(|_| Failure)?;
            if punycoded {
                let mut decoded = [0_u8; 512];
                let decoded_len = punycode_decode(slice, &mut decoded).ok_or(Failure)?;
                let dst = len.checked_add(decoded_len).ok_or(Failure)?;
                if dst > assembled.len() {
                    return Err(Failure);
                }
                assembled[len..dst].copy_from_slice(&decoded[..decoded_len]);
                len = dst;
            } else {
                let dst = len.checked_add(slice.len()).ok_or(Failure)?;
                if dst > assembled.len() {
                    return Err(Failure);
                }
                assembled[len..dst].copy_from_slice(slice);
                len = dst;
            }
            // Record words from the literal slice.
            self.collect_words(slice);
            if !word_substs {
                break;
            }
        }
        if len == 0 {
            return Err(Failure);
        }
        let text = text::cow(&assembled[..len], Escape::Identifier);
        let node = self.alloc_text(Kind::Identifier, &text)?;
        self.context.add_sub(node);
        Ok(node)
    }

    /// Record the word-substitution table for one identifier's bytes, the last
    /// that were read.
    ///
    /// Words stay raw bytes: substitution rebuilds the original identifier
    /// bytes, which are escaped once when the node's text is created.
    fn collect_words(&mut self, slice: &[u8]) {
        let input = self.input.pos() - slice.len();
        // Mirrors the reference demangler: a word starts at a non-digit,
        // non-underscore character and ends at `_`, end-of-slice, or an
        // uppercase letter that follows a non-uppercase one.
        let mut start: Option<usize> = None;
        for index in 0..=slice.len() {
            let byte = slice.get(index).copied().unwrap_or(0);
            if let Some(begin) = start {
                let previous = slice[index - 1];
                let ends = byte == b'_'
                    || byte == 0
                    || (!previous.is_ascii_uppercase() && byte.is_ascii_uppercase());
                if ends {
                    if index - begin >= 2 {
                        self.context.add_word(input + begin, index - begin);
                    }
                    start = None;
                }
            }
            if start.is_none() && byte != 0 && byte != b'_' && !byte.is_ascii_digit() {
                start = Some(index);
            }
        }
    }

    fn multi_substitutions(&mut self) -> PResult {
        let mut repeat: Option<u32> = None;
        loop {
            let checkpoint = self.input.checkpoint();
            let byte = self.next_byte().ok_or(Failure)?;
            if byte.is_ascii_lowercase() {
                let index = usize::from(byte - b'a');
                let node = self.substitution(index)?;
                let times = match repeat.take() {
                    Some(count) if count > 1 => count,
                    _ => 1,
                };
                self.push_repeated(node, times)?;
                continue;
            }
            if byte.is_ascii_uppercase() {
                let index = usize::from(byte - b'A');
                let node = self.substitution(index)?;
                // The terminating substitution is pushed by the caller; only
                // repetitions are pushed here.
                let times = match repeat.take() {
                    Some(count) if count > 1 => count - 1,
                    _ => 0,
                };
                self.push_repeated(node, times)?;
                return Ok(node);
            }
            if byte == b'_' {
                let index = repeat
                    .take()
                    .map_or(26, |encoded| encoded.saturating_add(27));
                return self.substitution(index as usize);
            }
            self.input.reset(checkpoint);
            repeat = Some(self.natural().ok_or(Failure)?);
        }
    }

    /// Push a substitution `times` times.
    ///
    /// The repeat count comes from the input, so the pushes are charged to the
    /// work budget: a short substitution cannot grow the stack without bound.
    fn push_repeated(&mut self, node: NodeId, times: u32) -> PResult<()> {
        if self
            .input
            .charge(usize::try_from(times).unwrap_or(usize::MAX))
            .is_err()
        {
            return Err(Failure);
        }
        for _ in 0..times {
            self.push(node);
        }
        Ok(())
    }

    fn substitution(&self, index: usize) -> PResult {
        self.context.sub(index).ok_or(Failure)
    }

    fn standard_substitution(&mut self) -> PResult {
        let checkpoint = self.input.checkpoint();
        match self.next_byte().ok_or(Failure)? {
            b'o' => self.alloc_text(Kind::Module, "__C"),
            b'C' => self.alloc_text(Kind::Module, "__C_Synthesized"),
            b'g' => {
                // Each optional layer becomes a nested AST node. Count all
                // `Sg` layers so a long chain cannot build a tree deep enough
                // to overflow the stack while it is printed.
                self.optional_layers = self.optional_layers.saturating_add(1);
                if self.optional_layers > self.limits.depth() {
                    self.input.exhaust(BudgetKind::ParseDepth);
                    return Err(Failure);
                }
                let optional = self.swift_type(Kind::BoundGenericEnum, "Optional")?;
                let mut list = self.builder(Kind::TypeList)?;
                if let Some(ty) = self.pop_type() {
                    self.context.push(&mut list, ty);
                }
                let list = self.context.build(list);
                let node = self.with_children(Kind::BoundGenericEnum, &[optional, list])?;
                let ty = self.wrap_type(node)?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            _ => {
                self.input.reset(checkpoint);
                let repeat = self.natural().unwrap_or(1).max(1);
                let second = self.next_if(b'c');
                let kind = self.next_byte().ok_or(Failure)?;
                let name = standard_type_name(kind, second).ok_or(Failure)?;
                let (kind, name) = name;
                let node = self.swift_type(kind, name)?;
                let ty = self.wrap_type(node)?;
                self.push_repeated(ty, repeat - 1)?;
                Ok(ty)
            }
        }
    }

    fn swift_type(&mut self, kind: Kind, name: &'static str) -> PResult {
        let module = self.alloc_text(Kind::Module, "Swift")?;
        let ident = self.alloc_text(Kind::Identifier, name)?;
        self.with_children(kind, &[module, ident])
    }

    fn builtin_type(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'f' | b'i' => {
                let width = self.natural().ok_or(Failure)?;
                if !self.next_if(b'_') {
                    return Err(Failure);
                }
                // A width is printed as a number, so its size costs no work.
                if width == 0 {
                    return Err(Failure);
                }
                let prefix = if code == b'f' {
                    "Builtin.FPIEEE"
                } else {
                    "Builtin.Int"
                };
                let builder = self
                    .context
                    .builder_format(Kind::BuiltinTypeName, format_args!("{prefix}{width}"));
                let node = self.finish_builder(builder)?;
                self.wrap_type(node)
            }
            b'v' => {
                let count = self.natural().ok_or(Failure)?;
                if !self.next_if(b'_') {
                    return Err(Failure);
                }
                if count == 0 {
                    return Err(Failure);
                }
                let element = self.pop_type_child().ok_or(Failure)?;
                let builder = self
                    .context
                    .builder_format(Kind::BuiltinVector, format_args!("Builtin.Vec{count}"));
                let mut node = self.check_budget(builder)?;
                self.context.push(&mut node, element);
                let node = self.context.build(node);
                self.wrap_type(node)
            }
            b'V' => {
                let element = self.pop_type().ok_or(Failure)?;
                let size = self.pop_type().ok_or(Failure)?;
                let mut node = self.builder(Kind::BuiltinFixedArray)?;
                self.context.push(&mut node, size);
                self.context.push(&mut node, element);
                let node = self.context.build(node);
                self.wrap_type(node)
            }
            b'W' => {
                let referent = self.pop_type().ok_or(Failure)?;
                let mut node = self.builder(Kind::BuiltinBorrow)?;
                self.context.push(&mut node, referent);
                let node = self.context.build(node);
                self.wrap_type(node)
            }
            _ => {
                let name = builtin_name(code).ok_or(Failure)?;
                let node = self.alloc_text(Kind::BuiltinTypeName, name)?;
                self.wrap_type(node)
            }
        }
    }

    fn any_generic_type(&mut self, kind: Kind) -> PResult {
        let name = self.pop_decl_name().ok_or(Failure)?;
        let context = self.pop_context_any().ok_or(Failure)?;
        let node = self.typed(kind, &[context, name])?;
        self.context.add_sub(node);
        Ok(node)
    }

    fn type_mangling(&mut self) -> PResult {
        let ty = self.pop_type().ok_or(Failure)?;
        let node = self.node_with(Kind::TypeMangling, &[ty])?;
        Ok(node)
    }

    fn bound_generic_type(&mut self) -> PResult {
        let retroactive = self.pop_retroactive_conformances()?;
        // Collect type lists: 'y' terminates a level; '_' separates levels.
        let mut lists = List::new();
        let mut has_args = false;
        loop {
            let mut list = self.builder(Kind::TypeList)?;
            let types = self.pop_types();
            has_args |= !types.is_empty();
            self.context.push_list(&mut list, types);
            let list = self.context.build(list);
            self.context.append(&mut lists, list);
            if self.pop_kind(Kind::EmptyList).is_some() {
                break;
            }
            if self.pop_kind(Kind::FirstElementMarker).is_none() {
                return Err(Failure);
            }
        }
        let nominal = self.pop_any_generic().ok_or(Failure)?;
        if !has_args {
            return Err(Failure);
        }
        let bound = self.bind_generic_args(nominal, lists)?;
        // The nominal may be shared through a substitution, so the retroactive
        // conformance is attached to a copy.
        let bound = match retroactive {
            Some(retroactive) => self.context.append_child(bound, retroactive),
            None => bound,
        };
        let ty = self.wrap_type(bound)?;
        self.context.add_sub(ty);
        Ok(ty)
    }

    /// Apply generic argument lists to nested nominal contexts.
    ///
    /// Arguments for the outermost type come first; each list is attached to
    /// the nominal it belongs to, rebuilding contexts from the outside in.
    fn bind_generic_args(&mut self, nominal: NodeId, lists: List) -> PResult {
        let mut inner_lists = lists;
        let args = self.context.pop_first(&mut inner_lists).ok_or(Failure)?;
        let kind = self.context.kind(nominal);
        let consumes = !matches!(
            kind,
            Kind::Variable
                | Kind::Subscript
                | Kind::ImplicitClosure
                | Kind::ExplicitClosure
                | Kind::DefaultArgumentInitializer
                | Kind::Initializer
                | Kind::PropertyWrapperBackingInitializer
                | Kind::PropertyWrappedFieldInitAccessor
                | Kind::PropertyWrapperInitFromProjectedValue
                | Kind::Static
        );
        let mut next = if consumes { inner_lists } else { lists };
        if kind == Kind::Subscript {
            let mut rest = next;
            while let Some(list) = self.context.pop_first(&mut rest)
                && self.context.node(list).is_leaf()
            {
                next = rest;
            }
        }
        let context = self.context.child(nominal, 0);
        let current = if next.is_empty() {
            nominal
        } else {
            let Some(context) = context else {
                return Err(Failure);
            };
            let parent = if self.context.kind(context) == Kind::Extension {
                let module = self.context.child(context, 0);
                let inner = self.context.child(context, 1).ok_or(Failure)?;
                let signature = self.context.child(context, 2);
                let bound_inner = self.bind_generic_args(inner, next)?;
                let mut extension = self.builder(Kind::Extension)?;
                self.context.push_opt(&mut extension, module);
                self.context.push(&mut extension, bound_inner);
                self.context.push_opt(&mut extension, signature);
                self.context.build(extension)
            } else {
                self.bind_generic_args(context, next)?
            };
            let mut children = self.context.children_from(nominal, 1);
            self.context.prepend(&mut children, parent);
            let rebuilt = self.context.rebuild_with_children(nominal, children);
            self.check_budget(rebuilt)?
        };
        if !consumes || self.context.child_count(args) == 0 {
            return Ok(current);
        }
        let bound_kind = match kind {
            Kind::Structure => Kind::BoundGenericStructure,
            Kind::Class => Kind::BoundGenericClass,
            Kind::Enum => Kind::BoundGenericEnum,
            Kind::Protocol => Kind::BoundGenericProtocol,
            Kind::Function | Kind::Constructor => Kind::BoundGenericFunction,
            _ => Kind::BoundGenericOtherNominal,
        };
        self.with_children(bound_kind, &[current, args])
    }

    fn function_type(&mut self, kind: Kind) -> PResult {
        self.function_type_node(kind)
    }

    fn function_type_node(&mut self, kind: Kind) -> PResult {
        // Components are pushed in the reverse of the mangling order.
        let sending = self.pop_kind(Kind::SendingResultFunctionType);
        let isolated = self.pop_any_of(&[
            Kind::IsolatedAnyFunctionType,
            Kind::NonIsolatedCallerFunctionType,
            Kind::GlobalActorFunctionType,
        ]);
        let differentiable = self.pop_kind(Kind::DifferentiableFunctionType);
        let throws = self.pop_any_of(&[Kind::ThrowsAnnotation, Kind::TypedThrowsAnnotation]);
        let sendable = self.pop_kind(Kind::ConcurrentFunctionType);
        let is_async = self.pop_kind(Kind::AsyncAnnotation);
        let params = self.function_params(Kind::ArgumentTuple)?;
        let result = self.function_params(Kind::ReturnType)?;
        let node = self.with_children_opt(
            kind,
            &[
                sending,
                isolated,
                differentiable,
                throws,
                sendable,
                is_async,
                Some(params),
                Some(result),
            ],
        )?;
        self.wrap_type(node)
    }

    fn function_params(&mut self, kind: Kind) -> PResult {
        let param = if self.pop_kind(Kind::EmptyList).is_some() {
            let tuple = self.alloc(Kind::Tuple)?;
            self.wrap_type(tuple)?
        } else {
            self.pop_type().ok_or(Failure)?
        };
        self.node_with(kind, &[param])
    }

    fn pop_any_of(&mut self, kinds: &[Kind]) -> Option<NodeId> {
        self.pop_if(|kind| kinds.contains(&kind))
    }

    fn plain_function(&mut self) -> PResult {
        let generic = self.pop_kind(Kind::DependentGenericSignature);
        let ty = self.function_type_node(Kind::FunctionType)?;
        let labels = self.pop_function_param_labels(ty)?;
        let ty = if let Some(generic) = generic {
            self.typed(Kind::DependentGenericType, &[generic, ty])?
        } else {
            ty
        };
        let name = self.pop_decl_name().ok_or(Failure)?;
        let context = self.pop_context_any().ok_or(Failure)?;
        self.with_children_opt(
            Kind::Function,
            &[Some(context), Some(name), labels, Some(ty)],
        )
    }

    /// Pop the parameter labels of a newly parsed function type.
    ///
    /// New-style manglings encode labels as operands pushed before the type;
    /// they are popped here and stored in a [`Kind::LabelList`]. Old-style
    /// (`_T`) manglings embed the labels in the tuple elements instead.
    fn pop_function_param_labels(&mut self, ty: NodeId) -> PResult<Option<NodeId>> {
        if !self.old_function_type && self.pop_kind(Kind::EmptyList).is_some() {
            return Ok(Some(self.alloc(Kind::LabelList)?));
        }
        let mut func = self.context.child(ty, 0);
        if let Some(node) = func
            && self.context.kind(node) == Kind::DependentGenericType
        {
            let inner = self.context.child(node, 1);
            func = match inner {
                Some(inner) if self.context.kind(inner) == Kind::Type => {
                    self.context.child(inner, 0)
                }
                other => other,
            };
        }
        let Some(func) = func else {
            return Ok(None);
        };
        let Some(args) = self.context.find_child(func, Kind::ArgumentTuple) else {
            return Ok(None);
        };
        let params = self.context.child(args, 0);
        let params = match params {
            Some(params) if self.context.kind(params) == Kind::Type => {
                self.context.child(params, 0)
            }
            other => other,
        };
        let count = match params {
            Some(params) if self.context.kind(params) == Kind::Tuple => {
                self.context.child_count(params)
            }
            _ => 1,
        };
        if count == 0 {
            return Ok(None);
        }
        if self.old_function_type {
            return self.old_function_param_labels(params);
        }
        let mut labels = List::new();
        let mut has_labels = false;
        for _ in 0..count {
            let label = self.pop_any().ok_or(Failure)?;
            match self.context.kind(label) {
                Kind::Identifier => has_labels = true,
                Kind::FirstElementMarker => {}
                _ => return Err(Failure),
            }
            self.context.prepend(&mut labels, label);
        }
        let mut list = self.builder(Kind::LabelList)?;
        if has_labels {
            self.context.push_list(&mut list, labels);
        }
        Ok(Some(self.context.build(list)))
    }

    /// The labels of an old-style (`_T0`) parameter tuple.
    ///
    /// Old manglings carry each label as the element's `TupleElementName`;
    /// like the reference, they are collected into a label list in which an
    /// unlabeled element is a [`Kind::FirstElementMarker`], so it prints as
    /// `_:`. A tuple without any label gets an empty list.
    fn old_function_param_labels(&mut self, params: Option<NodeId>) -> PResult<Option<NodeId>> {
        let Some(params) = params.filter(|&params| self.context.kind(params) == Kind::Tuple) else {
            return Ok(None);
        };
        let mut labels = List::new();
        let mut has_labels = false;
        let mut index = 0;
        while let Some(element) = self.context.child(params, index) {
            index += 1;
            let label = match self.context.find_child(element, Kind::TupleElementName) {
                Some(name) => {
                    has_labels = true;
                    let label = self.context.relabel(name, Kind::Identifier);
                    self.check_budget(label)?
                }
                None => self.alloc(Kind::FirstElementMarker)?,
            };
            self.context.append(&mut labels, label);
        }
        let mut list = self.builder(Kind::LabelList)?;
        if has_labels {
            self.context.push_list(&mut list, labels);
        }
        Ok(Some(self.context.build(list)))
    }

    fn pop_decl_name(&mut self) -> Option<NodeId> {
        let id = self.pop_any()?;
        if self.context.kind(id).is_decl_name() {
            Some(id)
        } else {
            self.push(id);
            None
        }
    }

    fn extension_context(&mut self) -> PResult {
        let generic = self.pop_kind(Kind::DependentGenericSignature);
        let module = self.pop_module().ok_or(Failure)?;
        let ty = self.pop_any_generic().ok_or(Failure)?;
        let node = if let Some(generic) = generic {
            self.with_children(Kind::Extension, &[module, ty, generic])?
        } else {
            self.with_children(Kind::Extension, &[module, ty])?
        };
        Ok(node)
    }

    fn generic_type(&mut self) -> PResult {
        let signature = self
            .pop_kind(Kind::DependentGenericSignature)
            .ok_or(Failure)?;
        let ty = self.pop_type().ok_or(Failure)?;
        let node = self.node_with(Kind::DependentGenericType, &[signature, ty])?;
        self.wrap_type(node)
    }

    fn generic_signature(&mut self, has_counts: bool) -> PResult {
        let mut sig = self.builder(Kind::DependentGenericSignature)?;
        if has_counts {
            while !self.next_if(b'l') {
                let count = if self.next_if(b'z') {
                    0
                } else {
                    self.index().ok_or(Failure)?.saturating_add(1)
                };
                let node = self.alloc_value(Kind::DependentGenericParamCount, count)?;
                self.context.push(&mut sig, node);
            }
        } else {
            let node = self.alloc_value(Kind::DependentGenericParamCount, 1)?;
            self.context.push(&mut sig, node);
        }
        // Requirements are already on the stack in mangling order; move them
        // into the signature in reverse to restore source order.
        let requirements = self.pop_while(is_requirement);
        self.context.push_list(&mut sig, requirements);
        Ok(self.context.build(sig))
    }

    fn generic_requirement(&mut self) -> PResult {
        let checkpoint = self.input.checkpoint();
        let code = self.next_byte().ok_or(Failure)?;
        let (constraint, subject_kind) = match code {
            b'V' => (ReqConstraint::ValueMarker, ReqType::Generic),
            b'v' => (ReqConstraint::PackMarker, ReqType::Generic),
            b'c' => (ReqConstraint::BaseClass, ReqType::Assoc),
            b'C' => (ReqConstraint::BaseClass, ReqType::CompoundAssoc),
            b'b' => (ReqConstraint::BaseClass, ReqType::Generic),
            b'B' => (ReqConstraint::BaseClass, ReqType::Substitution),
            b't' => (ReqConstraint::SameType, ReqType::Assoc),
            b'T' => (ReqConstraint::SameType, ReqType::CompoundAssoc),
            b's' => (ReqConstraint::SameType, ReqType::Generic),
            b'S' => (ReqConstraint::SameType, ReqType::Substitution),
            b'm' => (ReqConstraint::Layout, ReqType::Assoc),
            b'M' => (ReqConstraint::Layout, ReqType::CompoundAssoc),
            b'l' => (ReqConstraint::Layout, ReqType::Generic),
            b'L' => (ReqConstraint::Layout, ReqType::Substitution),
            b'p' => (ReqConstraint::Protocol, ReqType::Assoc),
            b'P' => (ReqConstraint::Protocol, ReqType::CompoundAssoc),
            b'Q' => (ReqConstraint::Protocol, ReqType::Substitution),
            b'h' => (ReqConstraint::SameShape, ReqType::Generic),
            b'i' => (ReqConstraint::Inverse, ReqType::Generic),
            b'I' => (ReqConstraint::Inverse, ReqType::Substitution),
            b'j' => (ReqConstraint::Inverse, ReqType::Assoc),
            b'J' => (ReqConstraint::Inverse, ReqType::CompoundAssoc),
            _ => {
                self.input.reset(checkpoint);
                (ReqConstraint::Protocol, ReqType::Generic)
            }
        };
        let inverse = if matches!(constraint, ReqConstraint::Inverse) {
            let index = self.index().ok_or(Failure)?;
            Some(self.alloc_value(Kind::Number, index)?)
        } else {
            None
        };
        let subject = match subject_kind {
            ReqType::Generic => self.generic_param()?,
            ReqType::Assoc => {
                let base = self.generic_param()?;
                let ty = self.assoc_type_simple(Some(base))?;
                self.context.add_sub(ty);
                ty
            }
            ReqType::CompoundAssoc => {
                let base = self.generic_param()?;
                let ty = self.assoc_type_compound(Some(base))?;
                self.context.add_sub(ty);
                ty
            }
            ReqType::Substitution => self.pop_type().ok_or(Failure)?,
        };
        match constraint {
            ReqConstraint::Protocol => {
                let protocol = self.pop_protocol().ok_or(Failure)?;
                self.with_children(
                    Kind::DependentGenericConformanceRequirement,
                    &[subject, protocol],
                )
            }
            ReqConstraint::PackMarker => {
                self.with_children(Kind::DependentGenericParamPackMarker, &[subject])
            }
            ReqConstraint::SameType | ReqConstraint::SameShape | ReqConstraint::ValueMarker => {
                let other = self.pop_type().ok_or(Failure)?;
                let kind = match constraint {
                    ReqConstraint::SameShape => Kind::DependentGenericSameShapeRequirement,
                    ReqConstraint::ValueMarker => Kind::DependentGenericParamValueMarker,
                    _ => Kind::DependentGenericSameTypeRequirement,
                };
                self.with_children(kind, &[subject, other])
            }
            ReqConstraint::BaseClass => {
                let other = self.pop_type().ok_or(Failure)?;
                self.with_children(
                    Kind::DependentGenericBaseClassRequirement,
                    &[subject, other],
                )
            }
            ReqConstraint::Layout => self.layout_requirement(subject),
            ReqConstraint::Inverse => self.with_children_opt(
                Kind::DependentGenericInverseConformanceRequirement,
                &[Some(subject), inverse],
            ),
        }
    }

    /// The constraint of a layout requirement on `subject`, after its code.
    fn layout_requirement(&mut self, subject: NodeId) -> PResult {
        let byte = self.next_byte().ok_or(Failure)?;
        let code = LayoutCode::from_byte(byte).ok_or(Failure)?;
        let builder = self.context.builder_layout(byte).ok_or(Failure)?;
        let mut node = self.check_budget(builder)?;
        self.context.push(&mut node, subject);
        // `E`/`M` carry a size and an alignment, `e`/`m`/`S` a size.
        if code.takes_size() {
            let size = self.index().ok_or(Failure)?;
            let size = self.alloc_value(Kind::Number, size)?;
            self.context.push(&mut node, size);
            if code.takes_alignment() {
                let alignment = self.index().ok_or(Failure)?;
                let alignment = self.alloc_value(Kind::Number, alignment)?;
                self.context.push(&mut node, alignment);
            }
        }
        Ok(self.context.build(node))
    }

    fn generic_param_typed(&mut self) -> PResult {
        let node = self.generic_param()?;
        self.wrap_type(node)
    }

    fn generic_param(&mut self) -> PResult {
        if self.next_if(b'd') {
            let depth = self.index().ok_or(Failure)?.saturating_add(1);
            let index = self.index().ok_or(Failure)?;
            return self.builtin_generic_param(depth, index);
        }
        if self.next_if(b'z') {
            return self.builtin_generic_param(0, 0);
        }
        if self.next_if(b's') {
            let node = self.alloc(Kind::ConstrainedExistentialSelf)?;
            return self.wrap_type(node);
        }
        let index = self.index().ok_or(Failure)?.saturating_add(1);
        self.builtin_generic_param(0, index)
    }

    fn builtin_generic_param(&mut self, depth: u32, index: u32) -> PResult {
        let mut node = self.builder(Kind::DependentGenericParamType)?;
        node.set_data(NodeData::Number {
            value: depth,
            len: index,
        });
        let node = self.context.build(node);
        self.wrap_type(node)
    }

    fn tuple_type(&mut self) -> PResult {
        let mut root = self.builder(Kind::Tuple)?;
        if self.pop_kind(Kind::EmptyList).is_none() {
            let mut elements = List::new();
            loop {
                let first = self.pop_kind(Kind::FirstElementMarker).is_some();
                let mut element = self.builder(Kind::TupleElement)?;
                if let Some(variadic) = self.pop_kind(Kind::VariadicMarker) {
                    self.context.push(&mut element, variadic);
                }
                if let Some(name) = self.pop_kind(Kind::Identifier) {
                    let name_node = self.context.relabel(name, Kind::TupleElementName);
                    self.context.push(&mut element, name_node);
                }
                let ty = self.pop_type().ok_or(Failure)?;
                self.context.push(&mut element, ty);
                let element = self.context.build(element);
                self.context.prepend(&mut elements, element);
                if first {
                    break;
                }
            }
            self.context.push_list(&mut root, elements);
        }
        let node = self.context.build(root);
        self.wrap_type(node)
    }

    fn protocol_list(&mut self) -> PResult {
        let mut list = self.builder(Kind::ProtocolList)?;
        if self.pop_kind(Kind::EmptyList).is_none() {
            let elements = self.pop_list(Self::pop_protocol).ok_or(Failure)?;
            self.context.push_list(&mut list, elements);
        }
        Ok(self.context.build(list))
    }

    fn protocol_list_type(&mut self) -> PResult {
        let list = self.protocol_list()?;
        self.typed(Kind::ProtocolListType, &[list])
    }

    fn metatype_type(&mut self) -> PResult {
        let ty = self.pop_type().ok_or(Failure)?;
        let node = self.typed(Kind::Metatype, &[ty])?;
        Ok(node)
    }

    fn type_wrapper(&mut self, kind: Kind) -> PResult {
        // These wrappers are built iteratively, so the cursor depth budget does
        // not grow. Count them explicitly: a rejected tree must not be deep
        // enough to overflow the stack while it is printed.
        self.wrapper_layers = self.wrapper_layers.saturating_add(1);
        if self.wrapper_layers > self.limits.depth() {
            self.input.exhaust(BudgetKind::ParseDepth);
            return Err(Failure);
        }
        let ty = self.pop_type_child().ok_or(Failure)?;
        let node = self.typed(kind, &[ty])?;
        Ok(node)
    }

    fn static_entity(&mut self) -> PResult {
        let entity = self.pop_any().ok_or(Failure)?;
        let node = self.with_children(Kind::Static, &[entity])?;
        Ok(node)
    }

    fn local_identifier(&mut self) -> PResult {
        if self.next_if(b'L') {
            let discriminator = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
            let name = self.pop_decl_name().ok_or(Failure)?;
            return self.with_children(Kind::PrivateDeclName, &[discriminator, name]);
        }
        if self.next_if(b'l') {
            let discriminator = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
            return self.with_children(Kind::PrivateDeclName, &[discriminator]);
        }
        if let Some(byte) = self.peek()
            && byte.is_ascii_alphabetic()
        {
            let related = [byte];
            self.advance(1)?;
            // One ASCII letter: the conversion cannot fail.
            let text = core::str::from_utf8(&related).map_err(|_| Failure)?;
            let kind = self.alloc_text(Kind::Identifier, text)?;
            let name = self.pop_any().ok_or(Failure)?;
            return self.with_children(Kind::RelatedEntityDeclName, &[kind, name]);
        }
        let discriminator = self.index().ok_or(Failure)?;
        let number = self.alloc_value(Kind::Number, discriminator)?;
        let name = self.pop_decl_name().ok_or(Failure)?;
        self.with_children(Kind::LocalDeclName, &[number, name])
    }

    fn variable(&mut self) -> PResult {
        let ty = self.pop_type().ok_or(Failure)?;
        let _labels = self.pop_kind(Kind::EmptyList);
        let name = self.pop_decl_name().ok_or(Failure)?;
        let accessor = self.next_accessor();
        let context = self.pop_context_any().ok_or(Failure)?;
        let mut node = match accessor {
            Some(code) => {
                let accessor = Accessor::from_code(accessor_code(code)).ok_or(Failure)?;
                let builder = self.context.builder_accessor(Kind::Variable, accessor);
                self.check_budget(builder)?
            }
            None => self.builder(Kind::Variable)?,
        };
        self.context.push(&mut node, context);
        self.context.push(&mut node, name);
        self.context.push(&mut node, ty);
        Ok(self.context.build(node))
    }

    fn next_accessor(&mut self) -> Option<u8> {
        let checkpoint = self.input.checkpoint();
        let byte = self.next_byte()?;
        match byte {
            b'g' | b'G' | b's' | b'm' | b'r' | b'M' | b'w' | b'W' | b'x' | b'y' | b'b' | b'z'
            | b'p' => Some(byte),
            b'a' | b'l' => {
                let _ = self.next_byte();
                Some(byte)
            }
            _ => {
                self.input.reset(checkpoint);
                None
            }
        }
    }

    fn subscript(&mut self) -> PResult {
        let ty = self.pop_type().ok_or(Failure)?;
        let labels = self.pop_function_param_labels(ty)?;
        let accessor = self.next_accessor();
        let context = self.pop_context_any().ok_or(Failure)?;
        let mut node = match accessor {
            Some(code) => {
                let accessor = Accessor::from_code(accessor_code(code)).ok_or(Failure)?;
                let builder = self.context.builder_accessor(Kind::Subscript, accessor);
                self.check_budget(builder)?
            }
            None => self.builder(Kind::Subscript)?,
        };
        self.context.push(&mut node, context);
        self.context.push_opt(&mut node, labels);
        self.context.push(&mut node, ty);
        Ok(self.context.build(node))
    }

    fn function_entity(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'C' | b'c' => {
                let private = self.pop_kind(Kind::PrivateDeclName);
                let ty = self.pop_type().ok_or(Failure)?;
                let labels = self.pop_function_param_labels(ty)?;
                let context = self.pop_context_any().ok_or(Failure)?;
                let kind = if code == b'C' {
                    Kind::Allocator
                } else {
                    Kind::Constructor
                };
                self.with_children_opt(kind, &[Some(context), labels, Some(ty), private])
            }
            b'D' | b'd' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                let kind = if code == b'D' {
                    DeinitializerKind::Deallocating
                } else {
                    DeinitializerKind::Deinit
                };
                let builder = self.context.builder_deinit(kind);
                let mut node = self.check_budget(builder)?;
                self.context.push(&mut node, context);
                Ok(self.context.build(node))
            }
            b'U' | b'u' => {
                let index = self.index().ok_or(Failure)?;
                let ty = self.pop_type().ok_or(Failure)?;
                let context = self.pop_context_any().ok_or(Failure)?;
                let kind = if code == b'U' {
                    Kind::ExplicitClosure
                } else {
                    Kind::ImplicitClosure
                };
                let builder = self.context.builder_index(kind, index);
                let mut node = self.check_budget(builder)?;
                self.context.push(&mut node, context);
                self.context.push(&mut node, ty);
                Ok(self.context.build(node))
            }
            b'A' => {
                let index = self.index().ok_or(Failure)?;
                let context = self.pop_context_any().ok_or(Failure)?;
                let builder = self
                    .context
                    .builder_index(Kind::DefaultArgumentInitializer, index);
                let mut node = self.check_budget(builder)?;
                self.context.push(&mut node, context);
                Ok(self.context.build(node))
            }
            b'i' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::Initializer, &[context])
            }
            b'P' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::PropertyWrapperBackingInitializer, &[context])
            }
            b'F' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::PropertyWrappedFieldInitAccessor, &[context])
            }
            b'W' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::PropertyWrapperInitFromProjectedValue, &[context])
            }
            b'p' => {
                let name = self.pop_decl_name().ok_or(Failure)?;
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::GenericTypeParamDecl, &[context, name])
            }
            b'm' => {
                let ty = self.pop_type().ok_or(Failure)?;
                let labels = self.pop_function_param_labels(ty)?;
                let name = self.pop_decl_name().ok_or(Failure)?;
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children_opt(Kind::Macro, &[Some(context), Some(name), labels, Some(ty)])
            }
            b'M' => self.macro_expansion(),
            _ => Err(Failure),
        }
    }

    fn macro_expansion(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        if code == b'X' {
            let line = self.index().ok_or(Failure)?;
            let column = self.index().ok_or(Failure)?;
            let line_node = self.alloc_value(Kind::Number, line)?;
            let column_node = self.alloc_value(Kind::Number, column)?;
            let buffer = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
            let module = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
            return self.with_children(
                Kind::MacroExpansionLoc,
                &[module, buffer, line_node, column_node],
            );
        }
        let (kind, freestanding) = match code {
            b'f' => (Kind::FreestandingMacroExpansion, true),
            b'u' => (Kind::MacroExpansionUniqueName, false),
            _ => (Kind::AttachedMacroExpansion, false),
        };
        let role = if kind == Kind::AttachedMacroExpansion {
            Some(MacroRole::from_byte(code).ok_or(Failure)?)
        } else {
            None
        };
        let macro_name = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
        let private = if freestanding {
            self.pop_kind(Kind::PrivateDeclName)
        } else {
            None
        };
        let attached_name = if role.is_some() {
            self.pop_decl_name()
        } else {
            None
        };
        let context = if self.peek_context().is_some_and(|kind| {
            matches!(
                kind,
                Kind::FreestandingMacroExpansion | Kind::MacroExpansionUniqueName
            )
        }) {
            self.pop_any().ok_or(Failure)?
        } else {
            self.pop_context_any().ok_or(Failure)?
        };
        let discriminator = self.index().ok_or(Failure)?;
        let discriminator = self.alloc_value(Kind::Number, discriminator)?;
        let mut node = match role {
            Some(role) => {
                let builder = self.context.builder_macro_role(kind, role);
                self.check_budget(builder)?
            }
            None => self.builder(kind)?,
        };
        self.context.push(&mut node, context);
        if let Some(attached_name) = attached_name {
            self.context.push(&mut node, attached_name);
        }
        self.context.push(&mut node, macro_name);
        self.context.push(&mut node, discriminator);
        self.context.push_opt(&mut node, private);
        Ok(self.context.build(node))
    }

    fn dependent_conformance_index(&mut self) -> Option<NodeId> {
        let index = self.index()?;
        if index == 0 {
            return None;
        }
        if index == 1 {
            return self.alloc(Kind::Number).ok();
        }
        self.alloc_value(Kind::Number, index - 2).ok()
    }

    fn pop_dependent_conformance(&mut self) -> Option<NodeId> {
        let id = self.pop_any()?;
        if matches!(
            self.context.kind(id),
            Kind::DependentProtocolConformanceRoot
                | Kind::DependentProtocolConformanceInherited
                | Kind::DependentProtocolConformanceAssociated
                | Kind::DependentProtocolConformanceOpaque
        ) {
            Some(id)
        } else {
            self.push(id);
            None
        }
    }

    fn retroactive_conformance(&mut self) -> PResult {
        let index = self.index().ok_or(Failure)?;
        let index = self.alloc_value(Kind::Number, index)?;
        let conformance = self.pop_any().ok_or(Failure)?;
        self.with_children(Kind::RetroactiveConformance, &[index, conformance])
    }

    fn type_metadata(&mut self) -> PResult {
        let inner = self.pop_any().ok_or(Failure)?;
        self.global(Global::TypeMetadata, inner)
    }

    /// `type protocol-conformance 'Wl'` or `'WL'`: a lazy witness table
    /// accessor or cache variable, whose children are the type and the
    /// conformance.
    fn lazy_witness_table(&mut self, code: Global) -> PResult {
        let conformance = self.pop_protocol_conformance().ok_or(Failure)?;
        let ty = self.pop_type().ok_or(Failure)?;
        let mut node = self.global_builder(code, GlobalOperand::None)?;
        self.context.push(&mut node, ty);
        self.context.push(&mut node, conformance);
        Ok(self.context.build(node))
    }

    /// `context (decl-name '_')+ 'WZ'` or `'Wz'`: a global one-time
    /// initialization function or token for the listed variables.
    fn global_variable_once(&mut self, code: Global) -> PResult {
        let mut names = List::new();
        while self.pop_kind(Kind::FirstElementMarker).is_some() {
            let name = self.pop_decl_name().ok_or(Failure)?;
            self.context.prepend(&mut names, name);
        }
        if names.is_empty() {
            return Err(Failure);
        }
        let mut list = self.builder(Kind::GlobalVariableOnceDeclList)?;
        self.context.push_list(&mut list, names);
        let list = self.context.build(list);
        let context = self.pop_context_any().ok_or(Failure)?;
        let mut node = self.global_builder(code, GlobalOperand::None)?;
        self.context.push(&mut node, context);
        self.context.push(&mut node, list);
        Ok(self.context.build(node))
    }

    fn global(&mut self, code: Global, inner: impl Into<Option<NodeId>>) -> PResult {
        let mut node = self.global_builder(code, GlobalOperand::None)?;
        self.context.push_opt(&mut node, inner.into());
        Ok(self.context.build(node))
    }

    fn global_index(
        &mut self,
        code: Global,
        inner: impl Into<Option<NodeId>>,
        index: u32,
    ) -> PResult {
        let mut node = self.global_builder(code, GlobalOperand::Index(index))?;
        self.context.push_opt(&mut node, inner.into());
        Ok(self.context.build(node))
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn impl_function_type(&mut self) -> PResult {
        let pattern = self.next_if(b's');
        let invocation = !pattern && self.next_if(b'I');
        let mut node = self.builder(Kind::ImplFunctionType)?;
        if pattern || invocation {
            let retroactive = self.pop_retroactive_conformances()?;
            let list = self.pop_bound_type_list()?;
            if pattern {
                let signature = self
                    .pop_kind(Kind::DependentGenericSignature)
                    .ok_or(Failure)?;
                let _pseudo = self.next_if(b'P');
                let mut subs = self.builder(Kind::ImplPatternSubstitutions)?;
                self.context.push(&mut subs, signature);
                self.context.push(&mut subs, list);
                self.context.push_opt(&mut subs, retroactive);
                let subs = self.context.build(subs);
                self.context.push(&mut node, subs);
            } else {
                let mut subs = self.builder(Kind::ImplInvocationSubstitutions)?;
                self.context.push(&mut subs, list);
                self.context.push_opt(&mut subs, retroactive);
                let subs = self.context.build(subs);
                self.context.push(&mut node, subs);
            }
        }
        let signature = self.pop_kind(Kind::DependentGenericSignature);
        if signature.is_some() {
            let _pseudo = self.next_if(b'P');
        }

        if self.next_if(b'e') {
            let child = self.alloc(Kind::ImplEscaping)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'A') {
            let child = self.alloc(Kind::ImplErasedIsolation)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'N') {
            let child = self.alloc(Kind::ImplNonisolatedNonsending)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'O') {
            let callable = self.next_if(b'o');
            let child = self.impl_child(Kind::ImplCalledOnce, u8::from(callable))?;
            self.context.push(&mut node, child);
        }
        if matches!(self.peek(), Some(b'd' | b'l' | b'f' | b'r')) {
            let code = self.next_byte().ok_or(Failure)?;
            let child = self.impl_child(Kind::ImplDifferentiabilityKind, code)?;
            self.context.push(&mut node, child);
        }
        let callee = self.next_byte().ok_or(Failure)?;
        if !matches!(callee, b'y' | b'g' | b'x' | b't') {
            return Err(Failure);
        }
        let child = self.impl_child(Kind::ImplCalleeConvention, callee)?;
        self.context.push(&mut node, child);

        // Optional function representation.
        let representation_checkpoint = self.input.checkpoint();
        let representation = self.peek().ok_or(Failure)?;
        let mut with_clang_type = false;
        let representation = match representation {
            b'B' | b'C' | b'M' | b'O' | b'J' | b'K' | b'V' | b'W' => {
                self.advance(1)?;
                Some(representation)
            }
            b'z' => {
                self.advance(1)?;
                let inner = self.next_byte().ok_or(Failure)?;
                match inner {
                    b'B' | b'C' => {
                        with_clang_type = true;
                        Some(inner)
                    }
                    _ => {
                        self.input.reset(representation_checkpoint);
                        None
                    }
                }
            }
            _ => None,
        };
        if let Some(code) = representation {
            if with_clang_type {
                return Err(Failure);
            }
            let child = self.impl_child(Kind::ImplFunctionConvention, code)?;
            self.context.push(&mut node, child);
        }

        if matches!(self.peek(), Some(b'A' | b'I' | b'G')) {
            let code = self.next_byte().ok_or(Failure)?;
            let child = self.impl_child(Kind::ImplCoroutineKind, code)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'h') {
            let child = self.alloc(Kind::ImplSendable)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'H') {
            let child = self.alloc(Kind::ImplAsync)?;
            self.context.push(&mut node, child);
        }
        if self.next_if(b'T') {
            let child = self.alloc(Kind::ImplSendingResult)?;
            self.context.push(&mut node, child);
        }
        if let Some(signature) = signature {
            self.context.push(&mut node, signature);
        }

        // Entries that this production adds; it does not nest.
        self.context.scratch().entries.clear();
        while let Some(code) = self.peek_param_convention() {
            self.impl_entry(Kind::ImplParameter, code)?;
        }
        while let Some(code) = self.peek_result_convention() {
            self.impl_entry(Kind::ImplResult, code)?;
        }
        while self.next_if(b'Y') {
            let code = self.peek().ok_or(Failure)?;
            self.impl_entry(Kind::ImplYield, code)?;
        }
        if self.next_if(b'z') {
            let code = self.peek().ok_or(Failure)?;
            self.impl_entry(Kind::ImplErrorResult, code)?;
        }
        if !self.next_if(b'_') {
            return Err(Failure);
        }
        // Attach the mangled types in reverse order.
        for index in (0..self.context.scratch().entries.len()).rev() {
            let ty = self.pop_type().ok_or(Failure)?;
            let mut entry = self.context.scratch().entries[index];
            self.context.push(&mut entry, ty);
            self.context.scratch().entries[index] = entry;
        }
        for index in 0..self.context.scratch().entries.len() {
            let entry = self.context.scratch().entries[index];
            let entry = self.context.build(entry);
            self.context.push(&mut node, entry);
        }
        let node = self.context.build(node);
        self.wrap_type(node)
    }

    /// A one-byte `Impl*` child.
    fn impl_child(&mut self, kind: Kind, code: u8) -> PResult {
        let builder = self.context.builder_impl(kind, code);
        self.finish_builder(builder)
    }

    fn pop_retroactive_conformances(&mut self) -> PResult<Option<NodeId>> {
        let conformances = self.pop_while(|kind| kind == Kind::RetroactiveConformance);
        if conformances.is_empty() {
            return Ok(None);
        }
        let mut list = self.builder(Kind::TypeList)?;
        self.context.push_list(&mut list, conformances);
        Ok(Some(self.context.build(list)))
    }

    fn pop_bound_type_list(&mut self) -> PResult {
        let mut list = self.builder(Kind::TypeList)?;
        let mut types = List::new();
        loop {
            while let Some(ty) = self.pop_type() {
                self.context.prepend(&mut types, ty);
            }
            if self.pop_kind(Kind::EmptyList).is_some() {
                break;
            }
            if self.pop_kind(Kind::FirstElementMarker).is_none() {
                return Err(Failure);
            }
        }
        self.context.push_list(&mut list, types);
        Ok(self.context.build(list))
    }

    fn peek_param_convention(&self) -> Option<u8> {
        let byte = self.peek()?;
        matches!(
            byte,
            b'i' | b'c'
                | b'l'
                | b'b'
                | b'n'
                | b'X'
                | b'x'
                | b'g'
                | b'e'
                | b'y'
                | b'v'
                | b'p'
                | b'm'
        )
        .then_some(byte)
    }

    fn peek_result_convention(&self) -> Option<u8> {
        let byte = self.peek()?;
        matches!(
            byte,
            b'r' | b'o' | b'd' | b'u' | b'a' | b'k' | b'l' | b'g' | b'm'
        )
        .then_some(byte)
    }

    fn impl_entry(&mut self, kind: Kind, convention: u8) -> PResult<()> {
        self.advance(1)?;
        let mut entry = self.builder(kind)?;
        let child = self.impl_child(Kind::ImplConvention, convention)?;
        self.context.push(&mut entry, child);
        // Optional differentiability, sending, isolation and implicit-leading
        // markers, in that order.
        for marker in 0..4 {
            let code = match marker {
                0 => b'w',
                1 => b'T',
                2 => b'I',
                _ => b'L',
            };
            if self.next_if(code) {
                let node = self.alloc(match marker {
                    0 => Kind::ImplDifferentiability,
                    1 => Kind::ImplSending,
                    2 => Kind::ImplIsolated,
                    _ => Kind::ImplImplicitLeading,
                })?;
                self.context.push(&mut entry, node);
            }
        }
        self.context.scratch().entries.push(entry);
        Ok(())
    }

    fn runtime_record(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'n' => {
                let inner = self.pop_type().ok_or(Failure)?;
                self.global(Global::NominalTypeDescriptorRecord, inner)
            }
            b'c' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ProtocolConformanceDescriptorRecord, inner)
            }
            b'r' => {
                let inner = self.pop_protocol().ok_or(Failure)?;
                self.global(Global::ProtocolDescriptorRecord, inner)
            }
            b'o' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::OpaqueTypeDescriptorRecord, inner)
            }
            b'F' => self.global(Global::AccessibleFunctionRecord, None),
            b'P' => {
                let protocol = self.pop_protocol().ok_or(Failure)?;
                self.node_with(Kind::ProtocolConformanceRefInTypeModule, &[protocol])
            }
            b'p' => {
                let protocol = self.pop_protocol().ok_or(Failure)?;
                self.node_with(Kind::ProtocolConformanceRefInProtocolModule, &[protocol])
            }
            b'C' => {
                let node = self.pop_concrete_protocol_conformance().ok_or(Failure)?;
                Ok(node)
            }
            b'X' => {
                let list = self.pop_any_protocol_conformance_list().ok_or(Failure)?;
                self.node_with(Kind::PackProtocolConformance, &[list])
            }
            b'D' => {
                let index = self.dependent_conformance_index().ok_or(Failure)?;
                let protocol = self.pop_protocol().ok_or(Failure)?;
                let ty = self.pop_type().ok_or(Failure)?;
                self.node_with(
                    Kind::DependentProtocolConformanceRoot,
                    &[ty, protocol, index],
                )
            }
            b'I' => {
                let index = self.dependent_conformance_index().ok_or(Failure)?;
                let protocol = self.pop_protocol().ok_or(Failure)?;
                let nested = self.pop_dependent_conformance().ok_or(Failure)?;
                self.node_with(
                    Kind::DependentProtocolConformanceInherited,
                    &[nested, protocol, index],
                )
            }
            b'A' => {
                let index = self.dependent_conformance_index().ok_or(Failure)?;
                let protocol = self.pop_protocol().ok_or(Failure)?;
                let ty = self.pop_type().ok_or(Failure)?;
                let assoc =
                    self.node_with(Kind::DependentAssociatedConformance, &[ty, protocol])?;
                let nested = self.pop_dependent_conformance().ok_or(Failure)?;
                self.node_with(
                    Kind::DependentProtocolConformanceAssociated,
                    &[nested, assoc, index],
                )
            }
            b'O' => {
                let ty = self.pop_type().ok_or(Failure)?;
                let conformance = self.pop_dependent_conformance().ok_or(Failure)?;
                self.node_with(Kind::DependentProtocolConformanceOpaque, &[conformance, ty])
            }
            _ => Err(Failure),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn metatype_global(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'f' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::FullTypeMetadata, inner)
            }
            b'P' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataPattern, inner)
            }
            b'a' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataAccess, inner)
            }
            b'A' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ReflectionMetadataAssocTypeDescriptor, inner)
            }
            b'c' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ProtocolConformanceDescriptor, inner)
            }
            b'S' => {
                let inner = self.pop_protocol().ok_or(Failure)?;
                self.global(Global::ProtocolSelfConformanceDescriptor, inner)
            }
            b'n' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::NominalTypeDescriptor, inner)
            }
            b'p' => {
                let inner = self.pop_protocol().ok_or(Failure)?;
                self.global(Global::ProtocolDescriptor, inner)
            }
            b'I' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataInstantiationCache, inner)
            }
            b'i' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataInstantiationFunction, inner)
            }
            b'l' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataSingletonInitCache, inner)
            }
            b'L' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataLazyCache, inner)
            }
            b'D' | b'd' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataDemanglingCache, inner)
            }
            b'R' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::TypeMetadataMangledNameRef, inner)
            }
            b'm' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ClassMetaclass, inner)
            }
            b'u' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ClassMethodLookupFunction, inner)
            }
            b'U' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ObjcMetadataUpdate, inner)
            }
            b'V' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::PropertyDescriptor, inner)
            }
            b'Q' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::OpaqueTypeDescriptor, inner)
            }
            b's' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ObjcResilientClassStub, inner)
            }
            b't' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::FullObjcResilientClassStub, inner)
            }
            b'o' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ClassMetadataBaseOffset, inner)
            }
            b'r' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::GenericTypeCompletionFunction, inner)
            }
            b'X' => {
                let sub = self.next_byte().ok_or(Failure)?;
                let inner = self.pop_any().ok_or(Failure)?;
                let global = match sub {
                    b'M' => Global::ModuleDescriptor,
                    b'E' => Global::ExtensionDescriptor,
                    b'X' => Global::AnonymousContextDescriptor,
                    _ => return Err(Failure),
                };
                self.global(global, inner)
            }
            _ => Err(Failure),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn witness(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'P' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ProtocolWitnessTable, inner)
            }
            b'a' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ProtocolWitnessTableAccessor, inner)
            }
            b'p' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ProtocolWitnessTablePattern, inner)
            }
            b'I' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::GenericWitnessTableInstantiationFunction, inner)
            }
            b'G' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::GenericProtocolWitnessTable, inner)
            }
            b'r' => {
                let inner = self.pop_protocol_conformance().ok_or(Failure)?;
                self.global(Global::ResilientProtocolWitnessTable, inner)
            }
            b'L' => self.lazy_witness_table(Global::LazyProtocolWitnessTableCache),
            b'l' => self.lazy_witness_table(Global::LazyProtocolWitnessTableAccessor),
            b'T' => {
                let protocol_ty = self.pop_type().ok_or(Failure)?;
                let conforming = self.pop_assoc_type_path().ok_or(Failure)?;
                let conformance = self.pop_protocol_conformance().ok_or(Failure)?;
                let mut node = self.global_builder(
                    Global::AssociatedTypeWitnessTableAccessor,
                    GlobalOperand::None,
                )?;
                self.context.push(&mut node, conformance);
                self.context.push(&mut node, conforming);
                self.context.push(&mut node, protocol_ty);
                Ok(self.context.build(node))
            }
            b'b' => {
                let protocol_ty = self.pop_type().ok_or(Failure)?;
                let conformance = self.pop_protocol_conformance().ok_or(Failure)?;
                let mut node = self.global_builder(
                    Global::BaseProtocolWitnessTableAccessor,
                    GlobalOperand::None,
                )?;
                self.context.push(&mut node, conformance);
                self.context.push(&mut node, protocol_ty);
                Ok(self.context.build(node))
            }
            b'S' => {
                let inner = self.pop_protocol().ok_or(Failure)?;
                self.global(Global::ProtocolSelfConformanceWitnessTable, inner)
            }
            b'V' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ValueWitnessTable, inner)
            }
            b'v' => {
                let directness = match self.next_byte().ok_or(Failure)? {
                    b'd' => false,
                    b'i' => true,
                    _ => return Err(Failure),
                };
                let inner = self.pop_any().ok_or(Failure)?;
                let mut node = self
                    .global_builder(Global::FieldOffset, GlobalOperand::Directness(directness))?;
                self.context.push(&mut node, inner);
                Ok(self.context.build(node))
            }
            b'C' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.with_children(Kind::EnumCase, &[inner])
            }
            b'O' => {
                let inner = self.pop_any().ok_or(Failure)?;
                let op = self.next_byte().ok_or(Failure)?;
                let global = match op {
                    b'y' => Global::OutlinedCopy,
                    b'e' => Global::OutlinedConsume,
                    b'r' => Global::OutlinedRetain,
                    b's' => Global::OutlinedRelease,
                    b'B' | b'b' => Global::OutlinedInitWithTake,
                    b'C' | b'c' => Global::OutlinedInitWithCopy,
                    b'D' | b'd' => Global::OutlinedAssignWithTake,
                    b'F' | b'f' => Global::OutlinedAssignWithCopy,
                    b'H' | b'h' => Global::OutlinedDestroy,
                    b'i' => Global::OutlinedEnumTagStore,
                    b'j' => Global::OutlinedEnumProjectData,
                    b'g' => Global::OutlinedEnumGetTag,
                    _ => return Err(Failure),
                };
                self.global(global, inner)
            }
            b'Z' => self.global_variable_once(Global::GlobalVariableOnceFunction),
            b'z' => self.global_variable_once(Global::GlobalVariableOnceToken),
            b'J' => self.differentiability_witness(),
            _ => Err(Failure),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn thunk_or_specialization(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'o' => self.attribute(AttributeKind::Objc),
            b'O' => self.attribute(AttributeKind::NonObjc),
            b'D' => self.attribute(AttributeKind::Dynamic),
            b'd' => self.attribute(AttributeKind::Super),
            b'g' | b'G' | b'B' | b's' | b'i' => self.generic_specialization(code),
            b'f' => self.function_specialization(),
            b't' => self.generic_specialization_with_dropped_args(),
            b'V' => {
                let base = self.pop_any().ok_or(Failure)?;
                let derived = self.pop_any().ok_or(Failure)?;
                self.with_children(Kind::VTableThunk, &[derived, base])
            }
            b'C' => {
                let ty = self.pop_type().ok_or(Failure)?;
                self.with_children(Kind::CoroutineContinuationPrototype, &[ty])
            }
            b'A' => self.global(Global::PartialApplyForwarder, None),
            b'a' => self.global(Global::PartialApplyObjcForwarder, None),
            b'R' | b'r' => {
                let code = if code == b'R' {
                    Global::ReabstractionThunkHelper
                } else {
                    Global::ReabstractionThunk
                };
                let signature = self.pop_kind(Kind::DependentGenericSignature);
                let first = self.pop_type().ok_or(Failure)?;
                let second = self.pop_type().ok_or(Failure)?;
                let mut node = self.global_builder(code, GlobalOperand::None)?;
                self.context.push_opt(&mut node, signature);
                self.context.push(&mut node, first);
                self.context.push(&mut node, second);
                Ok(self.context.build(node))
            }
            b'j' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::DispatchThunk, inner)
            }
            b'q' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::MethodDescriptor, inner)
            }
            b'u' => self.global(Global::AsyncFunctionPointer, None),
            b'X' => self.global(Global::DynamicallyReplaceableFunctionVar, None),
            b'x' => self.global(Global::DynamicallyReplaceableFunctionKey, None),
            b'I' => self.global(Global::DynamicallyReplaceableFunctionImpl, None),
            b'm' => self.global(Global::MergedFunction, None),
            b'E' => self.global(Global::DistributedThunk, None),
            b'F' => self.global(Global::DistributedAccessor, None),
            b'W' => {
                let entity = self.pop_any().ok_or(Failure)?;
                let conformance = self.pop_protocol_conformance().ok_or(Failure)?;
                let mut node =
                    self.global_builder(Global::ProtocolWitnessThunk, GlobalOperand::None)?;
                self.context.push(&mut node, conformance);
                self.context.push(&mut node, entity);
                Ok(self.context.build(node))
            }
            b'S' => {
                let inner = self.pop_any().ok_or(Failure)?;
                self.global(Global::ProtocolSelfConformanceWitnessThunk, inner)
            }
            b'w' => {
                let sub = self.next_byte().ok_or(Failure)?;
                let global = match sub {
                    b'a' => Global::BackDeploymentCopy,
                    b'b' => Global::BackDeploymentThunk,
                    b'B' => Global::BackDeploymentFallback,
                    b'S' => Global::HasSymbolQuery,
                    b'c' => Global::CoroFunctionPointer,
                    b'd' => Global::DefaultOverride,
                    _ => return Err(Failure),
                };
                self.global(global, None)
            }
            b'Y' | b'Q' => {
                let index = self.index().ok_or(Failure)?;
                let style = if code == b'Y' {
                    ResumeStyle::Suspend
                } else {
                    ResumeStyle::Await
                };
                let operand = GlobalOperand::IndexAndResume { index, style };
                let node = self.global_builder(Global::ResumePartialFunction, operand)?;
                Ok(self.context.build(node))
            }
            b'v' => {
                let index = self.index().ok_or(Failure)?;
                let read_only = self.next_if(b'r');
                let global = if read_only {
                    Global::OutlinedReadOnlyObject
                } else {
                    Global::OutlinedVariable
                };
                self.global_index(global, None, index)
            }
            b'e' => {
                let mut params = [0_u8; 8];
                let mut len = 0_usize;
                if !self.next_if(b'_') {
                    let kind = self.next_byte().ok_or(Failure)?;
                    if !matches!(kind, b'o' | b'p' | b'a' | b'm') {
                        return Err(Failure);
                    }
                    params[0] = kind;
                    len = 1;
                    loop {
                        if self.next_if(b'_') {
                            break;
                        }
                        let byte = self.next_byte().ok_or(Failure)?;
                        if !matches!(byte, b'n' | b'b' | b'g') || len >= params.len() {
                            return Err(Failure);
                        }
                        params[len] = byte;
                        len += 1;
                    }
                }
                // `o`/`p`/`a`/`m`/`n`/`b`/`g` bytes only: the conversion
                // cannot fail.
                let text = core::str::from_utf8(&params[..len]).map_err(|_| Failure)?;
                let mut node =
                    self.global_builder(Global::OutlinedBridgedMethod, GlobalOperand::None)?;
                self.context.set_text(&mut node, text);
                Ok(self.context.build(node))
            }
            b'l' => {
                let assoc = self.pop_assoc_type_name().ok_or(Failure)?;
                self.global(Global::AssociatedTypeDescriptor, assoc)
            }
            b'L' => {
                let protocol = self.pop_protocol().ok_or(Failure)?;
                self.global(Global::ProtocolRequirementsBaseDescriptor, protocol)
            }
            b'M' => {
                let assoc = self.pop_assoc_type_name().ok_or(Failure)?;
                self.global(Global::DefaultAssociatedTypeMetadataAccessor, assoc)
            }
            b'n' | b'N' => {
                let requirement = self.pop_protocol().ok_or(Failure)?;
                let subject = self.pop_assoc_conformance_subject().ok_or(Failure)?;
                let proto_ty = self.pop_type().ok_or(Failure)?;
                let code = if code == b'n' {
                    Global::AssociatedConformanceDescriptor
                } else {
                    Global::DefaultAssociatedConformanceAccessor
                };
                let mut node = self.global_builder(code, GlobalOperand::None)?;
                self.context.push(&mut node, proto_ty);
                self.context.push(&mut node, subject);
                self.context.push(&mut node, requirement);
                Ok(self.context.build(node))
            }
            b'b' => {
                let requirement = self.pop_protocol().ok_or(Failure)?;
                let proto_ty = self.pop_type().ok_or(Failure)?;
                let mut node =
                    self.global_builder(Global::BaseConformanceDescriptor, GlobalOperand::None)?;
                self.context.push(&mut node, proto_ty);
                self.context.push(&mut node, requirement);
                Ok(self.context.build(node))
            }
            b'J' => self.auto_diff_thunk(),
            b'K' | b'k' => self.keypath_thunk(code),
            _ => Err(Failure),
        }
    }

    /// Move every operand left on the stack into `builder`, preserving order.
    fn drain_stack_into(&mut self, builder: &mut Builder) {
        let operands = self.pop_while(|_| true);
        self.context.push_list(builder, operands);
    }

    /// `AutoDiffFunctionKind` (`f`, `r`, `d`, `p`).
    fn auto_diff_kind(&mut self) -> PResult {
        let code = AutoDiffCode::from_byte(self.next_byte().ok_or(Failure)?).ok_or(Failure)?;
        if !matches!(
            code,
            AutoDiffCode::Forward
                | AutoDiffCode::Reverse
                | AutoDiffCode::Differential
                | AutoDiffCode::Pullback
        ) {
            return Err(Failure);
        }
        let builder = self
            .context
            .builder_autodiff(Kind::AutoDiffFunctionKind, code);
        self.finish_builder(builder)
    }

    fn index_subset(&mut self) -> PResult {
        let mut text = [0_u8; 64];
        let mut len = 0_usize;
        while let Some(byte) = self.peek() {
            if byte != b'S' && byte != b'U' {
                break;
            }
            if len >= text.len() {
                return Err(Failure);
            }
            text[len] = byte;
            len += 1;
            self.advance(1)?;
        }
        if len == 0 {
            return Err(Failure);
        }
        // `S`/`U` bytes only: the conversion cannot fail.
        let text = core::str::from_utf8(&text[..len]).map_err(|_| Failure)?;
        self.alloc_text(Kind::IndexSubset, text)
    }

    fn keypath_thunk(&mut self, code: u8) -> PResult {
        let mut flavor = 0_u8;
        if self.next_if(b'm') {
            if self.next_if(b'u') {
                flavor = 1;
            } else if self.next_if(b'M') && self.next_if(b'A') {
                flavor = 2;
            } else {
                return Err(Failure);
            }
        }
        let serialized = self.next_if(b'q');
        let types = self.pop_types();
        let mut first = self.pop_any().ok_or(Failure)?;
        let signature = if self.context.kind(first) == Kind::DependentGenericSignature {
            let decl = self.pop_any().ok_or(Failure)?;
            let signature = first;
            first = decl;
            Some(signature)
        } else {
            None
        };
        // The reference printer prefers the method flavours over the setter
        // bit, so a `k`-prefixed `mu`/`mMA` thunk prints as a method.
        let kind = match flavor {
            1 => KeyPathKind::UnappliedMethod,
            2 => KeyPathKind::AppliedMethod,
            _ if code == b'k' => KeyPathKind::Setter,
            _ => KeyPathKind::Getter,
        };
        let builder = self.context.builder_keypath(kind);
        let mut node = self.check_budget(builder)?;
        self.context.push(&mut node, first);
        self.context.push_opt(&mut node, signature);
        self.context.push_list(&mut node, types);
        if serialized {
            let marker = self.alloc(Kind::IsSerialized)?;
            self.context.push(&mut node, marker);
        }
        Ok(self.context.build(node))
    }

    fn auto_diff_thunk(&mut self) -> PResult {
        match self.peek() {
            Some(b'S') => {
                self.advance(1)?;
                let mut node = self.builder(Kind::AutoDiffSubsetParametersThunk)?;
                if self.context.stack().is_empty() {
                    // The printer requires at least one operand before the
                    // function kind; an empty prefix is not printable.
                    return Err(Failure);
                }
                self.drain_stack_into(&mut node);
                let kind = self.auto_diff_kind()?;
                self.context.push(&mut node, kind);
                let params = self.index_subset()?;
                self.context.push(&mut node, params);
                if !self.next_if(b'p') {
                    return Err(Failure);
                }
                let results = self.index_subset()?;
                self.context.push(&mut node, results);
                if !self.next_if(b'r') {
                    return Err(Failure);
                }
                let to_params = self.index_subset()?;
                self.context.push(&mut node, to_params);
                if !self.next_if(b'P') {
                    return Err(Failure);
                }
                Ok(self.context.build(node))
            }
            Some(b'O') => {
                self.advance(1)?;
                let mut node = self.builder(Kind::AutoDiffSelfReorderingReabstractionThunk)?;
                let signature = self.pop_kind(Kind::DependentGenericSignature);
                let first = self.pop_type().ok_or(Failure)?;
                let second = self.pop_type().ok_or(Failure)?;
                self.context.push(&mut node, second);
                self.context.push(&mut node, first);
                self.context.push_opt(&mut node, signature);
                let kind = self.auto_diff_kind()?;
                self.context.push(&mut node, kind);
                Ok(self.context.build(node))
            }
            _ => {
                let vtable = self.next_if(b'V');
                let kind = if vtable {
                    Kind::AutoDiffDerivativeVTableThunk
                } else {
                    Kind::AutoDiffFunction
                };
                let mut node = self.builder(kind)?;
                self.drain_stack_into(&mut node);
                let code = self.auto_diff_kind()?;
                self.context.push(&mut node, code);
                let params = self.index_subset()?;
                self.context.push(&mut node, params);
                if !self.next_if(b'p') {
                    return Err(Failure);
                }
                let results = self.index_subset()?;
                self.context.push(&mut node, results);
                if !self.next_if(b'r') {
                    return Err(Failure);
                }
                Ok(self.context.build(node))
            }
        }
    }

    fn differentiability_witness(&mut self) -> PResult {
        let mut node = self.builder(Kind::DifferentiabilityWitness)?;
        let signature = self.pop_kind(Kind::DependentGenericSignature);
        self.drain_stack_into(&mut node);
        let kind = self.next_byte().ok_or(Failure)?;
        // The printer reads the raw `DIFFERENTIABILITY-KIND` byte back.
        let raw_kind = match kind {
            b'f' | b'r' | b'd' | b'l' => kind,
            _ => return Err(Failure),
        };
        let kind_node = self.alloc_value(Kind::Number, u32::from(raw_kind))?;
        self.context.push(&mut node, kind_node);
        let params = self.index_subset()?;
        self.context.push(&mut node, params);
        if !self.next_if(b'p') {
            return Err(Failure);
        }
        let results = self.index_subset()?;
        self.context.push(&mut node, results);
        if !self.next_if(b'r') {
            return Err(Failure);
        }
        self.context.push_opt(&mut node, signature);
        Ok(self.context.build(node))
    }

    fn function_specialization(&mut self) -> PResult {
        let _serialized = self.next_if(b'q');
        let _async_removed = self.next_if(b'a');
        let representation_changed = self.next_if(b'r');
        let pass = self.next_byte().ok_or(Failure)?;
        if !pass.is_ascii_digit() {
            return Err(Failure);
        }
        let builder = self
            .context
            .builder_function_signature_specialization(representation_changed);
        let mut spec = self.check_budget(builder)?;
        if representation_changed {
            return Ok(self.context.build(spec));
        }
        // Parameters that this production adds; it does not nest.
        self.context.scratch().params.clear();
        while self.peek().is_some_and(|b| b != b'_') {
            self.func_spec_param(false)?;
        }
        if !self.next_if(b'_') {
            return Err(Failure);
        }
        if !self.next_if(b'n') {
            self.func_spec_param(true)?;
        }
        // Attach payloads from the operand stack in reverse parameter order,
        // then store the parameters in source order.
        let mut attached = List::new();
        while let Some(param) = self.context.scratch().params.pop() {
            let param = self.func_spec_attach(param)?;
            self.context.prepend(&mut attached, param);
        }
        self.context.push_list(&mut spec, attached);
        Ok(self.context.build(spec))
    }

    fn func_spec_param(&mut self, is_return: bool) -> PResult<()> {
        let mut param = List::new();
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'n' => {}
            b'c' | b'E' => self.func_spec_kind(&mut param, if code == b'c' { 5 } else { 12 })?,
            b'a' => self.func_spec_kind(&mut param, 13)?,
            b'C' => {
                let index = self.natural().ok_or(Failure)?;
                self.func_spec_kind(&mut param, 11)?;
                let payload = self.alloc_value(Kind::FuncSpecNumber, index)?;
                self.context.prepend(&mut param, payload);
            }
            b'p' => self.func_spec_propagation(&mut param)?,
            b'e' | b'd' | b'g' | b'o' => {
                let mut value = 0_u32;
                if code == b'e' {
                    value |= 1 << 10;
                }
                if matches!(code, b'd' | b'e') {
                    value |= 1 << 6;
                }
                if matches!(code, b'g' | b'd' | b'e') {
                    value |= 1 << 7;
                }
                if matches!(code, b'o' | b'd' | b'e') {
                    value |= 1 << 9;
                }
                if self.next_if(b'X') {
                    value |= 1 << 8;
                }
                self.func_spec_kind(&mut param, value)?;
            }
            b'x' => self.func_spec_kind(&mut param, 1 << 8)?,
            b'i' => self.func_spec_kind(&mut param, 6)?,
            b's' => self.func_spec_kind(&mut param, 7)?,
            b'r' => self.func_spec_kind(&mut param, 8)?,
            _ => return Err(Failure),
        }
        self.context.scratch().params.push(Param {
            is_return,
            reversed: param,
        });
        Ok(())
    }

    fn func_spec_kind(&mut self, param: &mut List, code: u32) -> PResult<()> {
        let node = self.alloc_value(Kind::FuncSpecKind, code)?;
        self.context.prepend(param, node);
        Ok(())
    }

    fn func_spec_propagation(&mut self, param: &mut List) -> PResult<()> {
        loop {
            let checkpoint = self.input.checkpoint();
            let Some(byte) = self.next_byte() else { break };
            match byte {
                b'S' => self.func_spec_kind(param, 10)?,
                b'f' => self.func_spec_kind(param, 0)?,
                b'g' => self.func_spec_kind(param, 1)?,
                b'i' | b'd' => {
                    self.func_spec_kind(param, if byte == b'i' { 2 } else { 3 })?;
                    let start = self.input.pos();
                    while self.peek().is_some_and(|b| b.is_ascii_digit()) {
                        self.advance(1)?;
                    }
                    let end = self.input.pos();
                    if end == start {
                        return Err(Failure);
                    }
                    // Decimal digits only: the conversion cannot fail.
                    let text =
                        core::str::from_utf8(self.input.bytes_between(start, end).ok_or(Failure)?)
                            .map_err(|_| Failure)?;
                    let node = self.alloc_text(Kind::Identifier, text)?;
                    self.context.prepend(param, node);
                }
                b's' => {
                    let encoding = self.next_byte().ok_or(Failure)?;
                    self.func_spec_kind(param, 4)?;
                    let text = match encoding {
                        b'b' => "u8",
                        b'w' => "u16",
                        b'c' => "objc",
                        _ => return Err(Failure),
                    };
                    let payload = self.alloc_text(Kind::Identifier, text)?;
                    self.context.prepend(param, payload);
                }
                b'k' => self.func_spec_kind(param, 9)?,
                _ => {
                    self.input.reset(checkpoint);
                    break;
                }
            }
        }
        Ok(())
    }

    /// Pop the payloads a parameter needs from the operand stack and insert
    /// them after their kind tags, in reference print order.
    fn func_spec_attach(&mut self, param: Param) -> PResult {
        let Param {
            is_return,
            mut reversed,
        } = param;
        let mut children = List::new();
        // What follows the next kind tag.
        let mut operands = List::new();
        while let Some(child) = self.context.pop_first(&mut reversed) {
            if self.context.kind(child) != Kind::FuncSpecKind {
                self.context.prepend(&mut operands, child);
                continue;
            }
            let raw = self.context.node(child).number_value();
            let payload = self.func_spec_payload(raw)?;
            let mut group = List::new();
            self.context.append(&mut group, child);
            self.context.join(&mut group, operands);
            self.context.join(&mut group, payload);
            self.context.join(&mut group, children);
            children = group;
            operands = List::new();
        }
        let builder = self.context.builder_function_spec(is_return);
        let mut node = self.check_budget(builder)?;
        self.context.push_list(&mut node, operands);
        self.context.push_list(&mut node, children);
        Ok(self.context.build(node))
    }

    /// Pop the payload of the parameter kind `raw`, in print order.
    fn func_spec_payload(&mut self, raw: u32) -> PResult<List> {
        let mut payload = List::new();
        match raw {
            5 | 12 => {
                payload = self.pop_types();
                self.prepend_kind(&mut payload, Kind::Identifier)?;
            }
            9 => {
                self.prepend_kind(&mut payload, Kind::Type)?;
                self.prepend_kind(&mut payload, Kind::Type)?;
                self.prepend_kind(&mut payload, Kind::Identifier)?;
            }
            10 => self.prepend_kind(&mut payload, Kind::Type)?,
            0 | 1 | 4 => self.prepend_kind(&mut payload, Kind::Identifier)?,
            13 => {
                for _ in 0..3 {
                    self.prepend_kind(&mut payload, Kind::Type)?;
                    self.prepend_kind(&mut payload, Kind::Identifier)?;
                }
            }
            _ => {}
        }
        Ok(payload)
    }

    /// Pop an operand of `kind` and add it at the start of `list`.
    fn prepend_kind(&mut self, list: &mut List, kind: Kind) -> PResult<()> {
        let node = self.pop_kind(kind).ok_or(Failure)?;
        self.context.prepend(list, node);
        Ok(())
    }

    fn attribute(&mut self, kind: AttributeKind) -> PResult {
        let builder = self.context.builder_attribute(kind);
        self.finish_builder(builder)
    }

    fn generic_specialization(&mut self, code: u8) -> PResult {
        let kind = specialization_kind(code).ok_or(Failure)?;
        let builder = self.context.builder_generic_specialization(kind, false);
        let mut node = self.check_budget(builder)?;
        self.generic_specialization_body(&mut node, kind)?;
        Ok(self.context.build(node))
    }

    fn generic_specialization_with_dropped_args(&mut self) -> PResult {
        let mut dropped = List::new();
        while self.next_if(b't') {
            let value = self.natural().map_or(0, |v| v.saturating_add(1));
            let argument = self.alloc_value(Kind::DroppedArgument, value)?;
            self.context.append(&mut dropped, argument);
        }
        let code = self.next_byte().ok_or(Failure)?;
        let kind = specialization_kind(code).ok_or(Failure)?;
        let builder = self.context.builder_generic_specialization(kind, false);
        let mut node = self.check_budget(builder)?;
        self.context.push_list(&mut node, dropped);
        self.generic_specialization_body(&mut node, kind)?;
        Ok(self.context.build(node))
    }

    /// Parse the spec attributes and generic arguments of a `T`-specialization.
    fn generic_specialization_body(
        &mut self,
        node: &mut Builder,
        kind: GenericSpecializationKind,
    ) -> PResult<()> {
        let _serialized = self.next_if(b'q');
        let _async_removed = self.next_if(b'a');
        if self.next_if(b'r') {
            node.set_data(NodeData::GenericSpecialization {
                kind,
                representation_changed: true,
            });
        }
        let pass = self.next_byte().ok_or(Failure)?;
        if !pass.is_ascii_digit() {
            return Err(Failure);
        }
        if self.pop_kind(Kind::EmptyList).is_none() {
            let mut types = self.pop_list(Self::pop_type).ok_or(Failure)?;
            while let Some(ty) = self.context.pop_first(&mut types) {
                let param = self.with_children(Kind::GenericSpecializationParam, &[ty])?;
                self.context.push(node, param);
            }
        }
        Ok(())
    }

    fn value_witness(&mut self) -> PResult {
        let inner = self.pop_any().ok_or(Failure)?;
        let _code = self.next_byte().ok_or(Failure)?;
        self.global(Global::ValueWitnessTable, inner)
    }

    fn special_type(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'l' => {
                let list = self.protocol_list()?;
                let node = self.node_with(Kind::ProtocolListWithAnyObject, &[list])?;
                self.wrap_type(node)
            }
            b'c' => {
                let class = self.pop_type().ok_or(Failure)?;
                let protocols = self.protocol_list()?;
                self.typed(Kind::ProtocolListWithClass, &[protocols, class])
            }
            b'D' => self.type_wrapper(Kind::DynamicSelf),
            b'b' => self.type_wrapper(Kind::SILBoxType),
            b'e' => self.typed(Kind::ErrorType, &[]),
            b'S' => match self.next_byte() {
                Some(b'q') => self.type_wrapper(Kind::SugaredOptional),
                Some(b'a') => self.type_wrapper(Kind::SugaredArray),
                Some(b'p') => self.type_wrapper(Kind::SugaredParen),
                Some(code @ (b'A' | b'D')) => {
                    let element = self.pop_type().ok_or(Failure)?;
                    let first = self.pop_type().ok_or(Failure)?;
                    let kind = if code == b'A' {
                        Kind::SugaredInlineArray
                    } else {
                        Kind::SugaredDictionary
                    };
                    self.typed(kind, &[first, element])
                }
                _ => Err(Failure),
            },
            b'Z' => {
                let types = self.pop_type_list()?;
                let name = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
                let parent = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::AnonymousContext, &[name, parent, types])
            }
            b'P' => {
                let mut list = self.builder(Kind::ConstrainedExistentialRequirementList)?;
                let requirements = self
                    .pop_list(|parser| parser.pop_if(is_requirement))
                    .ok_or(Failure)?;
                self.context.push_list(&mut list, requirements);
                let base = self.pop_type().ok_or(Failure)?;
                let list = self.context.build(list);
                let node = self.with_children(Kind::ConstrainedExistential, &[base, list])?;
                self.wrap_type(node)
            }
            b'x' | b'X' => self.sil_box_type(code == b'X'),
            b'o' => self.type_wrapper(Kind::Unowned),
            b'u' => self.type_wrapper(Kind::Unmanaged),
            b'w' => self.type_wrapper(Kind::Weak),
            b'M' => {
                let _repr = self.next_byte().ok_or(Failure)?;
                self.metatype_type()
            }
            b'm' => {
                let _repr = self.next_byte().ok_or(Failure)?;
                let ty = self.pop_type().ok_or(Failure)?;
                let node = self.typed(Kind::ExistentialMetatype, &[ty])?;
                Ok(node)
            }
            b'p' => {
                let ty = self.pop_type().ok_or(Failure)?;
                let node = self.typed(Kind::ExistentialMetatype, &[ty])?;
                Ok(node)
            }
            b'C' => self.function_type(Kind::CFunctionPointer),
            b'E' => self.function_type(Kind::NoEscapeFunctionType),
            b'K' => self.function_type(Kind::AutoClosureType),
            b'A' => self.function_type(Kind::EscapingAutoClosureType),
            b'B' => self.function_type(Kind::ObjCBlock),
            b'L' => self.function_type(Kind::EscapingObjCBlock),
            b'O' => {
                let once = self.next_if(b'o');
                self.function_type(if once {
                    Kind::CalledAtMostOnceFunctionType
                } else {
                    Kind::CalledOnceFunctionType
                })
            }
            b'f' => self.function_type(Kind::ThinFunctionType),
            // Not supported: `g`, `G` and `j`, shapes of existential types that only
            // runtime metadata names, and `zB` and `zC`, with a type of Clang.
            _ => Err(Failure),
        }
    }

    fn sil_box_type(&mut self, with_signature: bool) -> PResult {
        let signature = if with_signature {
            Some(
                self.pop_kind(Kind::DependentGenericSignature)
                    .ok_or(Failure)?,
            )
        } else {
            None
        };
        let generic_args = if with_signature {
            Some(self.pop_type_list()?)
        } else {
            None
        };
        let fields = self.pop_type_list()?;
        let mut layout = self.builder(Kind::SILBoxLayout)?;
        let mut index = 0;
        while let Some(mut ty) = self.context.child(fields, index) {
            index += 1;
            let mut mutable = false;
            if self.context.kind(ty) == Kind::Type
                && let Some(inner) = self.context.child(ty, 0)
                && self.context.kind(inner) == Kind::InOut
            {
                mutable = true;
                if let Some(value) = self.context.child(inner, 0) {
                    ty = self.wrap_type(value)?;
                }
            }
            let mut entry = self.builder(if mutable {
                Kind::SILBoxMutableField
            } else {
                Kind::SILBoxImmutableField
            })?;
            self.context.push(&mut entry, ty);
            let entry = self.context.build(entry);
            self.context.push(&mut layout, entry);
        }
        let mut node = self.builder(Kind::SILBoxTypeWithLayout)?;
        let layout = self.context.build(layout);
        self.context.push(&mut node, layout);
        self.context.push_opt(&mut node, signature);
        self.context.push_opt(&mut node, generic_args);
        let node = self.context.build(node);
        self.wrap_type(node)
    }

    fn pop_type_list(&mut self) -> PResult {
        let mut list = self.builder(Kind::TypeList)?;
        if self.pop_kind(Kind::EmptyList).is_some() {
            return Ok(self.context.build(list));
        }
        let types = self.pop_list(Self::pop_type).ok_or(Failure)?;
        self.context.push_list(&mut list, types);
        Ok(self.context.build(list))
    }

    fn archetype(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        match code {
            b'a' => {
                let name = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
                let base = self.pop_type_child().ok_or(Failure)?;
                let node = self.typed(Kind::DependentMemberType, &[base, name])?;
                self.context.add_sub(node);
                Ok(node)
            }
            b'y' => {
                let param = self.generic_param()?;
                let ty = self.assoc_type_simple(Some(param))?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'Y' => {
                let param = self.generic_param()?;
                let ty = self.assoc_type_compound(Some(param))?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'z' => {
                let param = self.builtin_generic_param(0, 0)?;
                let ty = self.assoc_type_simple(Some(param))?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'Z' => {
                let param = self.builtin_generic_param(0, 0)?;
                let ty = self.assoc_type_compound(Some(param))?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'X' => {
                let ty = self.assoc_type_compound(None)?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'P' => self.pack(Kind::Pack),
            b'S' => match self.next_byte() {
                Some(b'd') => self.pack(Kind::SILPackDirect),
                Some(b'i') => self.pack(Kind::SILPackIndirect),
                _ => Err(Failure),
            },
            b'p' => {
                let shape = self.pop_type().ok_or(Failure)?;
                let pattern = self.pop_type().ok_or(Failure)?;
                self.typed(Kind::PackExpansion, &[pattern, shape])
            }
            b'e' => {
                let pack = self.pop_type().ok_or(Failure)?;
                let level = self.index().ok_or(Failure)?;
                let level = self.alloc_value(Kind::Number, level)?;
                self.typed(Kind::PackElement, &[pack, level])
            }
            b'x' => {
                let ty = self.assoc_type_simple(None)?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            b'r' => {
                let node = self.alloc(Kind::OpaqueReturnType)?;
                self.wrap_type(node)
            }
            b'R' => {
                let ordinal = self.index().ok_or(Failure)?;
                let index = self.alloc_value(Kind::OpaqueReturnTypeIndex, ordinal)?;
                let node = self.with_children(Kind::OpaqueReturnType, &[index])?;
                self.wrap_type(node)
            }
            b'O' => {
                let context = self.pop_context_any().ok_or(Failure)?;
                self.with_children(Kind::OpaqueReturnTypeOf, &[context])
            }
            b'o' => {
                let index = self.index().ok_or(Failure)?;
                // Consume bound generic lists and retroactive conformances.
                loop {
                    while self.pop_type().is_some() {}
                    if self.pop_kind(Kind::EmptyList).is_some() {
                        break;
                    }
                    if self.pop_kind(Kind::FirstElementMarker).is_none() {
                        return Err(Failure);
                    }
                }
                while self.pop_kind(Kind::RetroactiveConformance).is_some() {}
                let name = self.pop_any().ok_or(Failure)?;
                let index = self.alloc_value(Kind::Number, index)?;
                let node = self.with_children(Kind::OpaqueType, &[name, index])?;
                let ty = self.wrap_type(node)?;
                self.context.add_sub(ty);
                Ok(ty)
            }
            _ => Err(Failure),
        }
    }

    /// The types of a pack.
    fn pack(&mut self, kind: Kind) -> PResult {
        let mut pack = self.builder(kind)?;
        if self.pop_kind(Kind::EmptyList).is_none() {
            let elements = self.pop_list(Self::pop_type).ok_or(Failure)?;
            self.context.push_list(&mut pack, elements);
        }
        let node = self.context.build(pack);
        self.wrap_type(node)
    }

    fn assoc_type_simple(&mut self, base: Option<NodeId>) -> PResult {
        let name = self.pop_assoc_type_name().ok_or(Failure)?;
        let base = if let Some(base) = base {
            base
        } else {
            self.typed(Kind::DependentGenericParamType, &[])?
        };
        let node = self.typed(Kind::DependentMemberType, &[base, name])?;
        Ok(node)
    }

    fn assoc_type_compound(&mut self, base: Option<NodeId>) -> PResult {
        let mut names = self.pop_list(Self::pop_assoc_type_name).ok_or(Failure)?;
        let mut ty = if let Some(base) = base {
            base
        } else {
            self.pop_type().ok_or(Failure)?
        };
        while let Some(name) = self.context.pop_first(&mut names) {
            ty = self.typed(Kind::DependentMemberType, &[ty, name])?;
        }
        Ok(ty)
    }

    fn type_annotation(&mut self) -> PResult {
        let code = self.next_byte().ok_or(Failure)?;
        let node = match code {
            b'a' => self.alloc(Kind::AsyncAnnotation)?,
            b'A' => self.alloc(Kind::IsolatedAnyFunctionType)?,
            b'b' => self.alloc(Kind::ConcurrentFunctionType)?,
            b'c' => {
                let ty = self.pop_type().ok_or(Failure)?;
                self.with_children(Kind::GlobalActorFunctionType, &[ty])?
            }
            b'C' => self.alloc(Kind::NonIsolatedCallerFunctionType)?,
            b'i' => {
                let ty = self.pop_type_child().ok_or(Failure)?;
                self.typed(Kind::Isolated, &[ty])?
            }
            b'j' => {
                let code =
                    AutoDiffCode::from_byte(self.next_byte().ok_or(Failure)?).ok_or(Failure)?;
                // A function type only carries the `f`/`r`/`d`/`l` forms.
                if !matches!(
                    code,
                    AutoDiffCode::Forward
                        | AutoDiffCode::Reverse
                        | AutoDiffCode::Differential
                        | AutoDiffCode::Linear
                ) {
                    return Err(Failure);
                }
                let builder = self
                    .context
                    .builder_autodiff(Kind::DifferentiableFunctionType, code);
                self.finish_builder(builder)?
            }
            b'k' => {
                let ty = self.pop_type_child().ok_or(Failure)?;
                self.typed(Kind::NoDerivative, &[ty])?
            }
            b'K' => {
                let ty = self.pop_type().ok_or(Failure)?;
                self.with_children(Kind::TypedThrowsAnnotation, &[ty])?
            }
            b't' => {
                let ty = self.pop_type_child().ok_or(Failure)?;
                self.typed(Kind::CompileTimeLiteral, &[ty])?
            }
            b'g' => {
                let ty = self.pop_type_child().ok_or(Failure)?;
                self.typed(Kind::ConstValue, &[ty])?
            }
            b'T' => self.alloc(Kind::SendingResultFunctionType)?,
            b'u' => {
                let ty = self.pop_type_child().ok_or(Failure)?;
                self.typed(Kind::Sending, &[ty])?
            }
            _ => return Err(Failure),
        };
        Ok(node)
    }

    fn operator_identifier(&mut self) -> PResult {
        const TABLE: &[u8; 26] = b"& @/= >    <*!|+?%-~   ^ .";
        let ident = self.pop_kind(Kind::Identifier).ok_or(Failure)?;
        let mut text = [0_u8; 64];
        let source = self.context.node(ident).text().unwrap_or("");
        if source.len() > text.len() {
            return Err(Failure);
        }
        for (index, byte) in source.bytes().enumerate() {
            if !byte.is_ascii_lowercase() {
                return Err(Failure);
            }
            let mapped = TABLE[usize::from(byte - b'a')];
            if mapped == b' ' {
                return Err(Failure);
            }
            text[index] = mapped;
        }
        let len = source.len();
        // Lowercase ASCII mapped through an ASCII table: the conversion cannot
        // fail.
        let text = core::str::from_utf8(&text[..len]).map_err(|_| Failure)?;
        let kind = match self.next_byte().ok_or(Failure)? {
            b'i' => Kind::InfixOperator,
            b'p' => Kind::PrefixOperator,
            b'P' => Kind::PostfixOperator,
            _ => return Err(Failure),
        };
        self.alloc_text(kind, text)
    }

    fn integer_type(&mut self) -> PResult {
        if self.next_if(b'n') {
            let value = self.index().ok_or(Failure)?;
            let node = self.alloc_value(Kind::NegativeInteger, value)?;
            return self.wrap_type(node);
        }
        let value = self.index().ok_or(Failure)?;
        let node = self.alloc_value(Kind::Integer, value)?;
        self.wrap_type(node)
    }
}

/// True for a requirement of a generic signature.
const fn is_requirement(kind: Kind) -> bool {
    matches!(
        kind,
        Kind::DependentGenericParamPackMarker
            | Kind::DependentGenericParamValueMarker
            | Kind::DependentGenericSameShapeRequirement
            | Kind::DependentGenericConformanceRequirement
            | Kind::DependentGenericSameTypeRequirement
            | Kind::DependentGenericBaseClassRequirement
            | Kind::DependentGenericLayoutRequirement
            | Kind::DependentGenericInverseConformanceRequirement
    )
}

/// Map a `T`-operator specialization code to its typed kind.
///
/// `t` (dropped arguments) is a prefix handled by its own entry point and
/// `p`/`P` (partial specializations) are not implemented.
const fn specialization_kind(code: u8) -> Option<GenericSpecializationKind> {
    Some(match code {
        b'g' => GenericSpecializationKind::Generic,
        b'G' => GenericSpecializationKind::NotReabstracted,
        b'B' => GenericSpecializationKind::ResilienceDomain,
        b's' => GenericSpecializationKind::Prespecialized,
        b'i' => GenericSpecializationKind::Inlined,
        _ => return None,
    })
}

fn punycode_digit(byte: u8) -> Option<u32> {
    match byte {
        b'a'..=b'z' => Some(u32::from(byte - b'a')),
        b'A'..=b'J' => Some(u32::from(byte - b'A') + 26),
        _ => None,
    }
}

fn punycode_adapt(delta: i64, points: i64, first: bool) -> i32 {
    let mut delta = if first { delta / 700 } else { delta / 2 };
    delta += delta / points;
    let mut k = 0_i64;
    while delta > ((36 - 1) * 26) / 2 {
        delta /= 36 - 1;
        k += 36;
    }
    let value = k + ((36 - 1 + 1) * delta) / (delta + 38);
    i32::try_from(value).unwrap_or(0)
}

pub fn punycode_decode(input: &[u8], out: &mut [u8]) -> Option<usize> {
    let mut points = [0_u32; 128];
    let mut count = 0_usize;
    let (basic, encoded) = input.iter().rposition(|&byte| byte == b'_').map_or_else(
        || (&[][..], input),
        |index| (&input[..index], &input[index + 1..]),
    );
    for &byte in basic {
        if byte > 0x7f || count >= points.len() {
            return None;
        }
        points[count] = u32::from(byte);
        count += 1;
    }
    let mut n = 128_u32;
    let mut i = 0_i64;
    let mut bias = 72_i32;
    let mut position = 0_usize;
    while position < encoded.len() {
        let old = i;
        let mut weight = 1_i64;
        let mut k = 36_i64;
        loop {
            let byte = *encoded.get(position)?;
            position += 1;
            let digit = i64::from(punycode_digit(byte)?);
            i = i.checked_add(digit.checked_mul(weight)?)?;
            let bias64 = i64::from(bias);
            let t = if k <= bias64 {
                1
            } else if k >= bias64 + 26 {
                26
            } else {
                k - bias64
            };
            if digit < t {
                break;
            }
            weight = weight.checked_mul(36 - t)?;
            k += 36;
        }
        let points_now = i64::try_from(count).ok()?.checked_add(1)?;
        bias = punycode_adapt(i - old, points_now, old == 0);
        let quotient = u32::try_from(i / points_now).ok()?;
        n = n.checked_add(quotient)?;
        i %= points_now;
        if n < 0x80 || count >= points.len() {
            return None;
        }
        let at = usize::try_from(i).ok()?;
        if at > count {
            return None;
        }
        points.copy_within(at..count, at + 1);
        points[at] = n;
        count += 1;
        i += 1;
    }
    let mut len = 0_usize;
    for point in &points[..count] {
        let mut point = *point;
        if (0xD800..0xD880).contains(&point) {
            point -= 0xD800;
        }
        let ch = char::from_u32(point)?;
        let mut buf = [0_u8; 4];
        let text = ch.encode_utf8(&mut buf);
        let end = len.checked_add(text.len())?;
        if end > out.len() {
            return None;
        }
        out[len..end].copy_from_slice(text.as_bytes());
        len = end;
    }
    Some(len)
}

/// Builtin type names (`B` + kind) that carry no extra payload.
const fn builtin_name(code: u8) -> Option<&'static str> {
    match code {
        b'b' => Some("Builtin.BridgeObject"),
        b'B' => Some("Builtin.UnsafeValueBuffer"),
        b'c' => Some("Builtin.RawUnsafeContinuation"),
        b'D' => Some("Builtin.DefaultActorStorage"),
        b'd' => Some("Builtin.NonDefaultDistributedActorStorage"),
        b'I' => Some("Builtin.IntLiteral"),
        b'j' => Some("Builtin.Job"),
        b'P' => Some("Builtin.PackIndex"),
        b'O' => Some("Builtin.UnknownObject"),
        b'o' => Some("Builtin.NativeObject"),
        b'p' => Some("Builtin.RawPointer"),
        b't' => Some("Builtin.SILToken"),
        b'w' => Some("Builtin.Word"),
        b'A' => Some("Builtin.ImplicitActor"),
        b'e' => Some("Builtin.Executor"),
        _ => None,
    }
}

/// Standard substitution table: `S` + kind → Swift type.
const fn standard_type_name(code: u8, second: bool) -> Option<(Kind, &'static str)> {
    use Kind as K;
    if second {
        return match code {
            b'A' => Some((K::Protocol, "Actor")),
            b'C' => Some((K::Structure, "CheckedContinuation")),
            b'c' => Some((K::Structure, "UnsafeContinuation")),
            b'E' => Some((K::Structure, "CancellationError")),
            b'e' => Some((K::Protocol, "UnownedSerialExecutor")),
            b'F' => Some((K::Protocol, "Executor")),
            b'f' => Some((K::Protocol, "SerialExecutor")),
            b'G' => Some((K::Structure, "TaskGroup")),
            b'h' => Some((K::Protocol, "TaskExecutor")),
            b'g' => Some((K::Structure, "ThrowingTaskGroup")),
            b'I' => Some((K::Protocol, "AsyncIteratorProtocol")),
            b'i' => Some((K::Protocol, "AsyncSequence")),
            b'J' => Some((K::Structure, "UnownedJob")),
            b'M' => Some((K::Class, "MainActor")),
            b'P' => Some((K::Structure, "TaskPriority")),
            b'S' => Some((K::Structure, "AsyncStream")),
            b's' => Some((K::Structure, "AsyncThrowingStream")),
            b'T' => Some((K::Structure, "Task")),
            b't' => Some((K::Structure, "UnsafeCurrentTask")),
            _ => None,
        };
    }
    match code {
        b'A' => Some((K::Structure, "AutoreleasingUnsafeMutablePointer")),
        b'a' => Some((K::Structure, "Array")),
        b'B' => Some((K::Protocol, "BinaryFloatingPoint")),
        b'b' => Some((K::Structure, "Bool")),
        b'D' => Some((K::Structure, "Dictionary")),
        b'd' => Some((K::Structure, "Double")),
        b'E' => Some((K::Protocol, "Encodable")),
        b'e' => Some((K::Protocol, "Decodable")),
        b'F' => Some((K::Protocol, "FloatingPoint")),
        b'f' => Some((K::Structure, "Float")),
        b'G' => Some((K::Protocol, "RandomNumberGenerator")),
        b'H' => Some((K::Protocol, "Hashable")),
        b'h' => Some((K::Structure, "Set")),
        b'I' => Some((K::Structure, "DefaultIndices")),
        b'i' => Some((K::Structure, "Int")),
        b'J' => Some((K::Structure, "Character")),
        b'j' => Some((K::Protocol, "Numeric")),
        b'K' => Some((K::Protocol, "BidirectionalCollection")),
        b'k' => Some((K::Protocol, "RandomAccessCollection")),
        b'L' => Some((K::Protocol, "Comparable")),
        b'l' => Some((K::Protocol, "Collection")),
        b'M' => Some((K::Protocol, "MutableCollection")),
        b'm' => Some((K::Protocol, "RangeReplaceableCollection")),
        b'N' => Some((K::Structure, "ClosedRange")),
        b'n' => Some((K::Structure, "Range")),
        b'O' => Some((K::Structure, "ObjectIdentifier")),
        b'P' => Some((K::Structure, "UnsafePointer")),
        b'p' => Some((K::Structure, "UnsafeMutablePointer")),
        b'Q' => Some((K::Protocol, "Equatable")),
        b'q' => Some((K::Structure, "Optional")),
        b'R' => Some((K::Structure, "UnsafeBufferPointer")),
        b'r' => Some((K::Structure, "UnsafeMutableBufferPointer")),
        b'S' => Some((K::Structure, "String")),
        b's' => Some((K::Structure, "Substring")),
        b'T' => Some((K::Protocol, "Sequence")),
        b't' => Some((K::Protocol, "IteratorProtocol")),
        b'U' => Some((K::Protocol, "UnsignedInteger")),
        b'u' => Some((K::Structure, "UInt")),
        b'V' => Some((K::Structure, "UnsafeRawPointer")),
        b'v' => Some((K::Structure, "UnsafeMutableRawPointer")),
        b'W' => Some((K::Structure, "UnsafeRawBufferPointer")),
        b'w' => Some((K::Structure, "UnsafeMutableRawBufferPointer")),
        b'X' => Some((K::Protocol, "RangeExpression")),
        b'x' => Some((K::Protocol, "Strideable")),
        b'Y' => Some((K::Protocol, "RawRepresentable")),
        b'y' => Some((K::Protocol, "StringProtocol")),
        b'Z' => Some((K::Protocol, "SignedInteger")),
        b'z' => Some((K::Protocol, "BinaryInteger")),
        _ => None,
    }
}

#[cfg(test)]
mod tests;
