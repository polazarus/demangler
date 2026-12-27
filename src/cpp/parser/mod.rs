//! Itanium C++ grammar parser.
//!
//! The parser stores nodes in a [`Graph`]. Substitution entries are node IDs, so
//! a back-reference shares the referenced node instead of copying it.

use core::fmt;

use crate::parse::{Cursor, State};

use super::graph::{ChildIds, Graph, List, Pool, Text};
use super::node::{Kind, NodeRef};
use super::{
    Ast, BudgetKind, Dialect, MIN_WORK, ParseError, ParseErrorKind, ParseLimits, WORK_PER_BYTE,
    decode,
};
use crate::arena::NodeId;

/// Maximum nesting depth for recursive productions.
///
/// This is the compiled-in depth budget; a [`crate::Budget`] may lower it but
/// not raise it, because the fixed print envelope bounds the nesting a
/// retained tree may have.
pub const MAX_DEPTH: u32 = 256;
/// Maximum nodes one parse may allocate.
///
/// This is the compiled-in node budget; a [`crate::Budget`] may lower or raise
/// it up to the scheme's hard ceiling.
pub const MAX_NODES: u32 = 1 << 14;

/// Recursive-descent parser over one mangled symbol.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent grammar context flags of the Itanium parser"
)]
pub struct Parser<'a, 's> {
    input: Cursor<'a, 's>,
    bytes: &'a [u8],
    graph: Graph<'a>,
    limits: ParseLimits,
    depth: u32,
    nodes: u32,
    work: usize,
    work_limit: usize,
    /// Depth of the enclosing `Z <encoding> E` forms.
    ///
    /// A nested encoding ends at the closing `E` instead of at the end of the
    /// symbol, so its bare-function-type stops there.
    nested_encoding: u32,
    /// False while parsing a conversion operator's target type.
    ///
    /// A conversion operator's `<template-args>` belong to the name, not to a
    /// trailing template-parameter type, so `T_ I...E` must stop after `T_`.
    try_parse_template_args: bool,
    /// True while parsing the constraint name of a `Tk` declaration.
    ///
    /// Enclosing template parameter levels are not tracked well enough to
    /// substitute references there, so they print their encoded numbering.
    incomplete_template_params: bool,
    /// True when the name just parsed carries the `H` marker.
    ///
    /// An `N H ... E` name declares an explicit object parameter, so the
    /// encoding's first parameter prints as `this <type>`. The flag is set by
    /// the outermost nested name of an encoding and read immediately after the
    /// encoding parses its name.
    explicit_object: bool,
    /// True when the symbol carries LLVM's allocation-token decoration.
    ///
    /// The decoration is a prefix, so it is not part of the encoding the parser
    /// reads; the flag makes the finished encoding report it.
    alloc_token: bool,
    /// True when the symbol follows GCC where GCC and the ABI differ.
    ///
    /// GCC writes the scope of an `sr` expression and the base of an inheriting
    /// constructor as a type, which counts for the substitutions; the ABI and Clang
    /// write a name, which does not.
    gcc_types: bool,
    /// True once the parser took the ABI's reading of text that GCC also writes.
    may_be_gcc: bool,
    has_template_param: bool,
}

impl<'a, 's> Parser<'a, 's> {
    /// Create a parser positioned after the mangling prefix.
    pub(crate) fn new(
        bytes: &'a [u8],
        prefix: usize,
        state: &'s mut State,
        limits: ParseLimits,
        pool: Option<&Pool>,
    ) -> Result<Self, ParseError> {
        if bytes.len() > limits.input() {
            return Err(ParseError::budget(BudgetKind::Input));
        }
        // The allowance is derived from the symbol length and capped by the
        // resolved work budget, so raising the input budget alone does not
        // raise the work allowance.
        let work_limit = bytes
            .len()
            .saturating_mul(WORK_PER_BYTE)
            .saturating_add(MIN_WORK)
            .min(limits.work());
        let mut input = Cursor::new(bytes, 0, state)?;
        let _ = input.advance(prefix)?;
        Ok(Self {
            input,
            bytes,
            graph: Graph::new(bytes, pool),
            limits,
            depth: 0,
            nodes: 0,
            work: 0,
            work_limit,
            nested_encoding: 0,
            try_parse_template_args: true,
            incomplete_template_params: false,
            explicit_object: false,
            alloc_token: false,
            gcc_types: false,
            may_be_gcc: false,
            has_template_param: false,
        })
    }

    /// Create a parser for a symbol that carries LLVM's allocation-token
    /// decoration.
    pub(crate) fn new_alloc_token(
        bytes: &'a [u8],
        prefix: usize,
        state: &'s mut State,
        limits: ParseLimits,
        pool: Option<&Pool>,
    ) -> Result<Self, ParseError> {
        let mut parser = Self::new(bytes, prefix, state, limits, pool)?;
        parser.alloc_token = true;
        Ok(parser)
    }

