//! Bounded parser for D ABI symbol names.
//!
//! The grammar is the D ABI name-mangling grammar. The parser matches bytes,
//! so a symbol never has to be UTF-8, and it rejects every production it does
//! not implement instead of guessing. Position, depth and work live in the
//! shared [`Cursor`], so the input, nesting and work budgets are metered in one
//! place; the node budget stays here because the AST is built here. Back
//! references re-scan an earlier part of the input, which the work budget
//! bounds separately from the input length. The four limits are resolved from
//! one [`crate::Budget`] before the parse starts, so they are runtime values
//! clamped to this backend's hard ceilings.

use super::Ast;
use super::node::{
    Attribute, CharWidth, Convention, IntegerSuffix, Kind, Modifier, NodeData, ParameterKind,
    ParameterPrefix, ParseLimits, Pool, Primitive, Storage, StringWidth, Tree, Variadic,
};
use crate::arena::{List, Loan, Mark, NodeId};
use crate::parse::{Cursor, State};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// Parse a D symbol from raw bytes with one parse's resolved limits, in memory
/// from `pool` when there is one.
pub fn parse_bytes<'a>(
    symbol: &'a [u8],
    limits: ParseLimits,
    pool: Option<&Pool>,
) -> Result<Ast<'a>, ParseError> {
    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;

    // A Mach-O symbol carries one leading underscore before the ABI prefix.
    let mut base = if symbol.starts_with(b"__D") {
        1
    } else if symbol.starts_with(b"_D") {
        0
    } else {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    };

    if symbol.get(base..) == Some(b"_Dmain") {
        let mut tree = Tree::begin(symbol, pool);
        let root = tree.leaf(Kind::Main, NodeData::None);
        return Ok(Ast { tree, root });
    }

    // A this-adjusting thunk is named `_DThn<offset>_` followed by the mangled
    // symbol it thunks to; the wrapper does not change the name.
    let mut start = base + 2;
    if symbol.get(start..start + 3) == Some(b"Thn") {
        let digits_start = start + 3;
        let mut index = digits_start;
        while symbol.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
        }
        if index > digits_start && symbol.get(index) == Some(&b'_') {
            start = index + 1;
        }
    } else if let Some(rest) = symbol
        .get(start..)
        .and_then(|rest| rest.strip_prefix(b"Ti"))
    {
        // GDC's thunk is named `_DTi<offset>` followed by the whole symbol.
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if digits > 0 && rest.get(digits..digits + 2) == Some(b"_D") {
            base = start + 2 + digits;
            start = base + 2;
        }
    }

    cursor.seek(start)?;
    let mut loan = Loan::new(pool);
    loan.scratch.clear();
    let mut parser = Parser {
        cursor,
        tree: Tree::begin(symbol, pool),
        loan,
        base,
        nodes: 0,
        max_nodes: limits.nodes,
        expanded_visits: 0,
        expanded_bytes: 0,
        max_expansion_visits: limits.expansion_visits,
        max_expansion_bytes: limits.expansion_bytes,
        last_backref: symbol.len() - base,
    };

    let mut root = parser.parse_mangle()?;
    if parser.peek() == Some(b'.') {
        root = parser.parse_dot_suffix(root)?;
    }
    if !parser.cursor.remaining().is_empty() {
        return Err(parser.invalid());
    }
    Ok(Ast {
        tree: parser.tree,
        root,
    })
}

/// A parsed qualified name.
#[derive(Clone, Copy)]
struct Qualified {
    node: NodeId,
    /// Its last signature was a back reference to a complete function type,
    /// whose return type is therefore already part of the encoded symbol and no
    /// trailing type follows it.
    complete: bool,
}

/// A function signature encoded directly after a name.
#[derive(Clone, Copy)]
struct Signature {
    call: NodeData,
    params: List,
    modifiers: List,
    /// As [`Qualified::complete`].
    complete: bool,
}

/// A function type whose node is not built yet.
#[derive(Clone, Copy)]
struct FunctionType {
    call: NodeData,
    ret: NodeId,
    params: List,
    attributes: List,
}

/// Mutable state for one parse.
struct Parser<'a, 's> {
    cursor: Cursor<'a, 's>,
    tree: Tree<'a>,
    loan: Loan<Storage>,
    /// Absolute index of the `_D` prefix; back references are relative to it.
    base: usize,
    nodes: usize,
    /// The node allowance of this parse, already clamped to `HARD_NODES`.
    max_nodes: usize,
    expanded_visits: usize,
    expanded_bytes: usize,
    max_expansion_visits: usize,
    max_expansion_bytes: usize,
    /// Relative position of the innermost type back reference.
    last_backref: usize,
}