    /// Parse the encoding and require the whole symbol to be consumed.
    ///
    /// Two extensions wrap the encoding: `___Z <encoding> _block_invoke`
    /// (with optional digits) names a block's invocation function, and a
    /// trailing `.suffix` is not part of the mangling at all.
    ///
    /// A symbol that GCC and the ABI write differently gets a second reading, GCC's,
    /// when the ABI's fails. Both use the same work and node budgets.
    pub(crate) fn parse(mut self) -> Result<Ast<'a>, ParseError> {
        let start = self.input.checkpoint();
        let mut root = self.parse_symbol();
        if self.may_be_gcc
            && !self.gcc_types
            && root
                .as_ref()
                .is_err_and(|error| error.budget_kind().is_none())
        {
            self.input.reset(start);
            self.graph.backrefs().clear();
            self.depth = 0;
            self.nested_encoding = 0;
            self.try_parse_template_args = true;
            self.incomplete_template_params = false;
            self.explicit_object = false;
            self.gcc_types = true;
            root = self.parse_symbol();
        }
        let ast = Ast::from_graph(Dialect::Itanium, self.graph, root?);
        Ok(ast.with_template_param(self.has_template_param))
    }

    fn parse_symbol(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        // Only the three- and four-underscore prefixes introduce a block
        // invocation.
        let block_prefix = self.input.pos() >= 4;
        let mut encoding = self.parse_encoding()?;
        if block_prefix && self.starts_with(b"_block_invoke") {
            self.bump("_block_invoke".len())?;
            self.tick()?;
            let require_number = self.eat(b'_');
            let mut has_number = false;
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.bump(1)?;
                self.tick()?;
                has_number = true;
            }
            if require_number && !has_number {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            // A `.suffix` on a block invocation is not part of the name.
            while self.peek().is_some() {
                self.bump(1)?;
                self.tick()?;
            }
            encoding = self.make(Kind::BlockInvoke, None, start, [encoding])?;
        } else if self.peek() == Some(b'.') {
            let suffix_start = self.input.pos();
            while self.peek().is_some() {
                self.bump(1)?;
                self.tick()?;
            }
            let text = self.consumed(suffix_start, self.input.pos());
            encoding = self.make(Kind::DotSuffix, Some(Text::Bytes(text)), start, [encoding])?;
        }
        if self.input.pos() != self.bytes.len() {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        if self.alloc_token {
            encoding = self.make(
                Kind::AllocToken,
                Some(Text::Plain(".alloc_token")),
                start,
                [encoding],
            )?;
        }
        self.make(Kind::Encoding, None, start, [encoding])
    }

    const fn error(&self, kind: ParseErrorKind) -> ParseError {
        ParseError::at(kind, self.input.pos())
    }

    /// Borrow input bytes the cursor has already consumed.
    ///
    /// Both ends come from cursor positions, so the range is always in bounds;
    /// an out-of-range request yields an empty slice rather than a panic.
    fn consumed(&self, start: usize, end: usize) -> &'a [u8] {
        self.bytes.get(start..end).unwrap_or_default()
    }

    fn peek(&self) -> Option<u8> {
        self.input.peek()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.input.peek_at(offset)
    }

    fn starts_with(&self, tag: &[u8]) -> bool {
        self.input.starts_with(tag)
    }

    /// Advance past `count` bytes, preserving the parser's own work budget.
    fn bump(&mut self, count: usize) -> Result<(), ParseError> {
        self.input
            .advance(count)
            .map(|_| ())
            .map_err(ParseError::from)
    }

    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            let _ = self.input.advance(1);
            true
        } else {
            false
        }
    }

    fn expect(&mut self, byte: u8) -> Result<(), ParseError> {
        if self.eat(byte) {
            Ok(())
        } else if self.peek().is_none() {
            Err(self.error(ParseErrorKind::UnexpectedEnd))
        } else {
            Err(self.error(ParseErrorKind::Invalid))
        }
    }

    const fn tick(&mut self) -> Result<(), ParseError> {
        self.work += 1;
        if self.work > self.work_limit {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Work)));
        }
        Ok(())
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.tick()?;
        if self.depth >= self.limits.depth() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ParseDepth)));
        }
        self.depth += 1;
        Ok(())
    }

    const fn leave(&mut self) {
        self.depth -= 1;
    }

    fn make(
        &mut self,
        kind: Kind,
        text: Option<Text<'_>>,
        start: usize,
        children: impl ChildIds,
    ) -> Result<NodeId, ParseError> {
        if kind == Kind::TemplateParam {
            self.has_template_param = true;
        }
        self.nodes = self
            .nodes
            .checked_add(1)
            .ok_or_else(|| self.error(ParseErrorKind::Budget(BudgetKind::Nodes)))?;
        if self.nodes > self.limits.nodes() {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Nodes)));
        }
        let end = self.input.pos();
        let span = if start <= end && end <= self.bytes.len() {
            u32::try_from(start)
                .ok()
                .zip(u32::try_from(end).ok())
                .map(|(start, end)| start..end)
        } else {
            None
        };
        Ok(self.graph.push(kind, text, span, children, false))
    }

    fn span_start(&self, node: NodeId) -> Option<usize> {
        self.graph
            .node(node)
            .span()
            .map(|range| range.start as usize)
    }

    fn push_sub(&mut self, node: NodeId) {
        self.graph.backrefs().push(node);
    }

    // -- encodings ---------------------------------------------------------

    fn parse_encoding(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_encoding_inner();
        self.leave();
        result
    }

    fn parse_encoding_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        let start = self.input.pos();
        if matches!(self.peek(), Some(b'T' | b'G')) {
            return self.parse_special_name(start);
        }
        let name = self.parse_name()?;
        let explicit_object = core::mem::replace(&mut self.explicit_object, false);
        if self.at_encoding_end() {
            return self.make(Kind::Data, None, start, [name]);
        }
        let attributes = self.parse_function_attributes()?;
        let return_type = if name_ends_with_template(self.graph.node(name))
            && !name_ends_with_ctor(self.graph.node(name))
            && !name_ends_with_conversion_operator(self.graph.node(name))
        {
            Some(self.parse_type()?)
        } else {
            None
        };
        let parameters = self.parse_bare_function_type(explicit_object)?;
        let mut children = List::new();
        self.graph.append(&mut children, name);
        if let Some(return_type) = return_type {
            self.graph.append(&mut children, return_type);
        }
        self.graph.append(&mut children, parameters);
        if let Some(item) = attributes {
            self.graph.append(&mut children, item);
        }
        if let Some(clause) = self.parse_requires_clause()? {
            self.graph.append(&mut children, clause);
        }
        self.make(Kind::Function, None, start, children)
    }

    /// Parse an optional `Q <expression>` requires-clause.
    ///
    /// The clause is attached to a function encoding, to a lambda signature and
    /// to a template argument list. Enclosing template parameter levels are not
    /// tracked inside a constraint, so parameter references there print their
    /// encoded numbering, matching the reference demangler.
    fn parse_requires_clause(&mut self) -> Result<Option<NodeId>, ParseError> {
        if self.peek() != Some(b'Q') {
            return Ok(None);
        }
        let start = self.input.pos();
        self.bump(1)?;
        self.tick()?;
        let saved = core::mem::replace(&mut self.incomplete_template_params, true);
        let constraint = self.parse_expression();
        self.incomplete_template_params = saved;
        let constraint = constraint?;
        Ok(Some(self.make(
            Kind::RequiresClause,
            None,
            start,
            [constraint],
        )?))
    }

    /// Parse an optional `Ua9enable_ifI <template-arg>* E` function attribute.
    fn parse_function_attributes(&mut self) -> Result<Option<NodeId>, ParseError> {
        let start = self.input.pos();
        if !self.starts_with(b"Ua9enable_ifI") {
            return Ok(None);
        }
        self.bump("Ua9enable_ifI".len())?;
        self.tick()?;
        let mut arguments = List::new();
        while !self.eat(b'E') {
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            let item = self.parse_template_arg()?;
            self.graph.append(&mut arguments, item);
        }
        Ok(Some(self.make(
            Kind::FunctionAttribute,
            Some(Text::Plain("enable_if")),
            start,
            arguments,
        )?))
    }

    /// Parse the parameter list of an encoding.
    ///
    /// `explicit_object` marks an encoding whose name carried the `H` marker:
    /// its first parameter is the explicit object parameter.
    fn parse_bare_function_type(&mut self, explicit_object: bool) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let mut parameters = List::new();
        if self.peek() == Some(b'v') && self.ends_bare_function_type(1) {
            self.bump(1)?;
            self.tick()?;
        } else {
            while !self.at_encoding_end() {
                let ty = self.parse_type()?;
                let ty = if explicit_object && parameters.is_empty() {
                    let ty_start = self.span_start(ty).unwrap_or_else(|| self.input.pos());
                    self.make(Kind::ExplicitObjectParameter, None, ty_start, [ty])?
                } else {
                    ty
                };
                let item = self.make_parameter(ty)?;
                self.graph.append(&mut parameters, item);
            }
        }
        self.make(Kind::ParameterList, None, start, parameters)
    }

    /// True when the byte at `offset` ends a bare-function-type.
    fn ends_bare_function_type(&self, offset: usize) -> bool {
        match self.peek_at(offset) {
            None | Some(b'Q' | b'_' | b'.') => true,
            Some(b'E') => self.nested_encoding > 0,
            Some(_) => false,
        }
    }

    /// True at the end of an encoding: the symbol, the closing `E` of a nested
    /// encoding, a requires-clause, or a byte that cannot start a type
    /// (`_block_invoke`, a `.` suffix).
    fn at_encoding_end(&self) -> bool {
        match self.peek() {
            None | Some(b'Q' | b'_' | b'.') => true,
            Some(b'E') => self.nested_encoding > 0,
            Some(_) => false,
        }
    }

    fn make_parameter(&mut self, ty: NodeId) -> Result<NodeId, ParseError> {
        let start = self.span_start(ty).unwrap_or_else(|| self.input.pos());
        self.make(Kind::Parameter, None, start, [ty])
    }

    // -- special names -----------------------------------------------------

    /// Parse a `<special-name>`, the third shape an encoding can take.
    fn parse_special_name(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.tick()?;
        if self.starts_with(b"TV") {
            self.bump(2)?;
            let ty = self.parse_type()?;
            return self.make(Kind::VTable, None, start, [ty]);
        }
        if self.starts_with(b"TT") {
            self.bump(2)?;
            let ty = self.parse_type()?;
            return self.make(Kind::Vtt, None, start, [ty]);
        }
        if self.starts_with(b"TI") {
            self.bump(2)?;
            let ty = self.parse_type()?;
            return self.make(Kind::TypeInfo, None, start, [ty]);
        }
        if self.starts_with(b"TS") {
            self.bump(2)?;
            let ty = self.parse_type()?;
            return self.make(Kind::TypeInfoName, None, start, [ty]);
        }
        if self.starts_with(b"TH") {
            self.bump(2)?;
            let name = self.parse_name()?;
            return self.make(Kind::TlsInit, None, start, [name]);
        }
        if self.starts_with(b"TW") {
            self.bump(2)?;
            let name = self.parse_name()?;
            return self.make(Kind::TlsWrapper, None, start, [name]);
        }
        if self.starts_with(b"GV") {
            self.bump(2)?;
            let name = self.parse_name()?;
            return self.make(Kind::GuardVariable, None, start, [name]);
        }
        if self.starts_with(b"GR") {
            self.bump(2)?;
            let name = self.parse_name()?;
            let index = if self.eat(b'_') {
                0
            } else if matches!(self.peek(), Some(b'0'..=b'9' | b'A'..=b'Z')) {
                let index = self
                    .parse_seq_id_digits()?
                    .checked_add(1)
                    .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
                self.expect(b'_')?;
                index
            } else {
                0
            };
            return self.make(
                Kind::ReferenceTemporary,
                Some(Text::Format(format_args!("{index}"))),
                start,
                [name],
            );
        }
        if self.starts_with(b"GI") {
            self.bump(2)?;
            let module = self.parse_module_name()?;
            return self.make(Kind::ModuleInitializer, None, start, [module]);
        }
        if self.starts_with(b"GTt") {
            self.bump(3)?;
            let encoding = self.parse_encoding()?;
            return self.make(Kind::TransactionClone, None, start, [encoding]);
        }
        if self.starts_with(b"TC") {
            self.bump(2)?;
            let complete = self.parse_type()?;
            let _offset = self.parse_number()?;
            self.expect(b'_')?;
            let base = self.parse_type()?;
            return self.make(Kind::CtorVtable, None, start, [complete, base]);
        }
        if self.starts_with(b"TA") {
            self.bump(2)?;
            let argument = self.parse_template_arg()?;
            return self.make(Kind::TemplateParamObject, None, start, [argument]);
        }
        if self.starts_with(b"Th") || self.starts_with(b"Tv") {
            self.bump(1)?;
            return self.parse_thunk(start, false);
        }
        if self.starts_with(b"Tc") {
            self.bump(2)?;
            return self.parse_thunk(start, true);
        }
        Err(self.error(ParseErrorKind::Unsupported))
    }

    /// Parse the call offsets and encoding of a thunk.
    ///
    /// `covariant` selects the `Tc` form, which carries a second offset.
    fn parse_thunk(&mut self, start: usize, covariant: bool) -> Result<NodeId, ParseError> {
        let first = self.parse_call_offset()?;
        let second = if covariant {
            Some(self.parse_call_offset()?)
        } else {
            None
        };
        let encoding = self.parse_encoding()?;
        let children = [encoding];
        if let Some(second) = second {
            return self.make(
                Kind::Thunk,
                Some(Text::Format(format_args!("{first}, {second}"))),
                start,
                children,
            );
        }
        self.make(
            Kind::Thunk,
            Some(Text::Format(format_args!("{first}"))),
            start,
            children,
        )
    }

    /// Parse `h <number> _` or `v <number> _ <number> _`.
    fn parse_call_offset(&mut self) -> Result<CallOffset, ParseError> {
        self.tick()?;
        if self.eat(b'h') {
            let value = self.parse_signed_number()?;
            self.expect(b'_')?;
            return Ok(CallOffset::Fixed(value));
        }
        if self.eat(b'v') {
            let first = self.parse_signed_number()?;
            self.expect(b'_')?;
            let second = self.parse_signed_number()?;
            self.expect(b'_')?;
            return Ok(CallOffset::Virtual(first, second));
        }
        Err(self.error(ParseErrorKind::Unsupported))
    }

    fn parse_signed_number(&mut self) -> Result<i64, ParseError> {
        let negative = self.eat(b'n');
        let value = self.parse_number()?;
        let value = i64::try_from(value).map_err(|_| self.error(ParseErrorKind::Invalid))?;
        Ok(if negative { -value } else { value })
    }

    // -- names -------------------------------------------------------------

    fn parse_name(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_name_inner();
        self.leave();
        result
    }

    fn parse_name_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        match self.peek() {
            Some(b'N') => self.parse_nested_name(),
            Some(b'Z') => self.parse_local_name(),
            Some(_) => {
                self.explicit_object = false;
                self.parse_unscoped_name()
            }
            None => Err(self.error(ParseErrorKind::UnexpectedEnd)),
        }
    }

    /// Parse `Z <encoding> E <entity> [<discriminator>]`.
    ///
    /// The `Es` form names a string literal and the `Ed` form carries the
    /// number of the enclosing function parameter the local name belongs to.
    fn parse_local_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'Z')?;
        self.nested_encoding += 1;
        let encoding = self.parse_encoding();
        self.nested_encoding -= 1;
        let encoding = encoding?;
        self.expect(b'E')?;
        if self.eat(b's') {
            self.tick()?;
            let entity = self.make(
                Kind::Identifier,
                Some(Text::Plain("string literal")),
                start,
                [],
            )?;
            let discriminator = self.parse_discriminator()?;
            return self.make(Kind::LocalName, discriminator, start, [encoding, entity]);
        }
        if self.peek() == Some(b'd') && matches!(self.peek_at(1), Some(b'_' | b'0'..=b'9')) {
            self.bump(1)?;
            self.tick()?;
            let number = if matches!(self.peek(), Some(b'0'..=b'9')) {
                let digits = self.parse_digits()?;
                Some(Text::Bytes(digits))
            } else {
                None
            };
            self.expect(b'_')?;
            let entity = self.parse_name()?;
            return self.make(Kind::LocalName, number, start, [encoding, entity]);
        }
        let entity = self.parse_name()?;
        let discriminator = self.parse_discriminator()?;
        self.make(Kind::LocalName, discriminator, start, [encoding, entity])
    }

    /// Parse an optional local-name discriminator.
    ///
    /// The ABI spells it `_ <digit>` or `__ <number> _`; GCC also emits bare
    /// digits at the end of the symbol, which the reference demangler accepts
    /// only when they run to the end of the input.
    fn parse_discriminator(&mut self) -> Result<Option<Text<'a>>, ParseError> {
        match (self.peek(), self.peek_at(1)) {
            (Some(b'_'), Some(b'_')) => {
                self.bump(2)?;
                let digits_start = self.input.pos();
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.bump(1)?;
                    self.tick()?;
                }
                let digits_end = self.input.pos();
                self.expect(b'_')?;
                let digits = self.consumed(digits_start, digits_end);
                Ok(Some(Text::Bytes(digits)))
            }
            (Some(b'_'), Some(b'0'..=b'9')) => {
                self.bump(1)?;
                let digits_start = self.input.pos();
                self.bump(1)?;
                self.tick()?;
                let digits = self.consumed(digits_start, self.input.pos());
                Ok(Some(Text::Bytes(digits)))
            }
            (Some(b'0'..=b'9'), _) => {
                // Bare digits are only a discriminator when nothing follows:
                // a leading digit otherwise starts a source-name length.
                let start = self.input.pos();
                let checkpoint = self.input.checkpoint();
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.bump(1)?;
                    self.tick()?;
                }
                if self.input.pos() != self.bytes.len() {
                    self.input.reset(checkpoint);
                    return Ok(None);
                }
                let digits = self.consumed(start, self.input.pos());
                Ok(Some(Text::Bytes(digits)))
            }
            _ => Ok(None),
        }
    }

    fn parse_unscoped_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        if self.starts_with(b"St") {
            self.bump(2)?;
            self.tick()?;
            let std = self.make(Kind::Substitution, Some(Text::Plain("std")), start, [])?;
            let unqualified = self.parse_unqualified_name()?;
            let nested = self.make(Kind::NestedName, None, start, [std, unqualified])?;
            if self.peek() == Some(b'I') {
                self.push_sub(nested);
                let arguments = self.parse_template_args()?;
                return self.make(Kind::Name, None, start, [nested, arguments]);
            }
            return Ok(nested);
        }
        if self.peek() == Some(b'S') {
            let substitution = self.parse_substitution()?;
            let module = is_module_name(self.graph.node(substitution));
            let base = if module {
                self.combine_module_entity(substitution, start)?
            } else {
                substitution
            };
            if self.peek() == Some(b'I') {
                let arguments = self.parse_template_args()?;
                return self.make(Kind::Name, None, start, [base, arguments]);
            }
            return Ok(base);
        }
        if self.peek() == Some(b'W') {
            // Vendor extended qualifiers chain with the name they qualify:
            // `W3FOOW3BAR3Foo` is `Foo@FOO.BAR`. Each cumulative qualifier is a
            // substitution candidate in its own right.
            let (mut name, _entries) = self.parse_vendor_chain()?;
            if self.at_unqualified_name() {
                let unqualified = self.parse_unqualified_name()?;
                name = self.make(Kind::NestedName, None, start, [name, unqualified])?;
            }
            if self.peek() == Some(b'I') {
                self.push_sub(name);
                let arguments = self.parse_template_args()?;
                return self.make(Kind::Name, None, start, [name, arguments]);
            }
            return Ok(name);
        }
        let base = self.parse_unqualified_name()?;
        if self.peek() == Some(b'I') {
            self.push_sub(base);
            let arguments = self.parse_template_args()?;
            return self.make(Kind::Name, None, start, [base, arguments]);
        }
        Ok(base)
    }

    fn parse_nested_name(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_nested_name_inner();
        self.leave();
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn parse_nested_name_inner(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'N')?;
        let mut restrict = false;
        let mut volatile = false;
        let mut const_ = false;
        let mut ref_qual = 0_u8;
        // `N H ... E` declares an explicit object parameter instead of
        // carrying cv/ref qualifiers.
        let explicit_object = self.eat(b'H');
        if !explicit_object {
            if self.eat(b'r') {
                restrict = true;
            }
            if self.eat(b'V') {
                volatile = true;
            }
            if self.eat(b'K') {
                const_ = true;
            }
            if self.eat(b'R') {
                ref_qual = 1;
            } else if self.eat(b'O') {
                ref_qual = 2;
            }
        }
        let qualifier = name_qualifier_text(const_, volatile, restrict, ref_qual);

        let mut so_far: Option<NodeId> = None;
        // Substitution entries the most recent component added. The last
        // component of a nested name is not substitutable, so they are dropped
        // when the closing `E` is reached.
        let mut pending_pops = 0_usize;
        loop {
            self.tick()?;
            if self.eat(b'E') {
                break;
            }
            pending_pops = 0;
            match self.peek() {
                None => return Err(self.error(ParseErrorKind::UnexpectedEnd)),
                Some(b'T') => {
                    if so_far.is_some() {
                        return Err(self.error(ParseErrorKind::Invalid));
                    }
                    so_far = Some(self.parse_template_param()?);
                }
                Some(b'I') => {
                    let base = so_far
                        .take()
                        .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
                    let base_start = self.span_start(base).unwrap_or(start);
                    let arguments = self.parse_template_args()?;
                    so_far = Some(self.make(Kind::Name, None, base_start, [base, arguments])?);
                }
                Some(b'S') => {
                    if self.starts_with(b"St") {
                        if so_far.is_some() {
                            return Err(self.error(ParseErrorKind::Invalid));
                        }
                        let std_start = self.input.pos();
                        self.bump(2)?;
                        self.tick()?;
                        so_far = Some(self.make(
                            Kind::Substitution,
                            Some(Text::Plain("std")),
                            std_start,
                            [],
                        )?);
                    } else {
                        // A substitution is a prefix component in its own
                        // right; `N S0_ S2_ 5Plugh E` names three components.
                        let component = self.parse_substitution()?;
                        so_far = Some(match so_far.take() {
                            Some(prefix) => {
                                self.make(Kind::NestedName, None, start, [prefix, component])?
                            }
                            None => component,
                        });
                    }
                    let _ = self.eat(b'M');
                    continue;
                }
                Some(b'W') if matches!(self.peek_at(1), Some(b'0'..=b'9')) => {
                    // A vendor qualifier chain qualifies the component that
                    // follows it and is not a component of its own.
                    let (chain, entries) = self.parse_vendor_chain()?;
                    pending_pops = entries;
                    so_far = Some(match so_far.take() {
                        Some(prefix) => {
                            self.make(Kind::NestedName, None, start, [prefix, chain])?
                        }
                        None => chain,
                    });
                    let _ = self.eat(b'M');
                    continue;
                }
                Some(b'D') if matches!(self.peek_at(1), Some(b't' | b'T')) => {
                    return Err(self.error(ParseErrorKind::Unsupported));
                }
                Some(_) => {
                    let unqualified = self.parse_unqualified_name()?;
                    so_far = Some(match so_far.take() {
                        Some(prefix) => {
                            self.make(Kind::NestedName, None, start, [prefix, unqualified])?
                        }
                        None => unqualified,
                    });
                }
            }
            let current = so_far
                .as_ref()
                .ok_or_else(|| self.error(ParseErrorKind::UnexpectedEnd))?;
            self.push_sub(*current);
            pending_pops = 1;
            let _ = self.eat(b'M');
        }
        for _ in 0..pending_pops {
            let _ = self.graph.backrefs().pop();
        }
        let name = so_far.ok_or_else(|| self.error(ParseErrorKind::UnexpectedEnd))?;
        // The outermost nested name of an encoding reports the marker; a
        // nested name parsed inside it (a template argument, say) is not the
        // encoding's own name, so this assignment wins over any inner one.
        self.explicit_object = explicit_object;
        let Some(text) = qualifier else {
            return Ok(name);
        };
        let name_start = self.span_start(name).unwrap_or(start);
        if self.graph.node(name).kind() == Kind::NestedName
            && self.graph.node(name).text().is_none()
        {
            let children = self.graph.child_list(name);
            self.make(Kind::NestedName, Some(text), name_start, children)
        } else {
            self.make(Kind::NestedName, Some(text), name_start, [name])
        }
    }

    fn parse_unqualified_name(&mut self) -> Result<NodeId, ParseError> {
        let leaf = self.parse_unqualified_name_leaf()?;
        self.parse_abi_tags(leaf)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn parse_unqualified_name_leaf(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.tick()?;
        if self.eat(b'F') {
            // `F <source-name>` or `F <operator-name>`: a friend function
            // declared inside a class. The marker does not change the name.
            self.tick()?;
            if !self.at_unqualified_name() {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            let inner = self.parse_unqualified_name_leaf()?;
            return self.make(Kind::FriendName, None, start, [inner]);
        }
        if self.peek() == Some(b'L') && matches!(self.peek_at(1), Some(b'0'..=b'9')) {
            // Internal-linkage marker. It does not change the name.
            self.bump(1)?;
            self.tick()?;
        }
        if self.starts_with(b"Ut") {
            self.bump(2)?;
            self.tick()?;
            let index = if matches!(self.peek(), Some(b'0'..=b'9')) {
                self.parse_number()?.saturating_add(1)
            } else {
                0
            };
            self.expect(b'_')?;
            return self.make(
                Kind::UnnamedType,
                Some(Text::Format(format_args!("{}", index + 1))),
                start,
                [],
            );
        }
        if self.starts_with(b"Ul") {
            return self.parse_lambda();
        }
        if self.starts_with(b"Ub") {
            self.bump(2)?;
            self.tick()?;
            if matches!(self.peek(), Some(b'0'..=b'9')) {
                let _ = self.parse_number()?;
            }
            self.expect(b'_')?;
            return self.make(Kind::Lambda, Some(Text::Plain("block-literal")), start, []);
        }
        if self.starts_with(b"DC") {
            // A structured binding name: `DC <source-name>+ E`.
            self.bump(2)?;
            self.tick()?;
            let mut children = List::new();
            while !self.eat(b'E') {
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
                let item = self.parse_source_name()?;
                self.graph.append(&mut children, item);
            }
            return self.make(Kind::StructuredBinding, None, start, children);
        }
        if self.peek() == Some(b'W') && matches!(self.peek_at(1), Some(b'0'..=b'9')) {
            return self.parse_vendor_qualifier();
        }
        if let Some(code) = self.ctor_dtor_code() {
            self.bump(code.len())?;
            self.tick()?;
            // Inheriting constructors carry the inherited class name. It is
            // not printed, but its template arguments are the constructor's
            // template parameter table and must stay reachable.
            let children = if code.starts_with("CI") {
                self.may_be_gcc = true;
                let inherited = if self.gcc_types {
                    self.parse_type()?
                } else {
                    self.parse_name()?
                };
                self.graph.list([inherited])
            } else {
                List::new()
            };
            return self.make(Kind::CtorDtorName, Some(Text::Plain(code)), start, children);
        }
        if self.starts_with(b"cv") {
            self.bump(2)?;
            self.tick()?;
            // The trailing `I...E` belongs to the conversion operator's name,
            // not to a template-parameter type, so do not absorb it here.
            let saved = core::mem::replace(&mut self.try_parse_template_args, false);
            let target = self.parse_type();
            self.try_parse_template_args = saved;
            let target = target?;
            return self.make(
                Kind::OperatorName,
                Some(Text::Plain("operator")),
                start,
                [target],
            );
        }
        if self.starts_with(b"li") {
            self.bump(2)?;
            self.tick()?;
            let name_start = self.input.pos();
            let name = self.parse_source_name_text()?;
            let suffix = self.make(Kind::Identifier, Some(Text::Bytes(name)), name_start, [])?;
            let text = ["operator\"\" ", &decode(name), "", ""];
            return self.make(Kind::OperatorName, Some(Text::Join(text)), start, [suffix]);
        }
        if let Some(spelling) = self.operator_spelling() {
            self.bump(2)?;
            self.tick()?;
            return self.make(Kind::OperatorName, Some(Text::Plain(spelling)), start, []);
        }
        if matches!(self.peek(), Some(b'0'..=b'9')) {
            let identifier = self.parse_source_name()?;
            return self.make(Kind::UnqualifiedName, None, start, [identifier]);
        }
        Err(self.error(ParseErrorKind::Invalid))
    }

    /// True when the cursor starts an `<unqualified-name>`.
    fn at_unqualified_name(&self) -> bool {
        match self.peek() {
            Some(b'0'..=b'9') => true,
            Some(b'U') => matches!(self.peek_at(1), Some(b't' | b'l' | b'b')),
            Some(b'D') => self.peek_at(1) == Some(b'C'),
            Some(b'W' | b'L') => matches!(self.peek_at(1), Some(b'0'..=b'9')),
            Some(_) => {
                self.starts_with(b"cv")
                    || self.starts_with(b"li")
                    || self.ctor_dtor_code().is_some()
                    || self.operator_spelling().is_some()
            }
            None => false,
        }
    }

    /// Parse `W <source-name>`, the MIPS vendor extended qualifier.
    fn parse_vendor_qualifier(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'W')?;
        self.tick()?;
        let text = self.parse_source_name_text()?;
        self.make(Kind::VendorQualifier, Some(Text::Bytes(text)), start, [])
    }

    /// Parse a `W <source-name>` chain, one substitution entry per cumulative
    /// qualifier.
    ///
    /// A module name is a chain of sub-names: `W3FOOW3Bar` qualifies a name
    /// with `Foo.Bar`. The number of entries pushed is returned so a caller can
    /// drop them when the chain turns out not to be substitutable after all.
    fn parse_vendor_chain(&mut self) -> Result<(NodeId, usize), ParseError> {
        let start = self.input.pos();
        let mut chain = self.parse_vendor_qualifier()?;
        self.push_sub(chain);
        let mut entries = 1;
        while self.peek() == Some(b'W') && matches!(self.peek_at(1), Some(b'0'..=b'9')) {
            self.extend_vendor_chain(&mut chain, start, entries)?;
            self.push_sub(chain);
            entries += 1;
        }
        Ok((chain, entries))
    }

    /// Append one `W <source-name>` sub-name to a vendor qualifier chain.
    ///
    /// The chain is a left-nested [`Kind::NestedName`] tree, so its length is a
    /// nesting depth: printing and inspecting it recurse once per sub-name.
    fn extend_vendor_chain(
        &mut self,
        chain: &mut NodeId,
        start: usize,
        length: usize,
    ) -> Result<(), ParseError> {
        self.tick()?;
        if length >= self.limits.depth() as usize {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::ParseDepth)));
        }
        let qualifier = self.parse_vendor_qualifier()?;
        *chain = self.make(Kind::NestedName, None, start, [*chain, qualifier])?;
        Ok(())
    }

    /// Attach a following name to a module-name substitution.
    ///
    /// A vendor qualifier reached through a substitution (`S_`) is a module
    /// name that qualifies the name after it, so `S_ 3One` is the single
    /// substitutable entity `One@FOO`, not two template arguments. Every
    /// cumulative qualifier and the final qualified name take a substitution
    /// slot.
    fn combine_module_entity(&mut self, base: NodeId, start: usize) -> Result<NodeId, ParseError> {
        if !matches!(self.peek(), Some(b'0'..=b'9' | b'L' | b'U' | b'W')) {
            return Ok(base);
        }
        let mut name = base;
        let mut length = 1;
        while self.peek() == Some(b'W') && matches!(self.peek_at(1), Some(b'0'..=b'9')) {
            self.extend_vendor_chain(&mut name, start, length)?;
            self.push_sub(name);
            length += 1;
        }
        if self.at_unqualified_name() {
            let unqualified = self.parse_unqualified_name()?;
            name = self.make(Kind::NestedName, None, start, [name, unqualified])?;
            self.push_sub(name);
        }
        Ok(name)
    }

    /// Parse `Ul <lambda-sig> E [<number>] _`.
    ///
    /// A lambda signature is a list of template parameter declarations
    /// followed by the parameter types.
    fn parse_lambda(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'U')?;
        self.expect(b'l')?;
        let mut children = List::new();
        while is_template_param_decl(self.peek(), self.peek_at(1)) {
            let item = self.parse_template_param_decl()?;
            self.graph.append(&mut children, item);
        }
        if self.peek() == Some(b'v') && self.peek_at(1) == Some(b'E') {
            self.bump(1)?;
            self.tick()?;
        } else {
            while self.peek() != Some(b'E') {
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
                // A template-head requires-clause belongs to the signature and
                // prints after the parameter declarations.
                if let Some(clause) = self.parse_requires_clause()? {
                    self.graph.append(&mut children, clause);
                    continue;
                }
                let item = self.parse_type()?;
                self.graph.append(&mut children, item);
            }
        }
        self.expect(b'E')?;
        let number = if matches!(self.peek(), Some(b'0'..=b'9')) {
            Some(self.parse_number()?)
        } else {
            None
        };
        self.expect(b'_')?;
        // `Ul...E_` is closure #1; an explicit number is that value plus two.
        let index = match number {
            None => 1,
            Some(number) => number
                .checked_add(2)
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))?,
        };
        self.make(
            Kind::Lambda,
            Some(Text::Format(format_args!("{index}"))),
            start,
            children,
        )
    }

    /// Parse the `[<abi-tag>]` suffix of an unqualified name.
    fn parse_abi_tags(&mut self, mut name: NodeId) -> Result<NodeId, ParseError> {
        while self.peek() == Some(b'B') && matches!(self.peek_at(1), Some(b'0'..=b'9')) {
            self.bump(1)?;
            self.tick()?;
            let text = self.parse_source_name_text()?;
            let start = self.span_start(name).unwrap_or_else(|| self.input.pos());
            name = self.make(Kind::AbiTag, Some(Text::Bytes(text)), start, [name])?;
        }
        Ok(name)
    }

    fn ctor_dtor_code(&self) -> Option<&'static str> {
        const CODES: &[&str] = &[
            "C1", "C2", "C3", "C4", "C5", "CI1", "CI2", "D0", "D1", "D2", "D4", "D5",
        ];
        CODES
            .iter()
            .copied()
            .find(|code| self.starts_with(code.as_bytes()))
    }

    /// Spell the `<operator-name>` code at the cursor without consuming it.
    ///
    /// Every operator code is exactly two ASCII bytes, so the code is matched
    /// directly instead of scanning a spelling table. A caller that accepts a
    /// hit advances exactly two bytes; a one-byte or unknown code yields
    /// `None`.
    fn operator_spelling(&self) -> Option<&'static str> {
        operator_code_spelling(self.peek()?, self.peek_at(1)?)
    }

    fn parse_source_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let text = self.parse_source_name_text()?;
        self.make(Kind::Identifier, Some(Text::Bytes(text)), start, [])
    }

    /// Parse `<source-name>` and return the identifier bytes it borrows.
    fn parse_source_name_text(&mut self) -> Result<&'a [u8], ParseError> {
        let length = self.parse_number()?;
        if length == 0 {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let text_start = self.input.pos();
        let text_end = text_start
            .checked_add(length)
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
        if text_end > self.bytes.len() {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        }
        let bytes = self.consumed(text_start, text_end);
        self.bump(length)?;
        self.work = self.work.saturating_add(length);
        if self.work > self.work_limit {
            return Err(self.error(ParseErrorKind::Budget(BudgetKind::Work)));
        }
        Ok(bytes)
    }

    // -- substitutions -----------------------------------------------------

    fn parse_substitution(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'S')?;
        let well_known = match self.peek() {
            Some(b't') => Some("std"),
            Some(b'a') => Some("std::allocator"),
            Some(b'b') => Some("std::basic_string"),
            Some(b's') => Some("std::string"),
            Some(b'i') => Some("std::basic_istream<char, std::char_traits<char> >"),
            Some(b'o') => Some("std::ostream"),
            Some(b'd') => Some("std::basic_iostream<char, std::char_traits<char> >"),
            _ => None,
        };
        if let Some(text) = well_known {
            self.bump(1)?;
            self.tick()?;
            let node = self.make(Kind::Substitution, Some(Text::Plain(text)), start, [])?;
            // An ABI tag on a well-known substitution is part of the
            // substituted entity: `SsB1X` is a substitutable
            // `std::string[abi:X]`.
            let tagged = self.parse_abi_tags(node)?;
            if tagged != node {
                self.push_sub(tagged);
            }
            return Ok(tagged);
        }
        let index = if self.eat(b'_') {
            0
        } else {
            self.parse_seq_id()?
                .checked_add(1)
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))?
        };
        self.graph
            .backrefs()
            .get(index)
            .copied()
            .ok_or_else(|| self.error(ParseErrorKind::Invalid))
    }

    /// Parse a `<seq-id>` without its trailing `_`.
    fn parse_seq_id_digits(&mut self) -> Result<usize, ParseError> {
        let mut value = 0_usize;
        let mut any = false;
        while let Some(byte) = self.peek() {
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'A'..=b'Z' => byte - b'A' + 10,
                _ => break,
            };
            value = value
                .checked_mul(36)
                .and_then(|current| current.checked_add(usize::from(digit)))
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
            self.bump(1)?;
            self.tick()?;
            any = true;
        }
        if !any {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        Ok(value)
    }

    fn parse_seq_id(&mut self) -> Result<usize, ParseError> {
        let value = self.parse_seq_id_digits()?;
        self.expect(b'_')?;
        Ok(value)
    }

    /// Parse a `<module-name>`: one or more `W [P] <source-name>` sub-names.
    ///
    /// The chain is not added to the substitution table: the only caller is the
    /// `GI` special name, whose module name is not referenced again.
    fn parse_module_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let mut children = List::new();
        let mut partitions = alloc::string::String::new();
        while self.eat(b'W') {
            self.tick()?;
            let partition = self.eat(b'P');
            partitions.push(if partition { '1' } else { '0' });
            let name = self.parse_source_name()?;
            let item = self.make(Kind::UnqualifiedName, None, start, [name])?;
            self.graph.append(&mut children, item);
        }
        if children.is_empty() {
            return Err(self.error(ParseErrorKind::Unsupported));
        }
        self.make(
            Kind::ModuleName,
            Some(Text::Plain(&partitions)),
            start,
            children,
        )
    }

    // -- template arguments ------------------------------------------------

    fn parse_template_args(&mut self) -> Result<NodeId, ParseError> {
        // The arguments are complete types, also in a conversion operator's target.
        let saved = core::mem::replace(&mut self.try_parse_template_args, true);
        let result = self.parse_template_args_inner();
        self.try_parse_template_args = saved;
        result
    }

    fn parse_template_args_inner(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'I')?;
        let mut arguments = List::new();
        // A `<template-param-decl>` qualifies the argument that follows it,
        // so it can neither end the list nor precede a requires-clause.
        let mut pending_decl = false;
        loop {
            self.tick()?;
            if self.peek() == Some(b'E') {
                if pending_decl {
                    return Err(self.error(ParseErrorKind::Invalid));
                }
                self.bump(1)?;
                break;
            }
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            // A template-head requires-clause sits among the arguments and is
            // not part of the name the arguments spell.
            if let Some(clause) = self.parse_requires_clause()? {
                if pending_decl {
                    return Err(self.error(ParseErrorKind::Invalid));
                }
                self.graph.append(&mut arguments, clause);
                continue;
            }
            let argument = self.parse_template_arg()?;
            pending_decl = self.graph.node(argument).kind() == Kind::TemplateParamDecl;
            self.graph.append(&mut arguments, argument);
        }
        self.make(Kind::TemplateArgs, None, start, arguments)
    }

    fn parse_template_arg(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_template_arg_inner();
        self.leave();
        result
    }

    fn parse_template_arg_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        match self.peek() {
            // GCC wrote `I` until its ABI version 6; nothing else starts with it here.
            Some(b'I' | b'J') => {
                let start = self.input.pos();
                self.bump(1)?;
                self.tick()?;
                let mut elements = List::new();
                loop {
                    self.tick()?;
                    if self.eat(b'E') {
                        break;
                    }
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    let item = self.parse_template_arg()?;
                    self.graph.append(&mut elements, item);
                }
                self.make(Kind::Pack, Some(Text::Plain("J")), start, elements)
            }
            Some(b'L') => self.parse_literal(),
            Some(b'X') => self.parse_expression_template_arg(),
            Some(b'T') if is_template_param_decl(Some(b'T'), self.peek_at(1)) => {
                self.parse_template_param_decl()
            }
            Some(_) => self.parse_type(),
            None => Err(self.error(ParseErrorKind::UnexpectedEnd)),
        }
    }

    /// Parse a `<template-param-decl>`: `Ty`, `Tn <type>`, `Tk <name>
    /// [<template-args>]`, `Tt <decl>* E` or `Tp <decl>`.
    fn parse_template_param_decl(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'T')?;
        self.tick()?;
        let keyword = match self.peek() {
            Some(b'y') => {
                self.bump(1)?;
                self.tick()?;
                "Ty"
            }
            Some(b'n') => {
                self.bump(1)?;
                self.tick()?;
                let ty = self.parse_type()?;
                return self.make(
                    Kind::TemplateParamDecl,
                    Some(Text::Plain("Tn")),
                    start,
                    [ty],
                );
            }
            Some(b'k') => {
                self.bump(1)?;
                self.tick()?;
                // Enclosing template parameter levels are not tracked inside a
                // constraint, so parameter references print their numbering.
                let saved = core::mem::replace(&mut self.incomplete_template_params, true);
                let constraint = self.parse_name();
                self.incomplete_template_params = saved;
                let mut children = self.graph.list([constraint?]);
                if self.peek() == Some(b'I') {
                    let item = self.parse_template_args()?;
                    self.graph.append(&mut children, item);
                }
                return self.make(
                    Kind::TemplateParamDecl,
                    Some(Text::Plain("Tk")),
                    start,
                    children,
                );
            }
            Some(b't') => {
                self.bump(1)?;
                self.tick()?;
                let mut children = List::new();
                while !self.eat(b'E') {
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    // The parameter list may carry its own requires-clause.
                    if let Some(clause) = self.parse_requires_clause()? {
                        self.graph.append(&mut children, clause);
                        continue;
                    }
                    let item = self.parse_template_param_decl()?;
                    self.graph.append(&mut children, item);
                }
                return self.make(
                    Kind::TemplateParamDecl,
                    Some(Text::Plain("Tt")),
                    start,
                    children,
                );
            }
            Some(b'p') => {
                self.bump(1)?;
                self.tick()?;
                let decl = self.parse_template_param_decl()?;
                return self.make(
                    Kind::TemplateParamDecl,
                    Some(Text::Plain("Tp")),
                    start,
                    [decl],
                );
            }
            _ => return Err(self.error(ParseErrorKind::Unsupported)),
        };
        self.make(
            Kind::TemplateParamDecl,
            Some(Text::Plain(keyword)),
            start,
            [],
        )
    }

    /// Parse `<expr-primary> ::= L <type> [<value>] E | L <mangled-name> E`.
    ///
    /// `L Z <encoding> E` names an unnamed local entity, which prints as the
    /// entity's own name.
    fn parse_literal(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'L')?;
        if self.peek() == Some(b'Z') {
            self.bump(1)?;
            self.tick()?;
            self.nested_encoding += 1;
            let encoding = self.parse_encoding();
            self.nested_encoding -= 1;
            let encoding = encoding?;
            self.expect(b'E')?;
            return self.make(Kind::Literal, None, start, [encoding]);
        }
        if self.starts_with(b"Ul") {
            // `L <lambda type> E`: a closure expression.
            let lambda = self.parse_lambda()?;
            self.expect(b'E')?;
            return self.make(Kind::Literal, None, start, [lambda]);
        }
        if self.peek() == Some(b'_') {
            if self.peek_at(1) != Some(b'Z') {
                return Err(self.error(ParseErrorKind::Invalid));
            }
            self.bump(2)?;
            self.nested_encoding += 1;
            let encoding = self.parse_encoding();
            self.nested_encoding -= 1;
            let encoding = encoding?;
            self.expect(b'E')?;
            return self.make(Kind::Literal, None, start, [encoding]);
        }
        let ty = self.parse_type()?;
        let value_start = self.input.pos();
        while self.peek().is_some_and(|byte| byte != b'E') {
            self.bump(1)?;
            self.tick()?;
        }
        let value_end = self.input.pos();
        self.expect(b'E')?;
        let text = if value_start == value_end {
            None
        } else {
            let value = self.consumed(value_start, value_end);
            Some(Text::Bytes(value))
        };
        self.make(Kind::Literal, text, start, [ty])
    }

    /// Parse `X <expression> E`, an expression used as a template argument.
    ///
    /// The `X`/`E` pair is only a delimiter, so the expression node is returned
    /// directly.
    fn parse_expression_template_arg(&mut self) -> Result<NodeId, ParseError> {
        self.expect(b'X')?;
        let expression = self.parse_expression()?;
        self.expect(b'E')?;
        Ok(expression)
    }

    fn parse_expression(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_expression_inner();
        self.leave();
        result
    }

    fn parse_expression_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        let start = self.input.pos();
        // A leading `gs` puts the name that follows in the global namespace.
        let global = self.starts_with(b"gs");
        if global {
            self.bump(2)?;
            self.tick()?;
        }
        if self.starts_with(b"pp_") || self.starts_with(b"mm_") {
            // The `_` suffix selects the prefix form; plain `pp`/`mm` are
            // postfix and go through the operator table.
            let spelling = if self.starts_with(b"pp_") {
                "prefix++"
            } else {
                "prefix--"
            };
            self.bump(3)?;
            self.tick()?;
            let operand = self.parse_expression()?;
            return self.make(
                Kind::Expression,
                Some(Text::Plain(spelling)),
                start,
                [operand],
            );
        }
        if self.starts_with(b"rq") || self.starts_with(b"rQ") {
            return self.parse_requires_expression(start);
        }
        if self.starts_with(b"sy") {
            return self.parse_pack_index(start);
        }
        if self.starts_with(b"mc") {
            return self.parse_member_cast(start);
        }
        if self.starts_with(b"cp") {
            return self.parse_parenthesized_call(start);
        }
        let Some(first) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        let second = self.peek_at(1);
        if let Some(second) = second {
            if let Some(form) = expression_form(first, second) {
                return self.parse_expression_form(start, form, [first, second], global);
            }
            if let Some(spelling) = self.operator_spelling() {
                let arity = expression_arity(first, second);
                self.bump(2)?;
                self.tick()?;
                let mut operands = List::new();
                for _ in 0..arity {
                    let item = self.parse_expression()?;
                    self.graph.append(&mut operands, item);
                }
                return self.make(
                    Kind::Expression,
                    Some(Text::Plain(spelling)),
                    start,
                    operands,
                );
            }
        }
        if first == b'T' && !matches!(second, Some(b's' | b'u' | b'e' | b'L')) {
            let parameter = self.parse_template_param()?;
            return self.make(
                Kind::Expression,
                Some(Text::Plain("template-param")),
                start,
                [parameter],
            );
        }
        if first == b'f' {
            // `fp`/`fpT`/`fL<digit>` name a function parameter; the other `f`
            // codes start a fold expression.
            if second == Some(b'p') || (second == Some(b'L') && self.is_digit(2)) {
                let parameter = self.parse_function_param()?;
                return Ok(parameter);
            }
            return self.parse_fold_expression(start);
        }
        if first == b'u' {
            return self.parse_vendor_expression(start);
        }
        if first == b'L' {
            return self.parse_literal();
        }
        if matches!(first, b'0'..=b'9' | b'o' | b'd' | b's' | b'D') {
            // An unresolved name: `x`, `on<operator>`, `dn<dtor>`, `sr...`.
            return self.parse_unresolved_name(global);
        }
        Err(self.error(ParseErrorKind::Unsupported))
    }

    /// Parse a call through a parenthesized callee: `cp <callee> <arg>* E`.
    fn parse_parenthesized_call(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.bump(2)?;
        self.tick()?;
        let callee = self.parse_expression()?;
        let mut operands = self.graph.list([callee]);
        while !self.eat(b'E') {
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            let item = self.parse_expression()?;
            self.graph.append(&mut operands, item);
        }
        self.make(
            Kind::Expression,
            Some(Text::Plain("call-parenthesized")),
            start,
            operands,
        )
    }

    fn is_digit(&self, offset: usize) -> bool {
        matches!(self.peek_at(offset), Some(b'0'..=b'9'))
    }

    /// Parse `<function-param>`: `fpT`, `fp <cv> _`, `fp <cv> <number> _`,
    /// `fL <number> p <cv> _` and `fL <number> p <cv> <number> _`.
    ///
    /// The parameter prints as `this` for `fpT` and as `fp` followed by the
    /// encoded index otherwise.
    fn parse_function_param(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'f')?;
        self.tick()?;
        if self.eat(b'p') {
            self.parse_cv_qualifiers();
            if self.eat(b'T') {
                return self.make(Kind::Identifier, Some(Text::Plain("this")), start, []);
            }
        } else {
            self.expect(b'L')?;
            let _level = self.parse_number()?;
            self.expect(b'p')?;
            self.parse_cv_qualifiers();
        }
        let index = if matches!(self.peek(), Some(b'0'..=b'9')) {
            self.parse_digits()?
        } else {
            b""
        };
        self.expect(b'_')?;
        let index = decode(index);
        let text = Text::Join(["fp", &index, "", ""]);
        self.make(Kind::Identifier, Some(text), start, [])
    }

    /// Consume `<CV-qualifiers>` without recording them.
    fn parse_cv_qualifiers(&mut self) {
        let _ = self.eat(b'r');
        let _ = self.eat(b'V');
        let _ = self.eat(b'K');
    }

    /// Parse `rq <requirement>+ E` or `rQ <type>* _ <requirement>+ E`.
    ///
    /// The `rq` form is a requires-expression without a parameter list; the
    /// `rQ` form carries the parameter types before a `_` terminator.
    fn parse_requires_expression(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let with_parameters = self.peek_at(1) == Some(b'Q');
        self.bump(2)?;
        self.tick()?;
        let mut children = List::new();
        if with_parameters {
            let list_start = self.input.pos();
            let mut parameters = List::new();
            while !self.eat(b'_') {
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
                let ty = self.parse_type()?;
                let item = self.make_parameter(ty)?;
                self.graph.append(&mut parameters, item);
            }
            let item = self.make(Kind::ParameterList, None, list_start, parameters)?;
            self.graph.append(&mut children, item);
        }
        while !self.eat(b'E') {
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            let item = self.parse_requirement()?;
            self.graph.append(&mut children, item);
        }
        self.make(Kind::RequiresExpression, None, start, children)
    }

    fn parse_requirement(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_requirement_inner();
        self.leave();
        result
    }

    /// Parse one `<requirement>`: `X <expression> [N] [R <type>]`,
    /// `T <type>` or `Q <expression>`.
    fn parse_requirement_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        let start = self.input.pos();
        match self.peek() {
            Some(b'T') => {
                self.bump(1)?;
                self.tick()?;
                let ty = self.parse_type()?;
                self.make(
                    Kind::Requirement,
                    Some(Text::Plain("typename")),
                    start,
                    [ty],
                )
            }
            Some(b'Q') => {
                self.bump(1)?;
                self.tick()?;
                let constraint = self.parse_expression()?;
                self.make(
                    Kind::Requirement,
                    Some(Text::Plain("requires")),
                    start,
                    [constraint],
                )
            }
            _ => {
                // The requirement's expression comes first; a trailing `N`
                // marks it `noexcept` and a trailing `R` adds a return-type
                // constraint.
                self.expect(b'X')?;
                let expression = self.parse_expression()?;
                let noexcept = self.eat(b'N');
                if noexcept {
                    self.tick()?;
                }
                let return_type = if self.eat(b'R') {
                    self.tick()?;
                    // The operand is a `<type-constraint>`, a name rather than a
                    // full type, so it takes the substitution slots a name takes.
                    Some(self.parse_name()?)
                } else {
                    None
                };
                let text = match (noexcept, return_type.is_some()) {
                    (false, false) => "simple",
                    (false, true) => "compound",
                    (true, _) => "compound noexcept",
                };
                let mut children = self.graph.list([expression]);
                if let Some(item) = return_type {
                    self.graph.append(&mut children, item);
                }
                self.make(Kind::Requirement, Some(Text::Plain(text)), start, children)
            }
        }
    }

    /// Parse `sy <pack> <index>`, a C++26 pack subscript expression.
    fn parse_pack_index(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.bump(2)?;
        self.tick()?;
        let pack = self.parse_pack_index_operand()?;
        let index = self.parse_expression()?;
        self.make(
            Kind::Expression,
            Some(Text::Plain("pack-index")),
            start,
            [pack, index],
        )
    }

    /// Parse the pack operand of a pack subscript.
    ///
    /// A template parameter is kept as a [`Kind::TemplateParam`] node so that
    /// the printer can resolve it to the argument pack it names.
    fn parse_pack_index_operand(&mut self) -> Result<NodeId, ParseError> {
        if self.peek() == Some(b'T') && !matches!(self.peek_at(1), Some(b's' | b'u' | b'e' | b'L'))
        {
            return self.parse_template_param();
        }
        self.parse_expression()
    }

    /// Parse `mc <type> <expression> <offset> E`.
    ///
    /// The production encodes a pointer-to-member conversion: the type is the
    /// target member-pointer type, the expression the converted pointer and the
    /// offset the base-class adjustment the conversion applies. The reference
    /// demangler prints only the cast and drops the adjustment.
    fn parse_member_cast(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.bump(2)?;
        self.tick()?;
        let ty = self.parse_type()?;
        let expression = self.parse_expression()?;
        let _offset = self.parse_offset()?;
        self.expect(b'E')?;
        self.make(
            Kind::Expression,
            Some(Text::Plain("member-cast")),
            start,
            [ty, expression],
        )
    }

    /// Parse `fL`/`fR`/`fl`/`fr <binary-operator> <expression>*`.
    fn parse_fold_expression(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.expect(b'f')?;
        self.tick()?;
        let Some(mode @ (b'L' | b'R' | b'l' | b'r')) = self.peek() else {
            return Err(self.error(ParseErrorKind::Unsupported));
        };
        self.bump(1)?;
        self.tick()?;
        let Some((first, second)) = self.peek().zip(self.peek_at(1)) else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        let Some(spelling) = self.operator_spelling() else {
            return Err(self.error(ParseErrorKind::Unsupported));
        };
        // A fold takes a binary operator or a pointer-to-member operator.
        let member_operator = matches!((first, second), (b'd', b's') | (b'p', b'm'));
        if (!matches!(expression_arity(first, second), 2)
            || expression_form(first, second).is_some())
            && !member_operator
        {
            return Err(self.error(ParseErrorKind::Unsupported));
        }
        let operator_start = self.input.pos();
        self.bump(2)?;
        self.tick()?;
        let operator = self.make(
            Kind::OperatorName,
            Some(Text::Plain(spelling)),
            operator_start,
            [],
        )?;
        let mut pack = self.parse_expression()?;
        let mut init = if matches!(mode, b'L' | b'R') {
            Some(self.parse_expression()?)
        } else {
            None
        };
        // A left fold encodes the initializer before the pack.
        if matches!(mode, b'L')
            && let Some(initializer) = init.take()
        {
            init = Some(core::mem::replace(&mut pack, initializer));
        }
        let text = if matches!(mode, b'L' | b'l') {
            "fold-left"
        } else {
            "fold-right"
        };
        let mut children = self.graph.list([operator, pack]);
        if let Some(item) = init {
            self.graph.append(&mut children, item);
        }
        self.make(Kind::Expression, Some(Text::Plain(text)), start, children)
    }

    /// Parse `u <source-name> <template-arg>* E`, a vendor extended expression.
    ///
    /// `__uuidof` is the one form whose operand is encoded as a bare type
    /// (`t <type>`) or expression (`z <expression>`) instead of a template
    /// argument list.
    fn parse_vendor_expression(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.expect(b'u')?;
        self.tick()?;
        let name = self.parse_source_name()?;
        let mut children = self.graph.list([name]);
        if self.graph.node(name).text() == Some("__uuidof") {
            if self.eat(b't') {
                self.tick()?;
                let item = self.parse_type()?;
                self.graph.append(&mut children, item);
                return self.make(Kind::Expression, Some(Text::Plain("call")), start, children);
            }
            if self.eat(b'z') {
                self.tick()?;
                let item = self.parse_expression()?;
                self.graph.append(&mut children, item);
                return self.make(Kind::Expression, Some(Text::Plain("call")), start, children);
            }
        }
        while !self.eat(b'E') {
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            let item = self.parse_template_arg()?;
            self.graph.append(&mut children, item);
        }
        self.make(Kind::Expression, Some(Text::Plain("call")), start, children)
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn parse_expression_form(
        &mut self,
        start: usize,
        form: ExpressionForm,
        op: [u8; 2],
        global: bool,
    ) -> Result<NodeId, ParseError> {
        self.bump(2)?;
        self.tick()?;
        let mut operands = List::new();
        match form {
            ExpressionForm::Rethrow => {}
            ExpressionForm::Call => {
                // What is called, then the arguments.
                let callee = self.parse_expression()?; self.graph.append(&mut operands, callee);
                while !self.eat(b'E') {
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    let item = self.parse_expression()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::Conversion => {
                let item = self.parse_type()?; self.graph.append(&mut operands, item);
                if self.eat(b'_') {
                    while !self.eat(b'E') {
                        if self.peek().is_none() {
                            return Err(self.error(ParseErrorKind::UnexpectedEnd));
                        }
                        let item = self.parse_expression()?; self.graph.append(&mut operands, item);
                    }
                } else {
                    let item = self.parse_expression()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::TypeList => {
                let item = self.parse_type()?; self.graph.append(&mut operands, item);
                while !self.eat(b'E') {
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    let item = self.parse_braced_expression()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::InitializerList => {
                while !self.eat(b'E') {
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    let item = self.parse_braced_expression()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::MemberAccess
            | ExpressionForm::PointerMemberAccess
            | ExpressionForm::MemberPointer
            | ExpressionForm::PointerToMember => {
                let item = self.parse_expression()?; self.graph.append(&mut operands, item);
                let item = self.parse_expression()?; self.graph.append(&mut operands, item);
            }
            ExpressionForm::SizeofType
            | ExpressionForm::AlignofType
            | ExpressionForm::TypeidType => {
                let item = self.parse_type()?; self.graph.append(&mut operands, item);
            }
            ExpressionForm::SizeofExpr
            | ExpressionForm::AlignofExpr
            | ExpressionForm::Noexcept
            // `tw <expression>`: the thrown operand is an expression.
            | ExpressionForm::Throw
            | ExpressionForm::TypeidExpr
            | ExpressionForm::PackExpansion => {
                let item = self.parse_expression()?; self.graph.append(&mut operands, item);
            }
            ExpressionForm::Cast => {
                let item = self.parse_type()?; self.graph.append(&mut operands, item);
                let item = self.parse_expression()?; self.graph.append(&mut operands, item);
            }
            ExpressionForm::SizeofPack => {
                if self.peek() == Some(b'T') {
                    let item = self.parse_template_param()?; self.graph.append(&mut operands, item);
                } else {
                    let item = self.parse_function_param()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::SizeofPackList => {
                while !self.eat(b'E') {
                    if self.peek().is_none() {
                        return Err(self.error(ParseErrorKind::UnexpectedEnd));
                    }
                    let item = self.parse_template_arg()?; self.graph.append(&mut operands, item);
                }
            }
            ExpressionForm::Subobject => {
                let ty = self.parse_type()?;
                let expression = self.parse_expression()?;
                let [sign, digits] = self.parse_offset()?;
                while self.eat(b'_') {
                    if matches!(self.peek(), Some(b'0'..=b'9')) {
                        let _ = self.parse_number()?;
                    }
                }
                let _ = self.eat(b'p');
                self.expect(b'E')?;
                let sign = decode(sign);
                let digits = decode(digits);
                let text = Text::Join([&sign, &digits, "", ""]);
                return self.make(
                    Kind::Subobject,
                    Some(text),
                    start,
                    [ty, expression],
                );
            }
            ExpressionForm::New { array } => {
                let placement = self.parse_expression_list(b'_')?;
                let ty = self.parse_type()?;
                let inits = if self.starts_with(b"pi") {
                    self.bump(2)?;
                    self.tick()?;
                    self.parse_expression_list(b'E')?
                } else {
                    self.expect(b'E')?;
                    self.make(Kind::ParameterList, None, self.input.pos(), [])?
                };
                let text = new_expression_text("new", array, global);
                return self.make(
                    Kind::Expression,
                    Some(text),
                    start,
                    [placement, ty, inits],
                );
            }
            ExpressionForm::Delete { array } => {
                let operand = self.parse_expression()?;
                let text = new_expression_text("delete", array, global);
                return self.make(Kind::Expression, Some(text), start, [operand]);
            }
        }
        let text = match form {
            ExpressionForm::Cast => match op {
                [b'd', b'c'] => "dynamic_cast",
                [b's', b'c'] => "static_cast",
                [b'c', b'c'] => "const_cast",
                [b'r', b'c'] => "reinterpret_cast",
                _ => form.text(),
            },
            _ => form.text(),
        };
        self.make(Kind::Expression, Some(Text::Plain(text)), start, operands)
    }

    /// Parse a `terminator`-delimited list of expressions.
    fn parse_expression_list(&mut self, terminator: u8) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let mut operands = List::new();
        while !self.eat(terminator) {
            if self.peek().is_none() {
                return Err(self.error(ParseErrorKind::UnexpectedEnd));
            }
            let item = self.parse_expression()?;
            self.graph.append(&mut operands, item);
        }
        self.make(Kind::ParameterList, None, start, operands)
    }

    /// Parse a subobject's byte offset and render it.
    fn parse_offset(&mut self) -> Result<[&'a [u8]; 2], ParseError> {
        let negative = self.eat(b'n');
        let start = self.input.pos();
        if !matches!(self.peek(), Some(b'0'..=b'9')) {
            return Ok([b"", b"0"]);
        }
        let _ = self.parse_number()?;
        let digits = self.consumed(start, self.input.pos());
        Ok([if negative { b"-" } else { b"" }, digits])
    }

    /// Parse a `<braced-expression>`: an expression or a designated member
    /// initializer.
    fn parse_braced_expression(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_braced_expression_inner();
        self.leave();
        result
    }

    fn parse_braced_expression_inner(&mut self) -> Result<NodeId, ParseError> {
        if self.peek() == Some(b'd') {
            let start = self.input.pos();
            match self.peek_at(1) {
                Some(b'i') => {
                    self.bump(2)?;
                    self.tick()?;
                    let field = self.parse_source_name()?;
                    let init = self.parse_braced_expression()?;
                    return self.make(
                        Kind::Expression,
                        Some(Text::Plain("braced-field")),
                        start,
                        [field, init],
                    );
                }
                Some(b'x') => {
                    self.bump(2)?;
                    self.tick()?;
                    let index = self.parse_expression()?;
                    let init = self.parse_braced_expression()?;
                    return self.make(
                        Kind::Expression,
                        Some(Text::Plain("braced-index")),
                        start,
                        [index, init],
                    );
                }
                Some(b'X') => {
                    self.bump(2)?;
                    self.tick()?;
                    let first = self.parse_expression()?;
                    let last = self.parse_expression()?;
                    let init = self.parse_braced_expression()?;
                    return self.make(
                        Kind::Expression,
                        Some(Text::Plain("braced-range")),
                        start,
                        [first, last, init],
                    );
                }
                _ => {}
            }
        }
        self.parse_expression()
    }

    // -- unresolved names --------------------------------------------------

    /// Parse an `<unresolved-name>`: a name that is not resolved through the
    /// substitution table.
    ///
    /// `global` records a `gs` prefix, which only the `sr <level>+ E` form and
    /// the bare base form print.
    fn parse_unresolved_name(&mut self, global: bool) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        if self.at_gcc_scope() {
            return self.parse_gcc_scoped_name(start);
        }
        if self.starts_with(b"srN") {
            self.bump(3)?;
            self.tick()?;
            let mut so_far = self.parse_unresolved_type()?;
            if self.peek() == Some(b'I') {
                let arguments = self.parse_template_args()?;
                so_far = self.make(Kind::Name, None, start, [so_far, arguments])?;
            }
            while !self.eat(b'E') {
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
                let level = self.parse_simple_id()?;
                so_far = self.make(Kind::NestedName, None, start, [so_far, level])?;
            }
            let base = self.parse_base_unresolved_name()?;
            return self.make(Kind::NestedName, None, start, [so_far, base]);
        }
        if !self.starts_with(b"sr") {
            let base = self.parse_base_unresolved_name()?;
            if global {
                return self.make(Kind::GlobalName, None, start, [base]);
            }
            return Ok(base);
        }
        let scope = self.input.checkpoint();
        self.bump(2)?;
        self.tick()?;
        let so_far = if matches!(self.peek(), Some(b'0'..=b'9')) {
            let subs = self.graph.backrefs().len();
            let mut levels = 0_usize;
            let mut so_far: Option<NodeId> = None;
            loop {
                levels += 1;
                let level = self.parse_simple_id()?;
                so_far = Some(match so_far {
                    Some(prefix) => self.make(Kind::NestedName, None, start, [prefix, level])?,
                    None if global => self.make(Kind::GlobalName, None, start, [level])?,
                    None => level,
                });
                if self.peek() == Some(b'E') {
                    // `sr 1C 5value` in GCC's form: the `E` closes what encloses it.
                    if levels == 2 && !global && !self.at_base_unresolved_name(1) {
                        self.input.reset(scope);
                        self.graph.backrefs().truncate(subs);
                        return self.parse_gcc_scoped_name(start);
                    }
                    self.bump(1)?;
                    break;
                }
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
            }
            so_far.ok_or_else(|| self.error(ParseErrorKind::UnexpectedEnd))?
        } else {
            let mut so_far = self.parse_unresolved_type()?;
            if self.peek() == Some(b'I') {
                let arguments = self.parse_template_args()?;
                so_far = self.make(Kind::Name, None, start, [so_far, arguments])?;
            }
            so_far
        };
        let base = self.parse_base_unresolved_name()?;
        self.make(Kind::NestedName, None, start, [so_far, base])
    }

    /// True at a `sr` whose scope GCC encodes as a complete type.
    ///
    /// GCC keeps the older `sr <type> <unqualified-name>`: the scope is a type, with
    /// its substitutions, and no `E` ends it. A name directly in `std` (`srSt7is_same`)
    /// or a nested name that starts with a source name (`srN1A1BE`) has no other reading.
    /// Clang starts a scope with a substitution only for a template parameter or a
    /// `decltype`.
    fn at_gcc_scope(&mut self) -> bool {
        if !self.starts_with(b"sr") {
            return false;
        }
        let nested = usize::from(self.starts_with(b"srN"));
        let first = 2 + nested;
        let digit = |offset| matches!(self.peek_at(offset), Some(b'0'..=b'9'));
        let from_gcc = match self.peek_at(first) {
            Some(b'0'..=b'9') => nested == 1,
            Some(b'S') if self.peek_at(first + 1) == Some(b't') => digit(first + 2),
            Some(b'S') => self
                .substitution_at(first + 1)
                .is_some_and(|node| !matches!(node.kind(), Kind::TemplateParam | Kind::Decltype)),
            _ => false,
        };
        if nested == 1 && !from_gcc {
            self.may_be_gcc = true;
        }
        from_gcc || (nested == 1 && self.gcc_types)
    }

    /// The node that the `<seq-id> _` at `offset` refers to.
    fn substitution_at(&mut self, offset: usize) -> Option<NodeRef<'_>> {
        let mut index = 0_usize;
        for position in offset.. {
            let digit = match self.peek_at(position)? {
                b'_' if position == offset => break,
                b'_' => {
                    index = index.checked_add(1)?;
                    break;
                }
                byte @ b'0'..=b'9' => byte - b'0',
                byte @ b'A'..=b'Z' => byte - b'A' + 10,
                _ => return None,
            };
            index = index.checked_mul(36)?.checked_add(usize::from(digit))?;
        }
        let node = self.graph.backrefs().get(index).copied()?;
        Some(self.graph.node(node))
    }

    /// Parse GCC's `sr <type> <base-unresolved-name>`.
    fn parse_gcc_scoped_name(&mut self, start: usize) -> Result<NodeId, ParseError> {
        // The rest of the symbol is from GCC, too.
        self.gcc_types = true;
        self.bump(2)?;
        self.tick()?;
        let scope = self.parse_type()?;
        let base = self.parse_base_unresolved_name()?;
        self.make(Kind::NestedName, None, start, [scope, base])
    }

    /// True when a `<base-unresolved-name>` starts `offset` bytes ahead.
    fn at_base_unresolved_name(&self, offset: usize) -> bool {
        matches!(
            (self.peek_at(offset), self.peek_at(offset + 1)),
            (Some(b'0'..=b'9'), _) | (Some(b'o' | b'd'), Some(b'n'))
        )
    }

    /// Parse `<unresolved-type>`: a template parameter, a `decltype` or a
    /// substitution.
    fn parse_unresolved_type(&mut self) -> Result<NodeId, ParseError> {
        match self.peek() {
            Some(b'T') => {
                let parameter = self.parse_template_param()?;
                self.push_sub(parameter);
                Ok(parameter)
            }
            Some(b'D') if matches!(self.peek_at(1), Some(b't' | b'T')) => {
                let start = self.input.pos();
                self.bump(2)?;
                self.tick()?;
                let expression = self.parse_expression()?;
                self.expect(b'E')?;
                let node = self.make(Kind::Decltype, None, start, [expression])?;
                self.push_sub(node);
                Ok(node)
            }
            Some(b'S') => self.parse_substitution(),
            _ => Err(self.error(ParseErrorKind::Unsupported)),
        }
    }

    /// Parse a `<simple-id>`: a source name with optional template arguments.
    fn parse_simple_id(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let identifier = self.parse_source_name()?;
        let base = self.make(Kind::UnqualifiedName, None, start, [identifier])?;
        if self.peek() == Some(b'I') {
            let arguments = self.parse_template_args()?;
            return self.make(Kind::Name, None, start, [base, arguments]);
        }
        Ok(base)
    }

    /// Parse a `<base-unresolved-name>`: a simple-id, a destructor name or an
    /// operator-function-id.
    fn parse_base_unresolved_name(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        if matches!(self.peek(), Some(b'0'..=b'9')) {
            return self.parse_simple_id();
        }
        if self.starts_with(b"dn") {
            self.bump(2)?;
            self.tick()?;
            let target = if matches!(self.peek(), Some(b'0'..=b'9')) {
                self.parse_simple_id()?
            } else {
                self.parse_unresolved_type()?
            };
            return self.make(Kind::DestructorName, None, start, [target]);
        }
        if self.starts_with(b"on") {
            self.bump(2)?;
            self.tick()?;
        }
        let operator = self.parse_unqualified_name_leaf()?;
        if self.peek() == Some(b'I') {
            let arguments = self.parse_template_args()?;
            return self.make(Kind::Name, None, start, [operator, arguments]);
        }
        Ok(operator)
    }

    // -- types -------------------------------------------------------------

    fn parse_type(&mut self) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_type_inner();
        self.leave();
        result
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn parse_type_inner(&mut self) -> Result<NodeId, ParseError> {
        self.tick()?;
        let start = self.input.pos();
        let Some(byte) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        match byte {
            b'v' | b'w' | b'b' | b'c' | b'a' | b'h' | b's' | b't' | b'i' | b'j' | b'l' | b'm'
            | b'x' | b'y' | b'n' | b'o' | b'f' | b'd' | b'e' | b'g' | b'z' => {
                let name =
                    builtin_name(byte).ok_or_else(|| self.error(ParseErrorKind::Unsupported))?;
                self.bump(1)?;
                self.tick()?;
                self.make(Kind::BuiltinType, Some(Text::Plain(name)), start, [])
            }
            b'D' if matches!(self.peek_at(1), Some(b't' | b'T')) => {
                self.bump(2)?;
                self.tick()?;
                let expression = self.parse_expression()?;
                self.expect(b'E')?;
                let node = self.make(Kind::Decltype, None, start, [expression])?;
                self.push_sub(node);
                Ok(node)
            }
            b'D' if matches!(self.peek_at(1), Some(b'o' | b'O' | b'w' | b'x')) => {
                self.parse_function_type(start)
            }
            b'D' if self.peek_at(1) == Some(b'y') => {
                // `Dy <pack> <index>`: the type of a C++26 pack subscript.
                self.bump(2)?;
                self.tick()?;
                let pack = self.parse_type()?;
                let index = self.parse_expression()?;
                let node = self.make(Kind::PackIndexType, None, start, [pack, index])?;
                self.push_sub(node);
                Ok(node)
            }
            b'D' => self.parse_d_type(start),
            b'u' => {
                self.bump(1)?;
                self.tick()?;
                let identifier = self.parse_source_name()?;
                let vendor = self.make(Kind::VendorType, None, start, [identifier])?;
                if self.peek() == Some(b'I') {
                    let arguments = self.parse_template_args()?;
                    let node = self.make(Kind::Name, None, start, [vendor, arguments])?;
                    self.push_sub(node);
                    Ok(node)
                } else {
                    self.push_sub(vendor);
                    Ok(vendor)
                }
            }
            b'P' => {
                self.bump(1)?;
                self.tick()?;
                let inner = self.parse_type()?;
                let node = self.make(Kind::PointerType, None, start, [inner])?;
                self.push_sub(node);
                Ok(node)
            }
            b'C' | b'G' => {
                self.bump(1)?;
                self.tick()?;
                let inner = self.parse_type()?;
                let text = if byte == b'C' { "complex" } else { "imaginary" };
                let node = self.make(Kind::ComplexType, Some(Text::Plain(text)), start, [inner])?;
                self.push_sub(node);
                Ok(node)
            }
            b'R' => {
                self.bump(1)?;
                self.tick()?;
                let inner = self.parse_type()?;
                let node = self.make(Kind::ReferenceType, None, start, [inner])?;
                self.push_sub(node);
                Ok(node)
            }
            b'O' => {
                self.bump(1)?;
                self.tick()?;
                let inner = self.parse_type()?;
                let node = self.make(Kind::RvalueReferenceType, None, start, [inner])?;
                self.push_sub(node);
                Ok(node)
            }
            b'K' | b'V' | b'r' => {
                if self.qualifiers_start_function_type() {
                    self.parse_qualified_function_type(start)
                } else {
                    self.parse_qualified_type(start)
                }
            }
            b'U' if matches!(self.peek_at(1), Some(b'0'..=b'9')) => {
                let node = self.parse_vendor_extended_qualifier(start)?;
                self.push_sub(node);
                Ok(node)
            }
            b'U' => {
                // `Ul`/`Ut`/`Ub`: a lambda or unnamed type name.
                let node = self.parse_name()?;
                self.push_sub(node);
                Ok(node)
            }
            b'A' => self.parse_array_type(start),
            b'F' => self.parse_function_type(start),
            b'M' => self.parse_member_pointer(start),
            b'T' => {
                if matches!(self.peek_at(1), Some(b's' | b'u' | b'e')) {
                    // `Ts`/`Tu`/`Te <name>`: an elaborated type specifier.
                    let tag = match self.peek_at(1) {
                        Some(b'u') => "union",
                        Some(b'e') => "enum",
                        _ => "struct",
                    };
                    self.bump(2)?;
                    self.tick()?;
                    let name = self.parse_name()?;
                    let node =
                        self.make(Kind::ElaboratedType, Some(Text::Plain(tag)), start, [name])?;
                    self.push_sub(node);
                    return Ok(node);
                }
                let base = self.parse_template_param()?;
                if self.try_parse_template_args && self.peek() == Some(b'I') {
                    self.push_sub(base);
                    let arguments = self.parse_template_args()?;
                    let node = self.make(Kind::Name, None, start, [base, arguments])?;
                    self.push_sub(node);
                    Ok(node)
                } else {
                    self.push_sub(base);
                    Ok(base)
                }
            }
            b'S' => {
                if self.peek_at(1) == Some(b't') {
                    let node = self.parse_name()?;
                    self.push_sub(node);
                    Ok(node)
                } else {
                    let substitution = self.parse_substitution()?;
                    let module = is_module_name(self.graph.node(substitution));
                    let base = if module {
                        self.combine_module_entity(substitution, start)?
                    } else {
                        substitution
                    };
                    if self.peek() == Some(b'I') && (module || self.try_parse_template_args) {
                        let arguments = self.parse_template_args()?;
                        let node = self.make(Kind::Name, None, start, [base, arguments])?;
                        self.push_sub(node);
                        Ok(node)
                    } else {
                        Ok(base)
                    }
                }
            }
            b'N' | b'Z' | b'L' | b'W' | b'0'..=b'9' => {
                let node = self.parse_name()?;
                self.push_sub(node);
                Ok(node)
            }
            _ => Err(self.error(ParseErrorKind::Unsupported)),
        }
    }

    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn parse_d_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.expect(b'D')?;
        let Some(byte) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        match byte {
            b's' => self.builtin_d(start, "char16_t"),
            b'i' => self.builtin_d(start, "char32_t"),
            b'u' => self.builtin_d(start, "char8_t"),
            b'n' => self.builtin_d(start, "std::nullptr_t"),
            b'a' => self.builtin_d(start, "auto"),
            b'c' => self.builtin_d(start, "decltype(auto)"),
            b'h' => self.builtin_d(start, "half"),
            b'd' => self.builtin_d(start, "decimal64"),
            b'e' => self.builtin_d(start, "decimal128"),
            b'f' => self.builtin_d(start, "decimal32"),
            b'F' => {
                self.bump(1)?;
                self.tick()?;
                let digits_start = self.input.pos();
                let _width = self.parse_number()?;
                let digits_end = self.input.pos();
                let digits = self.consumed(digits_start, digits_end);
                let spelled = decode(digits);
                let text = if self.eat(b'b') {
                    Text::Plain("std::bfloat16_t")
                } else if self.eat(b'x') {
                    Text::Join(["_Float", &spelled, "x", ""])
                } else {
                    self.expect(b'_')?;
                    Text::Join(["_Float", &spelled, "", ""])
                };
                // A builtin type: compilers never write a substitution for it.
                self.make(Kind::BuiltinType, Some(text), start, [])
            }
            b'B' | b'U' => {
                self.bump(1)?;
                self.tick()?;
                let unsigned = byte == b'U' || self.eat(b'u');
                let name = if unsigned {
                    "unsigned _BitInt"
                } else {
                    "_BitInt"
                };
                if !matches!(self.peek(), Some(b'0'..=b'9')) {
                    // An instantiation-dependent size: `DB <expression> _`.
                    let size = self.parse_expression()?;
                    self.expect(b'_')?;
                    let node =
                        self.make(Kind::BuiltinType, Some(Text::Plain(name)), start, [size])?;
                    self.push_sub(node);
                    return Ok(node);
                }
                let digits_start = self.input.pos();
                let _bits = self.parse_number()?;
                let digits_end = self.input.pos();
                self.expect(b'_')?;
                let digits = self.consumed(digits_start, digits_end);
                let digits = decode(digits);
                let text = Text::Join([name, "(", &digits, ")"]);
                let node = self.make(Kind::BuiltinType, Some(text), start, [])?;
                self.push_sub(node);
                Ok(node)
            }
            b'k' | b'K' => {
                // `Dk <type-constraint>`: a constrained `auto` placeholder.
                let suffix = if byte == b'k' {
                    " auto"
                } else {
                    " decltype(auto)"
                };
                self.bump(1)?;
                self.tick()?;
                let constraint = self.parse_name()?;
                let node = self.make(
                    Kind::PostfixQualifiedType,
                    Some(Text::Plain(suffix)),
                    start,
                    [constraint],
                )?;
                self.push_sub(node);
                Ok(node)
            }
            b'v' => {
                self.bump(1)?;
                self.tick()?;
                let node = self.parse_vector_type(start)?;
                self.push_sub(node);
                Ok(node)
            }
            b'A' | b'R' => self.fixed_point_type(start, false),
            b'S' => {
                self.bump(1)?;
                self.tick()?;
                self.expect(b'D')?;
                self.fixed_point_type(start, true)
            }
            b'p' => {
                self.bump(1)?;
                self.tick()?;
                let pattern = self.parse_type()?;
                let node = self.make(Kind::Pack, Some(Text::Plain("Dp")), start, [pattern])?;
                self.push_sub(node);
                Ok(node)
            }
            _ => Err(self.error(ParseErrorKind::Unsupported)),
        }
    }

    /// Parse `Dv <dimension> _ <element>`, a vector type.
    ///
    /// The leading `Dv` is consumed by [`Self::parse_d_type`].
    fn parse_vector_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        if self.eat(b'_') {
            let element = self.parse_type()?;
            return self.make(Kind::VectorType, None, start, [element]);
        }
        if matches!(self.peek(), Some(b'1'..=b'9')) {
            let digits = self.parse_digits()?;
            self.expect(b'_')?;
            let element = self.parse_type()?;
            return self.make(
                Kind::VectorType,
                Some(Text::Bytes(digits)),
                start,
                [element],
            );
        }
        let dimension = self.parse_expression()?;
        self.expect(b'_')?;
        let element = self.parse_type()?;
        self.make(Kind::VectorType, None, start, [dimension, element])
    }

    /// Parse `U <source-name> [<template-args>] <type>`, a vendor extended type
    /// qualifier.
    ///
    /// The qualifier's type prints first and the qualifier after it. A
    /// qualifier whose name starts with `objcproto` carries an Objective-C
    /// protocol name in the rest of the source name.
    fn parse_vendor_extended_qualifier(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_vendor_extended_qualifier_inner(start);
        self.leave();
        result
    }

    fn parse_vendor_extended_qualifier_inner(
        &mut self,
        start: usize,
    ) -> Result<NodeId, ParseError> {
        self.expect(b'U')?;
        self.tick()?;
        let name = self.parse_source_name_text()?;
        if let Some(protocol) = name.strip_prefix(b"objcproto") {
            let protocol =
                decode_source_name(protocol).ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
            let inner = self.parse_vendor_extended_qualifier_target()?;
            return self.make(
                Kind::ObjCProtocolType,
                Some(Text::Bytes(protocol)),
                start,
                [inner],
            );
        }
        let arguments = if self.peek() == Some(b'I') {
            Some(self.parse_template_args()?)
        } else {
            None
        };
        let inner = self.parse_vendor_extended_qualifier_target()?;
        let mut children = self.graph.list([inner]);
        if let Some(item) = arguments {
            self.graph.append(&mut children, item);
        }
        self.make(
            Kind::VendorExtQualifier,
            Some(Text::Bytes(name)),
            start,
            children,
        )
    }

    /// Parse the type a vendor extended qualifier applies to.
    ///
    /// The whole `U ...` chain records one substitution slot, taken by the
    /// enclosing type production, so the target is parsed without one.
    fn parse_vendor_extended_qualifier_target(&mut self) -> Result<NodeId, ParseError> {
        match self.peek() {
            Some(b'K' | b'V' | b'r') => {
                let start = self.input.pos();
                if self.qualifiers_start_function_type() {
                    return self.parse_qualified_function_type(start);
                }
                self.parse_qualified_type_node(start)
            }
            Some(b'U') => self.parse_vendor_extended_qualifier(self.input.pos()),
            _ => self.parse_type(),
        }
    }

    /// Parse the `A`/`R` part of a `DA...`/`DR...` fixed-point type.
    ///
    /// The leading `D` is consumed by [`Self::parse_d_type`]; `DS` consumes its
    /// own `D` before calling this.
    fn fixed_point_type(&mut self, start: usize, saturated: bool) -> Result<NodeId, ParseError> {
        let Some(kind_byte) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        let kind = match kind_byte {
            b'A' => "_Accum",
            b'R' => "_Fract",
            _ => return Err(self.error(ParseErrorKind::Unsupported)),
        };
        self.bump(1)?;
        self.tick()?;
        let Some(size_byte) = self.peek() else {
            return Err(self.error(ParseErrorKind::UnexpectedEnd));
        };
        let size = match size_byte {
            b's' => "short ",
            b't' => "unsigned short ",
            b'i' => "",
            b'j' => "unsigned ",
            b'l' => "long ",
            b'm' => "unsigned long ",
            _ => return Err(self.error(ParseErrorKind::Unsupported)),
        };
        self.bump(1)?;
        self.tick()?;
        let saturated = if saturated { "_Sat " } else { "" };
        let text = Text::Join([saturated, size, kind, ""]);
        self.make(Kind::BuiltinType, Some(text), start, [])
    }

    fn builtin_d(&mut self, start: usize, name: &'static str) -> Result<NodeId, ParseError> {
        self.bump(1)?;
        self.tick()?;
        self.make(Kind::BuiltinType, Some(Text::Plain(name)), start, [])
    }

    fn parse_qualified_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let node = self.parse_qualified_type_node(start)?;
        self.push_sub(node);
        Ok(node)
    }

    /// Parse `<qualifiers> <type>` without taking a substitution slot.
    ///
    /// A vendor extended qualifier's target is parsed this way: the whole
    /// qualified chain takes the single slot the enclosing type production
    /// records.
    fn parse_qualified_type_node(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let mut restrict = false;
        let mut volatile = false;
        let mut const_ = false;
        if self.eat(b'r') {
            restrict = true;
        }
        if self.eat(b'V') {
            volatile = true;
        }
        if self.eat(b'K') {
            const_ = true;
        }
        if !restrict && !volatile && !const_ {
            return Err(self.error(ParseErrorKind::Invalid));
        }
        let inner = self.parse_type()?;
        let text = qualifier_text(const_, volatile, restrict);
        self.make(Kind::QualifiedType, Some(Text::Plain(text)), start, [inner])
    }

    /// True when the CV-qualifiers at the cursor belong to a function type.
    ///
    /// `K F...`, `V F...` and `r F...` are a cv-qualified function type, not a
    /// qualified wrapper around one, and the qualifiers may precede an
    /// exception specification (`K Do F...`). The two forms print the same but
    /// take one substitution slot in the reference demangler, so the parser
    /// must not count the inner function type separately.
    fn qualifiers_start_function_type(&self) -> bool {
        let mut offset = 0;
        if self.peek_at(offset) == Some(b'r') {
            offset += 1;
        }
        if self.peek_at(offset) == Some(b'V') {
            offset += 1;
        }
        if self.peek_at(offset) == Some(b'K') {
            offset += 1;
        }
        match self.peek_at(offset) {
            Some(b'F') => true,
            Some(b'D') => matches!(self.peek_at(offset + 1), Some(b'o' | b'O' | b'w' | b'x')),
            _ => false,
        }
    }

    fn parse_qualified_function_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let mut restrict = false;
        let mut volatile = false;
        let mut const_ = false;
        if self.eat(b'r') {
            restrict = true;
        }
        if self.eat(b'V') {
            volatile = true;
        }
        if self.eat(b'K') {
            const_ = true;
        }
        let function = self.parse_function_type_node(start)?;
        let text = qualifier_text(const_, volatile, restrict);
        let node = self.make(
            Kind::QualifiedType,
            Some(Text::Plain(text)),
            start,
            [function],
        )?;
        self.push_sub(node);
        Ok(node)
    }

    fn parse_array_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.expect(b'A')?;
        if self.eat(b'_') {
            let element = self.parse_type()?;
            let node = self.make(Kind::ArrayType, None, start, [element])?;
            self.push_sub(node);
            return Ok(node);
        }
        if matches!(self.peek(), Some(b'0'..=b'9')) {
            let digits = self.parse_digits()?;
            self.expect(b'_')?;
            let element = self.parse_type()?;
            let node = self.make(Kind::ArrayType, Some(Text::Bytes(digits)), start, [element])?;
            self.push_sub(node);
            return Ok(node);
        }
        // A dependent bound: `A <expression> _ <type>`.
        let bound = self.parse_expression()?;
        self.expect(b'_')?;
        let element = self.parse_type()?;
        let node = self.make(Kind::ArrayType, None, start, [bound, element])?;
        self.push_sub(node);
        Ok(node)
    }

    fn parse_function_type(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let node = self.parse_function_type_node(start)?;
        self.push_sub(node);
        Ok(node)
    }

    /// Parse the function type itself without adding it to the substitution
    /// table; the caller decides which node takes the slot.
    ///
    /// The production is `[<exception-spec>] [Dx] F [Y] <return> <params>
    /// [R|O] E`; the cv-qualifiers that may precede it are parsed by the
    /// caller.
    fn parse_function_type_node(&mut self, start: usize) -> Result<NodeId, ParseError> {
        let exception_spec = self.parse_exception_spec(start)?;
        if self.starts_with(b"Dx") {
            // A transaction-safe function type.
            self.bump(2)?;
            self.tick()?;
        }
        self.expect(b'F')?;
        let extern_c = self.eat(b'Y');
        let return_type = self.parse_type()?;
        let parameters = self.parse_function_parameters()?;
        let ref_qualifier = if self.peek() == Some(b'R') && self.peek_at(1) == Some(b'E') {
            self.bump(1)?;
            self.tick()?;
            Some("&")
        } else if self.peek() == Some(b'O') && self.peek_at(1) == Some(b'E') {
            self.bump(1)?;
            self.tick()?;
            Some("&&")
        } else {
            None
        };
        self.expect(b'E')?;
        let text = match (extern_c, ref_qualifier) {
            (false, None) => None,
            (true, None) => Some(Text::Plain("extern \"C\"")),
            (false, Some(qualifier)) => Some(Text::Plain(qualifier)),
            (true, Some(qualifier)) => Some(Text::Join(["extern \"C\" ", qualifier, "", ""])),
        };
        let mut children = self.graph.list([return_type, parameters]);
        if let Some(item) = exception_spec {
            self.graph.append(&mut children, item);
        }
        self.make(Kind::FunctionType, text, start, children)
    }

    /// Parse an optional function type exception specification.
    ///
    /// `Do` is a plain `noexcept`, `DO <expression> E` carries its operand and
    /// `Dw <type>* E` lists the thrown types.
    fn parse_exception_spec(&mut self, start: usize) -> Result<Option<NodeId>, ParseError> {
        if self.starts_with(b"Do") {
            self.bump(2)?;
            self.tick()?;
            return Ok(Some(self.make(
                Kind::ExceptionSpec,
                Some(Text::Plain("noexcept")),
                start,
                [],
            )?));
        }
        if self.starts_with(b"DO") {
            self.bump(2)?;
            self.tick()?;
            let operand = self.parse_expression()?;
            self.expect(b'E')?;
            return Ok(Some(self.make(
                Kind::ExceptionSpec,
                Some(Text::Plain("noexcept")),
                start,
                [operand],
            )?));
        }
        if self.starts_with(b"Dw") {
            self.bump(2)?;
            self.tick()?;
            let mut types = List::new();
            while !self.eat(b'E') {
                if self.peek().is_none() {
                    return Err(self.error(ParseErrorKind::UnexpectedEnd));
                }
                let item = self.parse_type()?;
                self.graph.append(&mut types, item);
            }
            return Ok(Some(self.make(
                Kind::ExceptionSpec,
                Some(Text::Plain("throw")),
                start,
                types,
            )?));
        }
        Ok(None)
    }

    fn parse_function_parameters(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        let mut parameters = List::new();
        if self.peek() == Some(b'v') && self.void_parameter_ends_function_type() {
            self.bump(1)?;
            self.tick()?;
        } else {
            while !self.at_function_type_end() {
                let ty = self.parse_type()?;
                let item = self.make_parameter(ty)?;
                self.graph.append(&mut parameters, item);
            }
        }
        self.make(Kind::ParameterList, None, start, parameters)
    }

    fn void_parameter_ends_function_type(&self) -> bool {
        match self.peek_at(1) {
            Some(b'E') => true,
            Some(b'R' | b'O') => self.peek_at(2) == Some(b'E'),
            _ => false,
        }
    }

    fn at_function_type_end(&self) -> bool {
        self.peek().is_none()
            || self.peek() == Some(b'E')
            || (matches!(self.peek(), Some(b'R' | b'O')) && self.peek_at(1) == Some(b'E'))
    }

    fn parse_member_pointer(&mut self, start: usize) -> Result<NodeId, ParseError> {
        self.expect(b'M')?;
        let class = self.parse_type()?;
        let member = self.parse_type()?;
        let node = self.make(Kind::MemberPointerType, None, start, [class, member])?;
        self.push_sub(node);
        Ok(node)
    }

    fn parse_template_param(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.pos();
        self.expect(b'T')?;
        if self.eat(b'L') {
            // `TL <level> _ <index> _`: the level is not modelled, only kept in
            // the text.
            self.tick()?;
            let _level = self.parse_number()?;
            self.expect(b'_')?;
        }
        if !self.eat(b'_') {
            let _number = self.parse_number()?;
            self.expect(b'_')?;
        }
        if self.incomplete_template_params {
            // Print the encoded numbering without its trailing `_`, matching
            // the reference demangler's placeholder for an untracked level.
            let text = self.consumed(start, self.input.pos() - 1);
            return self.make(Kind::Identifier, Some(Text::Bytes(text)), start, []);
        }
        let text = self.consumed(start, self.input.pos());
        self.make(Kind::TemplateParam, Some(Text::Bytes(text)), start, [])
    }

    fn parse_number(&mut self) -> Result<usize, ParseError> {
        let mut value = 0_usize;
        let mut any = false;
        while let Some(byte @ b'0'..=b'9') = self.peek() {
            let digit = usize::from(byte - b'0');
            value = value
                .checked_mul(10)
                .and_then(|current| current.checked_add(digit))
                .ok_or_else(|| self.error(ParseErrorKind::Invalid))?;
            self.bump(1)?;
            self.tick()?;
            any = true;
        }
        if any {
            Ok(value)
        } else {
            Err(self.error(ParseErrorKind::Invalid))
        }
    }

    /// Parse a decimal number and return its digits as written.
    fn parse_digits(&mut self) -> Result<&'a [u8], ParseError> {
        let start = self.input.pos();
        let _ = self.parse_number()?;
        Ok(self.consumed(start, self.input.pos()))
    }
}

/// Non-operator expression forms.
///
/// Each one has its own operand grammar; the generic operator table handles the
/// rest.
#[derive(Clone, Copy)]
enum ExpressionForm {
    Call,
    Conversion,
    TypeList,
    InitializerList,
    MemberAccess,
    PointerMemberAccess,
    MemberPointer,
    PointerToMember,
    SizeofType,
    SizeofExpr,
    AlignofType,
    AlignofExpr,
    Noexcept,
    Throw,
    Rethrow,
    TypeidType,
    TypeidExpr,
    Cast,
    PackExpansion,
    SizeofPack,
    SizeofPackList,
    Subobject,
    New { array: bool },
    Delete { array: bool },
}

impl ExpressionForm {
    /// The `text` of the [`Kind::Expression`] node this form produces.
    const fn text(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Conversion => "conversion",
            Self::TypeList => "type-list",
            Self::InitializerList => "initializer-list",
            Self::MemberAccess => "member",
            Self::PointerMemberAccess => "pointer-member",
            Self::MemberPointer => "member-pointer",
            Self::PointerToMember => "pointer-to-member",
            Self::SizeofType | Self::SizeofExpr => "sizeof",
            Self::AlignofType | Self::AlignofExpr => "alignof",
            Self::Noexcept => "noexcept",
            Self::Throw | Self::Rethrow => "throw",
            Self::TypeidType | Self::TypeidExpr => "typeid",
            Self::Cast => "cast",
            Self::PackExpansion => "pack",
            Self::SizeofPack => "sizeof-pack",
            Self::SizeofPackList => "sizeof-pack-list",
            Self::Subobject => "subobject",
            // The new and delete forms carry their own text.
            Self::New { .. } | Self::Delete { .. } => "",
        }
    }
}