/// The cursor-backed primitives the grammar is written against.
///
/// Each one forwards to the shared cursor and maps the shared failure to the
/// crate's [`ParseError`], so the grammar below reads exactly as it did when the
/// position, depth and work counters were private fields.
impl<'a> Parser<'a, '_> {
    /// A malformed-input error at the current position.
    fn invalid(&self) -> ParseError {
        self.cursor.invalid()
    }

    /// A budget error of `kind` at the current position.
    fn budget(&self, kind: BudgetKind) -> ParseError {
        self.cursor.budget(kind)
    }

    const fn pos(&self) -> usize {
        self.cursor.pos()
    }

    const fn input_len(&self) -> usize {
        self.cursor.input_len()
    }

    fn peek(&self) -> Option<u8> {
        self.cursor.peek()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.cursor.peek_at(offset)
    }

    fn starts_with(&self, tag: &[u8]) -> bool {
        self.cursor.starts_with(tag)
    }

    fn starts_with_at(&self, pos: usize, tag: &[u8]) -> bool {
        self.cursor.starts_with_at(pos, tag)
    }

    /// The byte at the absolute position `pos`, which may lie behind the
    /// cursor when a back reference is resolved.
    fn byte_at(&self, pos: usize) -> Option<u8> {
        self.cursor.byte_at(pos)
    }

    /// The bytes in `start..end`, which may lie behind the cursor.
    fn bytes(&self, start: usize, end: usize) -> &'a [u8] {
        self.cursor.bytes_between(start, end).unwrap_or(&[])
    }

    fn charge(&mut self, units: usize) -> Result<(), ParseError> {
        self.cursor.charge(units).map_err(ParseError::from)
    }

    fn seek(&mut self, pos: usize) -> Result<(), ParseError> {
        self.cursor.seek(pos).map_err(ParseError::from)
    }

    fn advance(&mut self, len: usize) -> Result<(), ParseError> {
        self.cursor
            .advance(len)
            .map_err(ParseError::from)
            .map(|_| ())
    }

    fn take(&mut self, len: usize) -> Result<&'a [u8], ParseError> {
        let start = self.pos();
        self.advance(len)?;
        Ok(self.bytes(start, self.pos()))
    }

    fn enter(&mut self) -> Result<(), ParseError> {
        self.cursor.enter().map_err(ParseError::from)
    }

    const fn leave(&mut self) {
        self.cursor.leave();
    }

    /// Remember what is built so far.
    const fn mark(&self) -> Mark {
        self.tree.arena().mark(&self.loan.scratch)
    }

    /// Forget what was built since `mark`.
    fn rewind(&mut self, mark: Mark) {
        self.tree.arena_mut().rewind(&mut self.loan.scratch, mark);
    }

    fn append(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.append(list, node);
    }

    /// Build a node with neither text nor payload.
    fn parent(&mut self, kind: Kind, children: impl IntoIterator<Item = NodeId>) -> NodeId {
        self.tree.parent(kind, NodeData::None, children)
    }

    /// Build a node over `list`.
    fn list(&mut self, kind: Kind, list: List) -> NodeId {
        let children = self.loan.scratch.iter(list);
        self.tree.parent(kind, NodeData::None, children)
    }

    /// Build a node over `first` and the elements of each of `lists`.
    fn function(&mut self, kind: Kind, call: NodeData, first: NodeId, lists: [List; 2]) -> NodeId {
        let links = &self.loan.scratch;
        let rest = lists.into_iter().flat_map(|list| links.iter(list));
        self.tree
            .parent(kind, call, core::iter::once(first).chain(rest))
    }

    /// Charge one node of the grammar.
    fn node(&mut self) -> Result<(), ParseError> {
        self.nodes = self.nodes.saturating_add(1);
        if self.nodes > self.max_nodes {
            return Err(self.budget(BudgetKind::Nodes));
        }
        Ok(())
    }

    /// Charge one back-reference expansion. `nodes` is the number of AST nodes
    /// the expansion produced and `bytes` the source range it re-read.
    fn expansion(&mut self, nodes: usize, bytes: usize) -> Result<(), ParseError> {
        self.expanded_visits = self.expanded_visits.saturating_add(nodes.max(1));
        self.expanded_bytes = self.expanded_bytes.saturating_add(bytes);
        if self.expanded_visits > self.max_expansion_visits {
            return Err(self.budget(BudgetKind::ExpansionVisits));
        }
        if self.expanded_bytes > self.max_expansion_bytes {
            return Err(self.budget(BudgetKind::ExpansionBytes));
        }
        Ok(())
    }

    /// Parse `_D QualifiedName Type` and require the whole input.
    fn parse_mangle(&mut self) -> Result<NodeId, ParseError> {
        let symbol = self.parse_qualified(Kind::QualifiedName)?;
        let internal = self.peek() == Some(b'Z');
        self.parse_symbol_tail(symbol)?;
        Ok(if internal {
            self.parent(Kind::Internal, [symbol.node])
        } else {
            symbol.node
        })
    }

    /// Parse what GCC or LLVM adds to a name: `.5` for a local symbol, or `.cold` and
    /// `.part.0` for a part or a copy of a function.
    fn parse_dot_suffix(&mut self, symbol: NodeId) -> Result<NodeId, ParseError> {
        let words = self.cursor.remaining();
        let is_word = |word: &[u8]| {
            !word.is_empty()
                && word
                    .iter()
                    .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        };
        if !words
            .get(1..)
            .unwrap_or_default()
            .split(|byte| *byte == b'.')
            .all(is_word)
        {
            return Err(self.invalid());
        }
        let text = self.take(words.len())?;
        let text = self.tree.text(Kind::Identifier, NodeData::None, text);
        Ok(self.parent(Kind::DotSuffix, [symbol, text]))
    }

    /// Consume the `Type` (or `Z`) that terminates a symbol.
    ///
    /// A signature that came from a back reference already carries the return
    /// type of the referenced function type, so nothing follows it.
    fn parse_symbol_tail(&mut self, symbol: Qualified) -> Result<(), ParseError> {
        if self.peek() == Some(b'Z') {
            self.advance(1)?;
            return Ok(());
        }
        if symbol.complete {
            return Ok(());
        }
        // The type is only checked: it is not part of the readable name.
        let mark = self.mark();
        let _ = self.parse_type()?;
        self.rewind(mark);
        Ok(())
    }

    /// Parse a nested `_D QualifiedName Type` without requiring the end.
    fn parse_nested_mangle(&mut self, start: usize, kind: Kind) -> Result<NodeId, ParseError> {
        if !self.starts_with_at(start, b"_D") {
            return Err(self.invalid());
        }
        self.seek(start + 2)?;
        let symbol = self.parse_qualified(kind)?;
        self.parse_symbol_tail(symbol)?;
        Ok(symbol.node)
    }

    /// Parse a qualified name into a node of `kind`.
    fn parse_qualified(&mut self, kind: Kind) -> Result<Qualified, ParseError> {
        self.enter()?;
        let result = self.parse_qualified_inner(kind);
        self.leave();
        result
    }

    fn parse_qualified_inner(&mut self, kind: Kind) -> Result<Qualified, ParseError> {
        let mut components = List::new();
        let mut complete = false;
        // A phrase-prepending special (`initializer for `, …) transforms the
        // whole qualified name, so it is only meaningful as the final
        // component and cannot carry a function signature.
        let mut prepended = false;
        let mut misplaced = false;
        loop {
            if self.peek() == Some(b'0') {
                // Anonymous symbols are skipped without creating a component.
                while self.peek() == Some(b'0') {
                    self.advance(1)?;
                }
            } else {
                let name = self.parse_identifier()?;
                let signature = self.parse_optional_function_sig();
                self.node()?;
                misplaced |= prepended;
                prepended = is_prepend(self.tree.kind(name));
                misplaced |= prepended && signature.is_some();
                complete = signature.is_some_and(|signature| signature.complete);
                let component = signature.map_or(name, |signature| {
                    let lists = [signature.params, signature.modifiers];
                    self.function(Kind::Function, signature.call, name, lists)
                });
                self.append(&mut components, component);
            }

            if !self.symbol_name_p(self.pos()) {
                break;
            }
        }

        if components.is_empty() || misplaced {
            return Err(self.invalid());
        }
        Ok(Qualified {
            node: self.list(kind, components),
            complete,
        })
    }

    /// Parse the optional `M TypeModifiers? TypeFunctionNoReturn` suffix of a
    /// component, backtracking when it is not a complete continuation.
    fn parse_optional_function_sig(&mut self) -> Option<Signature> {
        if self.peek() != Some(b'M') && !Self::is_call_convention(self.peek()) {
            return None;
        }

        let start = self.pos();
        let mark = self.mark();
        match self.parse_function_sig() {
            // A back-referenced function type carries its return type, so it
            // may be the last thing in the symbol.
            Ok(sig) if self.pos() < self.input_len() || sig.complete => Some(sig),
            _ => {
                // `start` is a position this parser already reached, so the
                // rewind cannot fail.
                let _ = self.seek(start);
                self.rewind(mark);
                None
            }
        }
    }

    fn parse_function_sig(&mut self) -> Result<Signature, ParseError> {
        let modifiers = if self.peek() == Some(b'M') {
            self.advance(1)?;
            let modifiers = self.parse_type_modifiers_suffix()?;
            // The mangler emits a type back reference instead of the whole
            // function type once an identical one has been emitted, so the
            // signature and its return type can be behind `M Q<ref>`.
            if self.function_type_backref_p() {
                let function = self.parse_function_backref()?;
                return Ok(Signature {
                    call: function.call,
                    params: function.params,
                    modifiers,
                    complete: true,
                });
            }
            modifiers
        } else {
            List::new()
        };

        let convention = self.parse_call_convention()?;
        // The printed signature of a name leaves its attributes out.
        let mark = self.mark();
        let _ = self.parse_attributes()?;
        self.rewind(mark);
        let (params, variadic) = self.parse_parameters()?;
        Ok(Signature {
            call: NodeData::Function {
                convention,
                variadic,
            },
            params,
            modifiers,
            complete: false,
        })
    }

    /// True when the current byte is a back reference to a type.
    ///
    /// An identifier back reference points at a length digit and continues the
    /// qualified name; a type back reference points at a letter.
    fn function_type_backref_p(&self) -> bool {
        if self.peek() != Some(b'Q') {
            return false;
        }
        let Some((value, _)) = self.decode_backref(self.pos() + 1) else {
            return false;
        };
        let Some(target) = self.pos().checked_sub(value) else {
            return false;
        };
        if target < self.base {
            return false;
        }
        self.byte_at(target)
            .is_some_and(|byte| !byte.is_ascii_digit())
    }

    /// True when `byte` starts a function calling convention.
    const fn is_call_convention(byte: Option<u8>) -> bool {
        matches!(byte, Some(b'F' | b'U' | b'W' | b'V' | b'R' | b'Y'))
    }

    /// True when `pos` starts a `SymbolName`.
    fn symbol_name_p(&self, pos: usize) -> bool {
        match self.byte_at(pos) {
            Some(b'0'..=b'9') => true,
            Some(b'_')
                if self.byte_at(pos + 1) == Some(b'_')
                    && matches!(self.byte_at(pos + 2), Some(b'T' | b'U')) =>
            {
                true
            }
            Some(b'Q') => {
                let Some((value, _)) = self.decode_backref(pos + 1) else {
                    return false;
                };
                let Some(target) = pos.checked_sub(value) else {
                    return false;
                };
                if target < self.base {
                    return false;
                }
                matches!(self.byte_at(target), Some(b'0'..=b'9'))
            }
            _ => false,
        }
    }

    /// Decode a base-26 back reference starting at `pos`.
    ///
    /// Returns the value and the position after the reference, or `None` for
    /// an invalid or zero reference.
    fn decode_backref(&self, pos: usize) -> Option<(usize, usize)> {
        let mut value: u64 = 0;
        let mut index = pos;
        while let Some(byte) = self.byte_at(index) {
            if !byte.is_ascii_alphabetic() {
                break;
            }
            if value > (u64::MAX - 25) / 26 {
                break;
            }
            value *= 26;
            if byte.is_ascii_lowercase() {
                value = value.checked_add(u64::from(byte - b'a'))?;
                if value == 0 {
                    return None;
                }
                let value = usize::try_from(value).ok()?;
                return Some((value, index + 1));
            }
            value = value.checked_add(u64::from(byte - b'A'))?;
            index += 1;
        }
        None
    }

    /// Parse one identifier, including templates, back references and fake
    /// function-local parents.
    ///
    /// A `__S<digits>` fake parent is a length-prefixed token that only names
    /// the enclosing scope; the identifier it belongs to follows it. The whole
    /// chain is consumed in a loop rather than by tail recursion, so the input
    /// length and the work budget bound it and the stack does not grow with
    /// the number of fake parents.
    fn parse_identifier(&mut self) -> Result<NodeId, ParseError> {
        self.node()?;

        loop {
            if self.peek() == Some(b'Q') {
                return self.parse_symbol_backref();
            }

            if self.starts_with(b"__T") || self.starts_with(b"__U") {
                return self.parse_template(None);
            }

            let (len, after) = self.parse_number_at(self.pos())?;
            let len = len as usize;
            if len == 0 {
                return Err(self.invalid());
            }
            if self.input_len().saturating_sub(after) < len {
                return Err(self.invalid());
            }

            if len >= 5
                && (self.starts_with_at(after, b"__T") || self.starts_with_at(after, b"__U"))
            {
                self.seek(after)?;
                return self.parse_template(Some(len));
            }

            if len >= 4 && self.starts_with_at(after, b"__S") {
                let digits = self.bytes(after + 3, after + len);
                if digits.iter().all(u8::is_ascii_digit) {
                    self.seek(after + len)?;
                    continue;
                }
            }

            self.seek(after)?;
            let name = self.lname_expr(self.pos(), len);
            let consumed = if self.tree.kind(name) == Kind::Postblit {
                len + 3
            } else {
                len
            };
            self.advance(consumed)?;
            return Ok(name);
        }
    }

    /// Build an `LName` without consuming it.
    fn lname_expr(&mut self, start: usize, len: usize) -> NodeId {
        let bytes = self.bytes(start, start + len);
        let special = match len {
            6 if bytes == b"__ctor" => Kind::Constructor,
            6 if bytes == b"__dtor" => Kind::Destructor,
            6 if self.starts_with_at(start, b"__initZ") => Kind::Initializer,
            6 if self.starts_with_at(start, b"__vtblZ") => Kind::Vtable,
            7 if self.starts_with_at(start, b"__ClassZ") => Kind::ClassInfo,
            10 if self.starts_with_at(start, b"__postblitMFZ") => Kind::Postblit,
            11 if self.starts_with_at(start, b"__InterfaceZ") => Kind::Interface,
            12 if self.starts_with_at(start, b"__ModuleInfoZ") => Kind::ModuleInfo,
            _ => return self.tree.text(Kind::Identifier, NodeData::None, bytes),
        };
        self.tree.leaf(special, NodeData::None)
    }

    /// Parse a template instance. `known_len` is the encoded length of the
    /// whole `__T...Z` sequence when it was length-prefixed.
    fn parse_template(&mut self, known_len: Option<usize>) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_template_inner(known_len);
        self.leave();
        result
    }

    fn parse_template_inner(&mut self, known_len: Option<usize>) -> Result<NodeId, ParseError> {
        let start = self.pos();
        if !self.symbol_name_p(start + 3) || self.byte_at(start + 3) == Some(b'0') {
            return Err(self.invalid());
        }
        self.advance(3)?;
        let name = self.parse_identifier()?;
        if is_prepend(self.tree.kind(name)) {
            return Err(self.invalid());
        }
        let mut parts = List::new();
        self.append(&mut parts, name);
        self.parse_template_args(&mut parts)?;
        if let Some(len) = known_len
            && self.pos() - start != len
        {
            return Err(self.invalid());
        }
        Ok(self.list(Kind::Template, parts))
    }

    fn parse_template_args(&mut self, args: &mut List) -> Result<(), ParseError> {
        self.enter()?;
        let result = self.parse_template_args_inner(args);
        self.leave();
        result
    }

    fn parse_template_args_inner(&mut self, args: &mut List) -> Result<(), ParseError> {
        loop {
            match self.peek() {
                Some(b'Z') => {
                    self.advance(1)?;
                    return Ok(());
                }
                Some(_) => {}
                None => return Err(self.invalid()),
            }

            if self.peek() == Some(b'H') {
                self.advance(1)?;
            }

            let arg = match self.peek() {
                Some(b'S') => {
                    self.advance(1)?;
                    self.parse_template_symbol_param()?
                }
                Some(b'T') => {
                    self.advance(1)?;
                    self.parse_type()?
                }
                Some(b'V') => {
                    self.advance(1)?;
                    self.parse_value_arg()?
                }
                Some(b'X') => {
                    self.advance(1)?;
                    let (len, after) = self.parse_number_at(self.pos())?;
                    let len = len as usize;
                    if self.input_len().saturating_sub(after) < len {
                        return Err(self.invalid());
                    }
                    self.seek(after)?;
                    let bytes = self.take(len)?;
                    self.tree.text(Kind::ExternalName, NodeData::None, bytes)
                }
                _ => return Err(self.invalid()),
            };
            self.node()?;
            self.append(args, arg);
        }
    }

    fn parse_value_arg(&mut self) -> Result<NodeId, ParseError> {
        let kind = self.value_type_tag(self.pos())?;
        let ty = self.parse_type()?;
        let value = self.parse_value(kind)?;
        Ok(self.parent(Kind::TemplateValue, [value, ty]))
    }

    /// The raw first type byte used to format a `V` argument, resolving a
    /// back-referenced type.
    fn value_type_tag(&self, pos: usize) -> Result<u8, ParseError> {
        let byte = self.byte_at(pos).ok_or_else(|| self.invalid())?;
        if byte != b'Q' {
            return Ok(byte);
        }
        let (value, _) = self.decode_backref(pos + 1).ok_or_else(|| self.invalid())?;
        let target = pos.checked_sub(value).ok_or_else(|| self.invalid())?;
        if target < self.base {
            return Err(self.invalid());
        }
        self.byte_at(target).ok_or_else(|| self.invalid())
    }

    /// Parse `S QualifiedName` after the `S` tag.
    fn parse_template_symbol_param(&mut self) -> Result<NodeId, ParseError> {
        if self.starts_with(b"_D") && self.symbol_name_p(self.pos() + 2) {
            return self.parse_nested_mangle(self.pos(), Kind::QualifiedName);
        }
        if self.peek() == Some(b'Q') {
            return self
                .parse_qualified(Kind::QualifiedName)
                .map(|symbol| symbol.node);
        }

        let (len, endptr) = self.parse_number_at(self.pos())?;
        let len = len as usize;
        let digits_start = self.pos();
        let mut psize = len;
        let mut pend = endptr;
        let mut unchecked = false;

        loop {
            let attempt_pos = pend;
            if psize == 0 {
                psize = len;
                pend = endptr;
                unchecked = true;
            }

            self.seek(attempt_pos)?;
            let mark = self.mark();
            let attempt = if self.symbol_name_p(attempt_pos) {
                self.parse_qualified(Kind::QualifiedName)
                    .map(|symbol| (symbol.node, self.pos()))
            } else if self.starts_with_at(attempt_pos, b"_D") && self.symbol_name_p(attempt_pos + 2)
            {
                self.parse_nested_mangle(attempt_pos, Kind::QualifiedName)
                    .map(|symbol| (symbol, self.pos()))
            } else {
                Err(self.invalid())
            };

            if let Ok((symbol, end)) = attempt
                && (unchecked || end - attempt_pos == psize)
            {
                return Ok(symbol);
            }
            self.rewind(mark);

            if unchecked {
                break;
            }
            psize /= 10;
            if pend == 0 || pend <= digits_start {
                break;
            }
            pend -= 1;
        }

        Err(self.invalid())
    }

    /// Parse a back-referenced identifier.
    fn parse_symbol_backref(&mut self) -> Result<NodeId, ParseError> {
        let qpos = self.pos();
        let (value, end) = self
            .decode_backref(qpos + 1)
            .ok_or_else(|| self.invalid())?;
        let target = qpos.checked_sub(value).ok_or_else(|| self.invalid())?;
        if target < self.base {
            return Err(self.invalid());
        }
        self.advance(end - qpos)?;

        let (len, after) = self.parse_number_at(target)?;
        let len = len as usize;
        if len == 0 || self.input_len().saturating_sub(after) < len {
            return Err(self.invalid());
        }
        self.expansion(1, len)?;
        Ok(self.lname_expr(after, len))
    }

    /// Parse a back-referenced type.
    fn parse_type_backref(&mut self) -> Result<NodeId, ParseError> {
        self.parse_backref(Self::parse_type)
    }

    fn parse_function_backref(&mut self) -> Result<FunctionType, ParseError> {
        self.parse_backref(Self::parse_function_type)
    }

    /// Resolve a `Q<ref>` back reference with `parse`.
    ///
    /// A reference must point strictly behind the innermost one already
    /// resolved, so a reference cycle cannot exist; `last_backref` is restored
    /// however the nested parse ends. `parse` is the production the reference
    /// resolves to, which keeps the two callers monomorphised.
    fn parse_backref<T>(
        &mut self,
        parse: fn(&mut Self) -> Result<T, ParseError>,
    ) -> Result<T, ParseError> {
        let qpos = self.pos();
        let relative = qpos - self.base;
        if relative >= self.last_backref {
            return Err(self.invalid());
        }

        let saved = self.last_backref;
        self.last_backref = relative;

        let nodes_before = self.nodes;
        let mut span = 0_usize;
        let result = (|| {
            let (value, end) = self
                .decode_backref(qpos + 1)
                .ok_or_else(|| self.invalid())?;
            let target = qpos.checked_sub(value).ok_or_else(|| self.invalid())?;
            if target < self.base {
                return Err(self.invalid());
            }

            let outer = end;
            span = outer.saturating_sub(target);
            self.seek(target)?;
            let parsed = parse(self);
            self.seek(outer)?;
            parsed
        })();

        self.last_backref = saved;
        if result.is_ok() {
            self.expansion(
                self.nodes.saturating_sub(nodes_before).saturating_add(1),
                span,
            )?;
        }
        result
    }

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
        if self.peek() == Some(b'Q') {
            return self.parse_type_backref();
        }

        match self.peek() {
            Some(b'O') => {
                self.advance(1)?;
                self.parse_wrapper(Kind::Shared)
            }
            Some(b'x') => {
                self.advance(1)?;
                self.parse_wrapper(Kind::Const)
            }
            Some(b'y') => {
                self.advance(1)?;
                self.parse_wrapper(Kind::Immutable)
            }
            Some(b'N') => {
                self.advance(1)?;
                match self.peek() {
                    Some(b'g') => {
                        self.advance(1)?;
                        self.parse_wrapper(Kind::Inout)
                    }
                    Some(b'h') => {
                        self.advance(1)?;
                        self.parse_wrapper(Kind::Vector)
                    }
                    Some(b'n') => {
                        self.advance(1)?;
                        Ok(self.tree.leaf(Kind::TypeofStarNull, NodeData::None))
                    }
                    _ => Err(self.invalid()),
                }
            }
            Some(b'A') => {
                self.advance(1)?;
                self.parse_wrapper(Kind::DynamicArray)
            }
            Some(b'G') => {
                self.advance(1)?;
                let start = self.pos();
                while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    self.advance(1)?;
                }
                let length = self.bytes(start, self.pos());
                let element = self.parse_type()?;
                Ok(self
                    .tree
                    .text_parent(Kind::StaticArray, NodeData::None, length, [element]))
            }
            Some(b'H') => {
                self.advance(1)?;
                let key = self.parse_type()?;
                let value = self.parse_type()?;
                Ok(self.parent(Kind::AssocArray, [key, value]))
            }
            Some(b'P') => {
                self.advance(1)?;
                if Self::is_call_convention(self.peek()) {
                    self.parse_function_node()
                } else {
                    self.parse_wrapper(Kind::Pointer)
                }
            }
            Some(b'F' | b'U' | b'W' | b'V' | b'R' | b'Y') => self.parse_function_node(),
            Some(b'C' | b'S' | b'E' | b'T' | b'I') => {
                self.advance(1)?;
                Ok(self.parse_qualified(Kind::NamedType)?.node)
            }
            Some(b'D') => {
                self.advance(1)?;
                let modifiers = self.parse_type_modifiers_suffix()?;
                let function = if self.peek() == Some(b'Q') {
                    self.parse_function_backref()?
                } else {
                    self.parse_function_type()?
                };
                // The lists are used up here, so one may take the other's end.
                let mut suffixes = function.attributes;
                self.loan.scratch.join(&mut suffixes, modifiers);
                Ok(self.function(
                    Kind::Delegate,
                    function.call,
                    function.ret,
                    [function.params, suffixes],
                ))
            }
            Some(b'B') => {
                self.advance(1)?;
                let (count, after) = self.parse_number_at(self.pos())?;
                self.seek(after)?;
                let mut types = List::new();
                for _ in 0..count {
                    let ty = self.parse_type()?;
                    self.append(&mut types, ty);
                }
                Ok(self.list(Kind::Tuple, types))
            }
            Some(b'n') => {
                self.advance(1)?;
                Ok(self.tree.leaf(Kind::TypeofNull, NodeData::None))
            }
            Some(byte) => {
                if let Some(primitive) = primitive(byte) {
                    self.advance(1)?;
                    return Ok(self.primitive(primitive));
                }
                if byte == b'z' {
                    self.advance(1)?;
                    return match self.peek() {
                        Some(b'i') => {
                            self.advance(1)?;
                            Ok(self.primitive(Primitive::Cent))
                        }
                        Some(b'k') => {
                            self.advance(1)?;
                            Ok(self.primitive(Primitive::Ucent))
                        }
                        _ => Err(self.invalid()),
                    };
                }
                Err(self.invalid())
            }
            None => Err(self.invalid()),
        }
    }

    fn primitive(&mut self, primitive: Primitive) -> NodeId {
        self.tree
            .leaf(Kind::Primitive, NodeData::Primitive(primitive))
    }

    /// Parse the type inside a wrapping type.
    fn parse_wrapper(&mut self, kind: Kind) -> Result<NodeId, ParseError> {
        let inner = self.parse_type()?;
        Ok(self.parent(kind, [inner]))
    }

    fn parse_function_node(&mut self) -> Result<NodeId, ParseError> {
        let function = self.parse_function_type()?;
        let lists = [function.params, function.attributes];
        Ok(self.function(Kind::FunctionType, function.call, function.ret, lists))
    }

    fn parse_function_type(&mut self) -> Result<FunctionType, ParseError> {
        self.enter()?;
        let result = self.parse_function_type_inner();
        self.leave();
        result
    }

    fn parse_function_type_inner(&mut self) -> Result<FunctionType, ParseError> {
        let convention = self.parse_call_convention()?;
        let attributes = self.parse_attributes()?;
        let (params, variadic) = self.parse_parameters()?;
        let ret = self.parse_type()?;
        Ok(FunctionType {
            call: NodeData::Function {
                convention,
                variadic,
            },
            ret,
            params,
            attributes,
        })
    }

    fn parse_call_convention(&mut self) -> Result<Convention, ParseError> {
        let convention = match self.peek() {
            Some(b'F') => Convention::D,
            Some(b'U') => Convention::C,
            Some(b'W') => Convention::Windows,
            Some(b'V') => Convention::Pascal,
            Some(b'R') => Convention::Cpp,
            Some(b'Y') => Convention::ObjectiveC,
            _ => return Err(self.invalid()),
        };
        self.advance(1)?;
        Ok(convention)
    }

    fn parse_attributes(&mut self) -> Result<List, ParseError> {
        let mut attrs = List::new();
        while self.peek() == Some(b'N') {
            self.advance(1)?;
            let attr = match self.peek() {
                Some(b'a') => Attribute::Pure,
                Some(b'b') => Attribute::Nothrow,
                Some(b'c') => Attribute::Ref,
                Some(b'd') => Attribute::Property,
                Some(b'e') => Attribute::Trusted,
                Some(b'f') => Attribute::Safe,
                Some(b'i') => Attribute::Nogc,
                Some(b'j') => Attribute::Return,
                Some(b'l') => Attribute::Scope,
                Some(b'm') => Attribute::Live,
                // `Ng`/`Nh`/`Nk`/`Nn` start a parameter, not an attribute.
                Some(b'g' | b'h' | b'k' | b'n') => {
                    self.seek(self.pos() - 1)?;
                    break;
                }
                _ => return Err(self.invalid()),
            };
            self.advance(1)?;
            let attr = self.tree.leaf(Kind::Attribute, NodeData::Attribute(attr));
            self.append(&mut attrs, attr);
        }
        Ok(attrs)
    }

    fn parse_type_modifiers_suffix(&mut self) -> Result<List, ParseError> {
        let mut modifiers = List::new();
        loop {
            let (modifier, len) = match self.peek() {
                Some(b'x') => (Modifier::Const, 1),
                Some(b'y') => (Modifier::Immutable, 1),
                Some(b'O') => (Modifier::Shared, 1),
                Some(b'N') if self.peek_at(1) == Some(b'g') => (Modifier::Inout, 2),
                _ => break,
            };
            self.advance(len)?;
            let node = self.tree.leaf(Kind::Modifier, NodeData::Modifier(modifier));
            self.append(&mut modifiers, node);
            if matches!(modifier, Modifier::Const | Modifier::Immutable) {
                break;
            }
        }
        Ok(modifiers)
    }

    fn parse_parameters(&mut self) -> Result<(List, Variadic), ParseError> {
        let mut params = List::new();
        loop {
            match self.peek() {
                Some(b'X') => {
                    self.advance(1)?;
                    return Ok((params, Variadic::Typesafe));
                }
                Some(b'Y') => {
                    self.advance(1)?;
                    return Ok((params, Variadic::DStyle));
                }
                Some(b'Z') => {
                    self.advance(1)?;
                    return Ok((params, Variadic::None));
                }
                Some(_) => {}
                None => return Err(self.invalid()),
            }

            let prefix = self.parse_parameter_prefix()?;

            let kind = match self.peek() {
                Some(b'I') => {
                    self.advance(1)?;
                    if self.peek() == Some(b'K') {
                        self.advance(1)?;
                        ParameterKind::InRef
                    } else {
                        ParameterKind::In
                    }
                }
                Some(b'J') => {
                    self.advance(1)?;
                    ParameterKind::Out
                }
                Some(b'K') => {
                    self.advance(1)?;
                    ParameterKind::Ref
                }
                Some(b'L') => {
                    self.advance(1)?;
                    ParameterKind::Lazy
                }
                _ => ParameterKind::Plain,
            };

            let ty = self.parse_type()?;
            self.node()?;
            let data = NodeData::Parameter { prefix, kind };
            let param = self.tree.parent(Kind::Parameter, data, [ty]);
            self.append(&mut params, param);
        }
    }

    /// Parse the `scope` and `return` markers in front of a parameter.
    ///
    /// Both markers may appear in either order: the mangler emits `NkM` for a
    /// `return scope` parameter and `MNk` for a `scope return` one.
    fn parse_parameter_prefix(&mut self) -> Result<ParameterPrefix, ParseError> {
        let mut scope = false;
        let mut is_return = false;
        let mut return_first = false;
        loop {
            match self.peek() {
                Some(b'M') if !scope => {
                    self.advance(1)?;
                    scope = true;
                }
                Some(b'N') if !is_return && self.peek_at(1) == Some(b'k') => {
                    self.advance(2)?;
                    is_return = true;
                    return_first = !scope;
                }
                _ => break,
            }
        }
        Ok(match (scope, is_return) {
            (false, false) => ParameterPrefix::Plain,
            (true, false) => ParameterPrefix::Scope,
            (false, true) => ParameterPrefix::Return,
            (true, true) if return_first => ParameterPrefix::ReturnScope,
            (true, true) => ParameterPrefix::ScopeReturn,
        })
    }

    /// Parse a template `V` value after the tag. `kind` is the first byte of its
    /// type.
    fn parse_value(&mut self, kind: u8) -> Result<NodeId, ParseError> {
        self.enter()?;
        let result = self.parse_value_inner(kind);
        self.leave();
        result
    }

    fn parse_value_inner(&mut self, kind: u8) -> Result<NodeId, ParseError> {
        match self.peek() {
            Some(b'n') => {
                self.advance(1)?;
                Ok(self.tree.leaf(Kind::Null, NodeData::None))
            }
            Some(b'N') => {
                self.advance(1)?;
                self.parse_integer(kind, true)
            }
            Some(b'i') => {
                self.advance(1)?;
                self.parse_integer(kind, false)
            }
            Some(b'0'..=b'9') => self.parse_integer(kind, false),
            Some(b'e') => {
                self.advance(1)?;
                self.parse_hex_float()
            }
            Some(b'c') => {
                self.advance(1)?;
                let re = self.parse_hex_float()?;
                if self.peek() != Some(b'c') {
                    return Err(self.invalid());
                }
                self.advance(1)?;
                let im = self.parse_hex_float()?;
                Ok(self.parent(Kind::Complex, [re, im]))
            }
            Some(b'a' | b'w' | b'd') => self.parse_string(),
            Some(b'A') => {
                self.advance(1)?;
                if kind == b'H' {
                    self.parse_values(Kind::AssocArrayValue, 2)
                } else {
                    self.parse_values(Kind::Array, 1)
                }
            }
            Some(b'S') => {
                self.advance(1)?;
                self.parse_values(Kind::Struct, 1)
            }
            Some(b'f') => {
                self.advance(1)?;
                if !self.starts_with(b"_D") || !self.symbol_name_p(self.pos() + 2) {
                    return Err(self.invalid());
                }
                self.parse_nested_mangle(self.pos(), Kind::FunctionValue)
            }
            _ => Err(self.invalid()),
        }
    }

    fn parse_integer(&mut self, kind: u8, negative: bool) -> Result<NodeId, ParseError> {
        match kind {
            b'a' | b'u' | b'w' => {
                let (value, after) = self.parse_number_at(self.pos())?;
                self.seek(after)?;
                let width = match kind {
                    b'a' => CharWidth::Utf8,
                    b'u' => CharWidth::Utf16,
                    _ => CharWidth::Utf32,
                };
                let data = NodeData::Character {
                    negative,
                    width,
                    value,
                };
                Ok(self.tree.leaf(Kind::Character, data))
            }
            b'b' => {
                let (value, after) = self.parse_number_at(self.pos())?;
                self.seek(after)?;
                let data = NodeData::Boolean {
                    negative,
                    value: value != 0,
                };
                Ok(self.tree.leaf(Kind::Boolean, data))
            }
            _ => {
                if !self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    return Err(self.invalid());
                }
                let start = self.pos();
                while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                    self.advance(1)?;
                }
                let digits = self.bytes(start, self.pos());
                let suffix = match kind {
                    b'h' | b't' | b'k' => IntegerSuffix::U,
                    b'l' => IntegerSuffix::L,
                    b'm' => IntegerSuffix::UL,
                    _ => IntegerSuffix::None,
                };
                let data = NodeData::Integer { negative, suffix };
                Ok(self.tree.text(Kind::Integer, data, digits))
            }
        }
    }

    /// Parse a hexadecimal floating-point number: `NAN`, `INF`, `NINF` or
    /// `N? hex-digit+ P N? digit*`.
    fn parse_hex_float(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos();
        if self.starts_with(b"NAN") || self.starts_with(b"INF") {
            self.advance(3)?;
        } else if self.starts_with(b"NINF") {
            self.advance(4)?;
        } else {
            if self.peek() == Some(b'N') {
                self.advance(1)?;
            }
            if !self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
                return Err(self.invalid());
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_hexdigit()) {
                self.advance(1)?;
            }
            if self.peek() != Some(b'P') {
                return Err(self.invalid());
            }
            self.advance(1)?;
            if self.peek() == Some(b'N') {
                self.advance(1)?;
            }
            while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
                self.advance(1)?;
            }
        }
        let text = self.bytes(start, self.pos());
        Ok(self.tree.text(Kind::Real, NodeData::None, text))
    }

    fn parse_string(&mut self) -> Result<NodeId, ParseError> {
        let width = match self.peek() {
            Some(b'a') => StringWidth::Utf8,
            Some(b'w') => StringWidth::Utf16,
            Some(b'd') => StringWidth::Utf32,
            _ => return Err(self.invalid()),
        };
        self.advance(1)?;

        let (len, after) = self.parse_number_at(self.pos())?;
        self.seek(after)?;
        if self.peek() != Some(b'_') {
            return Err(self.invalid());
        }
        self.advance(1)?;

        let total = (len as usize)
            .checked_mul(2)
            .ok_or_else(|| self.invalid())?;
        let start = self.pos();
        if self.input_len().saturating_sub(start) < total {
            return Err(self.invalid());
        }
        let payload = self.bytes(start, start + total);
        if !payload.iter().all(u8::is_ascii_hexdigit) {
            return Err(self.invalid());
        }
        let hex = self.take(total)?;

        Ok(self
            .tree
            .text(Kind::StringValue, NodeData::StringWidth(width), hex))
    }

    /// Parse a count, then as many groups of `group` values.
    fn parse_values(&mut self, kind: Kind, group: usize) -> Result<NodeId, ParseError> {
        let (count, after) = self.parse_number_at(self.pos())?;
        self.seek(after)?;

        let mut values = List::new();
        for _ in 0..count {
            for _ in 0..group {
                let value = self.parse_value(0)?;
                self.append(&mut values, value);
            }
            self.node()?;
        }
        Ok(self.list(kind, values))
    }

    /// Parse a decimal number at `pos` without consuming it.
    ///
    /// Mirrors the D ABI oracle: an empty digit run, a value above
    /// `u32::MAX`, or a number at the end of the input is invalid.
    fn parse_number_at(&mut self, pos: usize) -> Result<(u32, usize), ParseError> {
        let mut index = pos;
        let mut value: u64 = 0;
        while let Some(byte) = self.byte_at(index) {
            if !byte.is_ascii_digit() {
                break;
            }
            value = value
                .checked_mul(10)
                .and_then(|value| value.checked_add(u64::from(byte - b'0')))
                .ok_or_else(|| self.invalid())?;
            if value > u64::from(u32::MAX) {
                return Err(self.invalid());
            }
            index += 1;
        }
        if index == pos || index == self.input_len() {
            return Err(self.invalid());
        }
        self.charge(index - pos)?;
        Ok((u32::try_from(value).map_err(|_| self.invalid())?, index))
    }
}