/// The text of a new or delete expression, including the global qualifier.
const fn new_expression_text(keyword: &'static str, array: bool, global: bool) -> Text<'static> {
    let scope = if global { "::" } else { "" };
    let brackets = if array { "[]" } else { "" };
    Text::Join([scope, keyword, brackets, ""])
}

/// The call offset of a thunk.
enum CallOffset {
    /// A fixed offset.
    Fixed(i64),
    /// An offset read from the virtual table.
    Virtual(i64, i64),
}

impl fmt::Display for CallOffset {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed(value) => write!(f, "offset({value})"),
            Self::Virtual(first, second) => write!(f, "virtual offset({first}, {second})"),
        }
    }
}

/// The expression form for a two-letter code, if it is not a plain operator.
const fn expression_form(first: u8, second: u8) -> Option<ExpressionForm> {
    Some(match (first, second) {
        (b'c', b'l') => ExpressionForm::Call,
        (b'c', b'v') => ExpressionForm::Conversion,
        (b't', b'l') => ExpressionForm::TypeList,
        (b'i', b'l') => ExpressionForm::InitializerList,
        (b'd', b't') => ExpressionForm::MemberAccess,
        (b'p', b't') => ExpressionForm::PointerMemberAccess,
        (b'd', b's') => ExpressionForm::MemberPointer,
        (b'p', b'm') => ExpressionForm::PointerToMember,
        (b's', b't') => ExpressionForm::SizeofType,
        (b's', b'z') => ExpressionForm::SizeofExpr,
        (b'a', b't') => ExpressionForm::AlignofType,
        (b'a', b'z') => ExpressionForm::AlignofExpr,
        (b'n', b'x') => ExpressionForm::Noexcept,
        (b't', b'w') => ExpressionForm::Throw,
        (b't', b'r') => ExpressionForm::Rethrow,
        (b't', b'i') => ExpressionForm::TypeidType,
        (b't', b'e') => ExpressionForm::TypeidExpr,
        (b'd' | b's' | b'c' | b'r', b'c') => ExpressionForm::Cast,
        (b's', b'p') => ExpressionForm::PackExpansion,
        (b's', b'Z') => ExpressionForm::SizeofPack,
        (b's', b'P') => ExpressionForm::SizeofPackList,
        (b's', b'o') => ExpressionForm::Subobject,
        (b'n', b'w') => ExpressionForm::New { array: false },
        (b'n', b'a') => ExpressionForm::New { array: true },
        (b'd', b'l') => ExpressionForm::Delete { array: false },
        (b'd', b'a') => ExpressionForm::Delete { array: true },
        _ => return None,
    })
}

/// Spell an Itanium `<operator-name>` code.
///
/// The caller has already read both bytes, so an unknown pair simply has no
/// spelling.
#[expect(clippy::match_same_arms, reason = "one arm per Itanium operator code")]
const fn operator_code_spelling(first: u8, second: u8) -> Option<&'static str> {
    Some(match (first, second) {
        (b'n', b'w') => "operator new",
        (b'n', b'a') => "operator new[]",
        (b'd', b'l') => "operator delete",
        (b'd', b'a') => "operator delete[]",
        (b'p', b's') => "operator+",
        (b'n', b'g') => "operator-",
        (b'a', b'd') => "operator&",
        (b'd', b'e') => "operator*",
        (b'd', b's') => "operator.*",
        (b'c', b'o') => "operator~",
        (b'p', b'l') => "operator+",
        (b'm', b'i') => "operator-",
        (b'm', b'l') => "operator*",
        (b'd', b'v') => "operator/",
        (b'r', b'm') => "operator%",
        (b'a', b'n') => "operator&",
        (b'o', b'r') => "operator|",
        (b'e', b'o') => "operator^",
        (b'a', b'S') => "operator=",
        (b'p', b'L') => "operator+=",
        (b'm', b'I') => "operator-=",
        (b'm', b'L') => "operator*=",
        (b'd', b'V') => "operator/=",
        (b'r', b'M') => "operator%=",
        (b'a', b'N') => "operator&=",
        (b'o', b'R') => "operator|=",
        (b'e', b'O') => "operator^=",
        (b'l', b's') => "operator<<",
        (b'r', b's') => "operator>>",
        (b'l', b'S') => "operator<<=",
        (b'r', b'S') => "operator>>=",
        (b'e', b'q') => "operator==",
        (b'n', b'e') => "operator!=",
        (b'l', b't') => "operator<",
        (b'g', b't') => "operator>",
        (b'l', b'e') => "operator<=",
        (b'g', b'e') => "operator>=",
        (b's', b's') => "operator<=>",
        (b'n', b't') => "operator!",
        (b'a', b'a') => "operator&&",
        (b'o', b'o') => "operator||",
        (b'p', b'p') => "operator++",
        (b'm', b'm') => "operator--",
        (b'c', b'm') => "operator,",
        (b'p', b'm') => "operator->*",
        (b'p', b't') => "operator->",
        (b'c', b'l') => "operator()",
        (b'i', b'x') => "operator[]",
        (b'q', b'u') => "operator?",
        (b's', b't') => "operator sizeof",
        (b's', b'z') => "operator sizeof...",
        (b'a', b't') => "operator alignof",
        (b'a', b'z') => "operator alignof...",
        (b'n', b'x') => "operator noexcept",
        (b'a', b'w') => "operator co_await",
        _ => return None,
    })
}