/// True for a compiler special that prepends a phrase to the whole name.
const fn is_prepend(name: Kind) -> bool {
    matches!(
        name,
        Kind::Initializer | Kind::Vtable | Kind::ClassInfo | Kind::Interface | Kind::ModuleInfo
    )
}

/// Map a single-byte primitive type tag.
const fn primitive(byte: u8) -> Option<Primitive> {
    Some(match byte {
        b'v' => Primitive::Void,
        b'g' => Primitive::Byte,
        b'h' => Primitive::Ubyte,
        b's' => Primitive::Short,
        b't' => Primitive::Ushort,
        b'i' => Primitive::Int,
        b'k' => Primitive::Uint,
        b'l' => Primitive::Long,
        b'm' => Primitive::Ulong,
        b'f' => Primitive::Float,
        b'd' => Primitive::Double,
        b'e' => Primitive::Real,
        b'o' => Primitive::Ifloat,
        b'p' => Primitive::Idouble,
        b'j' => Primitive::Ireal,
        b'q' => Primitive::Cfloat,
        b'r' => Primitive::Cdouble,
        b'c' => Primitive::Creal,
        b'b' => Primitive::Bool,
        b'a' => Primitive::Char,
        b'u' => Primitive::Wchar,
        b'w' => Primitive::Dchar,
        _ => return None,
    })
}