/// Number of operands an expression operator takes.
const fn expression_arity(first: u8, second: u8) -> u8 {
    match (first, second) {
        (b'q', b'u') => 3,
        (b'p', b's' | b'p')
        | (b'n', b'g' | b't' | b'w' | b'a')
        | (b'a', b'd')
        | (b'd', b'e' | b'l' | b'a')
        | (b'c', b'o')
        | (b'm', b'm') => 1,
        _ => 2,
    }
}

/// True when the two bytes start a `<template-param-decl>`.
///
/// The declaration keywords (`Ty`, `Tn`, `Tk`, `Tt`, `Tp`) are disjoint from
/// the template parameter reference forms (`T_`, `T0_`, `TL1_`).
fn is_template_param_decl(first: Option<u8>, second: Option<u8>) -> bool {
    first == Some(b'T') && matches!(second, Some(b'y' | b'n' | b'k' | b't' | b'p'))
}

/// Decode a `<source-name>` from an identifier that is already in hand.
///
/// The Objective-C protocol extension packs a length-prefixed protocol name
/// into the tail of the qualifier's own source name.
fn decode_source_name(text: &[u8]) -> Option<&[u8]> {
    let digits = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits == 0 {
        return None;
    }
    let length = parse_decimal(text.get(..digits)?)?;
    let end = digits.checked_add(length)?;
    let body = text.get(digits..end)?;
    (end == text.len() && !body.is_empty()).then_some(body)
}

/// Parse a decimal number from an identifier slice.
fn parse_decimal(text: &[u8]) -> Option<usize> {
    let mut value = 0_usize;
    for &byte in text {
        let digit = byte.checked_sub(b'0').filter(|digit| *digit < 10)?;
        value = value.checked_mul(10)?.checked_add(usize::from(digit))?;
    }
    Some(value)
}

/// Builtin type names for the single-letter codes.
const fn builtin_name(byte: u8) -> Option<&'static str> {
    Some(match byte {
        b'v' => "void",
        b'w' => "wchar_t",
        b'b' => "bool",
        b'c' => "char",
        b'a' => "signed char",
        b'h' => "unsigned char",
        b's' => "short",
        b't' => "unsigned short",
        b'i' => "int",
        b'j' => "unsigned int",
        b'l' => "long",
        b'm' => "unsigned long",
        b'x' => "long long",
        b'y' => "unsigned long long",
        b'n' => "__int128",
        b'o' => "unsigned __int128",
        b'f' => "float",
        b'd' => "double",
        b'e' => "long double",
        b'g' => "__float128",
        b'z' => "...",
        _ => return None,
    })
}

/// Canonical cv-qualifier string.
const fn qualifier_text(const_: bool, volatile: bool, restrict: bool) -> &'static str {
    match (const_, volatile, restrict) {
        (true, false, false) => "const",
        (false, true, false) => "volatile",
        (false, false, true) => "restrict",
        (true, true, false) => "const volatile",
        (true, false, true) => "const restrict",
        (false, true, true) => "volatile restrict",
        (true, true, true) => "const volatile restrict",
        (false, false, false) => "",
    }
}

/// Canonical nested-name qualifier string, including a ref-qualifier.
const fn name_qualifier_text<'a>(
    const_: bool,
    volatile: bool,
    restrict: bool,
    ref_qual: u8,
) -> Option<Text<'a>> {
    let base = qualifier_text(const_, volatile, restrict);
    match (base.is_empty(), ref_qual) {
        (true, 0) => None,
        (false, 0) => Some(Text::Plain(base)),
        (true, 1) => Some(Text::Plain("&")),
        (true, _) => Some(Text::Plain("&&")),
        (false, 1) => Some(Text::Join([base, " &", "", ""])),
        (false, _) => Some(Text::Join([base, " &&", "", ""])),
    }
}

/// True for a vendor qualifier chain, which qualifies the name after it.
///
/// `W3FOO` is a single qualifier and `W3FOOW3BAR` a chain of two; both are
/// module names, and a substitution may refer to either.
fn is_module_name(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::VendorQualifier => true,
        Kind::NestedName => node.children().iter().all(is_module_name),
        _ => false,
    }
}

/// True when a name's final component is a template-id.
fn name_ends_with_template(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::Name => true,
        Kind::NestedName | Kind::LocalName => {
            node.children().last().is_some_and(name_ends_with_template)
        }
        _ => false,
    }
}

/// True when a name's final component is a conversion operator.
///
/// A conversion operator's result type is encoded in the name, so a templated
/// conversion operator does not also encode a return type.
fn name_ends_with_conversion_operator(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::OperatorName => node.text() == Some("operator") && node.child_count() == 1,
        Kind::Name | Kind::AbiTag => node
            .child(0)
            .is_some_and(|base| name_ends_with_conversion_operator(base)),
        Kind::NestedName | Kind::LocalName => node
            .children()
            .last()
            .is_some_and(name_ends_with_conversion_operator),
        _ => false,
    }
}

/// True when a name's final component is a constructor or destructor.
fn name_ends_with_ctor(node: NodeRef<'_>) -> bool {
    match node.kind() {
        Kind::CtorDtorName => true,
        Kind::NestedName | Kind::LocalName => {
            node.children().last().is_some_and(name_ends_with_ctor)
        }
        Kind::Name | Kind::UnqualifiedName | Kind::AbiTag => {
            node.child(0).is_some_and(|base| name_ends_with_ctor(base))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
