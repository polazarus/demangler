//! Bounded parser for Kotlin/Native linker symbols.
//!
//! The grammar is the compiler mangler's own output, documented in
//! `refs/kotlin-native.md`: a `k*:` prefix, a qualified path, a `#` member
//! separator (or `.` for private symbols), a value-parameter list, a
//! type-parameter list, a return type and linkage markers. Unknown markers are
//! rejected rather than guessed.
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a symbol name
//! is a byte string, so the parser never requires the whole input to be UTF-8.
//! Text is interpreted only when it is printed.

use super::Ast;
use super::node::{Kind, Modifiers, NodeData, ParseLimits, Pool, Storage, Tree, Variance};
use crate::arena::{List, Loan, Mark, NodeId};
use crate::parse::{Cursor, State, find, rfind, split_clone_suffix};
use crate::{ParseError, ParseErrorKind};

/// The UTF-8 encoding of `§`, which separates a type parameter's index from
/// its upper bounds.
const SECTION_SIGN: &[u8] = "§".as_bytes();

/// The known Kotlin/Native symbol prefixes.
const PREFIXES: [(&[u8], Kind); 10] = [
    (b"kfun:", Kind::Function),
    (b"ktype:", Kind::TypeSymbol),
    (b"kclass:", Kind::Class),
    (b"kproperty:", Kind::Property),
    (b"kobj:", Kind::Object),
    (b"kfield:", Kind::Field),
    (b"ktypealias:", Kind::TypeAlias),
    (b"kpackage:", Kind::Package),
    (b"knamespace:", Kind::Namespace),
    (b"kvar:", Kind::Variable),
];

/// Parse a Kotlin/Native symbol name from raw bytes within `limits`, in memory
/// from `pool` when there is one.
pub fn parse_bytes<'a>(
    symbol: &'a [u8],
    limits: ParseLimits,
    pool: Option<&Pool>,
) -> Result<Ast<'a>, ParseError> {
    if symbol.is_empty() {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    let symbol = strip_platform_underscores(symbol);
    let (kind, body) =
        split_prefix(symbol).ok_or(ParseError::new(ParseErrorKind::NotThisScheme))?;

    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;
    charge(&mut cursor, symbol.len())?;
    // A private name has a dot before its last part, so that only what follows a
    // parameter list is a suffix. Nothing but a function is code.
    let (body, suffix) = match split_clone_suffix(body) {
        (body, suffix) if kind == Kind::Function && body.contains(&b'(') => (body, suffix),
        _ => (body, ""),
    };
    // Offset of the body inside the symbol the cursor scans.
    let body_offset = symbol.len() - suffix.len() - body.len();

    let mut tree = Tree::begin(symbol, pool);
    let root = match kind {
        Kind::Function | Kind::TypeSymbol => {
            let mut loan = Loan::new(pool);
            loan.scratch.clear();
            let builder = Builder {
                tree: &mut tree,
                loan,
            };
            if kind == Kind::Function {
                parse_function(&mut cursor, builder, body, body_offset)?
            } else {
                parse_type_body(&mut cursor, builder, body, body_offset)?
            }
        }
        _ => {
            let path = parse_named(&cursor, body, kind == Kind::Property)?;
            tree.text(kind, NodeData::None, path)
        }
    };
    Ok(Ast { tree, root, suffix })
}

/// Where one parse builds its nodes.
struct Builder<'t, 'i> {
    tree: &'t mut Tree<'i>,
    loan: Loan<Storage>,
}

impl Builder<'_, '_> {
    fn append(&mut self, list: &mut List, node: NodeId) {
        self.loan.scratch.append(list, node);
    }

    /// Store a node with the children `list`.
    fn list(&mut self, kind: Kind, data: NodeData, list: List) -> NodeId {
        self.tree.parent(kind, data, self.loan.scratch.iter(list))
    }
}

/// Charge `units` of work against the shared budget without moving the cursor.
///
/// The shared cursor is the only work meter the combinator layer exposes, so a
/// scan that works on a slice charges by advancing over it and rewinding.
fn charge(cursor: &mut Cursor<'_, '_>, units: usize) -> Result<(), ParseError> {
    let checkpoint = cursor.checkpoint();
    let _ = cursor.advance(units)?;
    cursor.reset(checkpoint);
    Ok(())
}

/// True when `name` starts with a known Kotlin/Native prefix, as raw bytes.
///
/// Detection is a byte-prefix test, so a name is claimed regardless of whether
/// the rest of it decodes as UTF-8 or how long it is: the parse enforces the
/// input budget, so a name longer than the configured limit is reported as a
/// Kotlin/Native budget failure instead of falling through as plain text.
#[must_use]
pub fn is_kotlin_native(name: &[u8]) -> bool {
    split_prefix(strip_platform_underscores(name)).is_some()
}

/// Strip one or two leading platform underscores from a Mach-O symbol.
fn strip_platform_underscores(name: &[u8]) -> &[u8] {
    name.strip_prefix(b"__")
        .or_else(|| name.strip_prefix(b"_"))
        .unwrap_or(name)
}

/// Split a known prefix from the body.
fn split_prefix(name: &[u8]) -> Option<(Kind, &[u8])> {
    PREFIXES
        .iter()
        .find_map(|(prefix, kind)| name.strip_prefix(*prefix).map(|body| (*kind, body)))
}

/// Parse a `kfun:` function.
#[expect(
    clippy::too_many_lines,
    reason = "one match arm per grammar production"
)]
fn parse_function<'a>(
    cursor: &mut Cursor<'a, '_>,
    mut builder: Builder<'_, 'a>,
    body: &'a [u8],
    body_offset: usize,
) -> Result<NodeId, ParseError> {
    let (body, internal, is_impl) = strip_function_markers(body);
    if body.is_empty() {
        return Err(cursor.invalid_in(body, 0));
    }
    let (path, name, rest) = split_function_head(cursor, body, internal)?;
    let path = validate_path(cursor, path, false)?;
    let name = validate_name(cursor, name)?;
    let path = builder.tree.text(Kind::Path, NodeData::None, path);
    let name = builder.tree.text(Kind::Name, NodeData::None, name);
    let mut children = List::new();
    builder.append(&mut children, path);
    builder.append(&mut children, name);

    // The signature starts where the head ends; the cursor scans it in place,
    // bounded by the marker-stripped body.
    let signature_offset = body_offset + (body.len() - rest.len());
    let _ = cursor.advance(signature_offset)?;
    let mut parser = Parser::new(cursor, builder, body_offset + body.len());
    let mut is_static = false;
    let mut is_suspend = false;
    let mut companion = None;

    loop {
        if parser.eat_marker(b"#static")? {
            is_static = true;
        } else if parser.eat_marker(b"#suspend")? {
            is_suspend = true;
        } else if parser.eat_marker(b"#companion")? {
            if !parser.eat_at_marker()? {
                return Err(parser.invalid());
            }
            companion = Some(parser.parse_path(false)?);
        } else if parser.eat_marker(b"#internal")? {
            // A marker in the middle of a signature is only produced by
            // private declarations; treat it like the trailing marker.
            return Err(parser.invalid());
        } else if parser.peek_is(b'#') {
            return Err(parser.invalid());
        } else {
            break;
        }
    }

    let mut receiver = if parser.eat_at_marker()? {
        Some(parser.parse_type()?)
    } else {
        None
    };

    let mut groups = [List::new(); 2];
    let mut group_count = 0_usize;
    loop {
        if parser.eat_char(b'(')? {
            let group = parser.parse_parameters()?;
            if let Some(slot) = groups.get_mut(group_count) {
                *slot = group;
            }
            group_count += 1;
        } else if parser.eat_at_marker()? {
            if receiver.is_some() {
                return Err(parser.invalid());
            }
            receiver = Some(parser.parse_type()?);
        } else {
            break;
        }
    }

    let [first, second] = groups;
    let (context, params) = match group_count {
        0 | 1 => (List::new(), first),
        2 => (first, second),
        _ => return Err(parser.invalid()),
    };

    let mut signature = group_count > 0 || receiver.is_some() || is_static || is_suspend;
    let type_params = if parser.eat_char(b'{')? {
        signature = true;
        parser.parse_type_parameters()?
    } else {
        List::new()
    };

    let result = if signature && !parser.is_end() && !parser.peek_is(b'%') {
        Some(parser.parse_type()?)
    } else {
        None
    };

    // A compiler bridge's member name embeds the target's signature, and the
    // bridge's own signature follows it. Parse the outer signature so the
    // symbol is accepted; the canonical spelling shows the target signature.
    if !parser.is_end() && parser.peek_is(b'(') {
        let mark = parser.mark();
        parser.expect_char(b'(')?;
        let _ = parser.parse_parameters()?;
        if parser.eat_char(b'{')? {
            let _ = parser.parse_type_parameters()?;
        }
        if !parser.is_end() && !parser.peek_is(b'%') {
            let _ = parser.parse_type()?;
        }
        parser.rewind(mark);
    }

    let platform = if parser.eat_char(b'%')? {
        let suffix = parser.remaining();
        if suffix.is_empty() || suffix.iter().copied().any(is_platform_suffix_stop) {
            return Err(parser.invalid());
        }
        parser.skip_to_end()?;
        Some(suffix)
    } else {
        None
    };

    if !parser.is_end() {
        return Err(parser.invalid());
    }

    if let Some(companion) = companion {
        parser.child(&mut children, Kind::Companion, companion);
    }
    if !context.is_empty() {
        parser.group(&mut children, Kind::ContextParameters, context);
    }
    if let Some(receiver) = receiver {
        parser.wrapped(&mut children, Kind::Receiver, receiver);
    }
    if signature {
        parser.group(&mut children, Kind::Parameters, params);
    }
    if !type_params.is_empty() {
        parser.group(&mut children, Kind::TypeParameters, type_params);
    }
    if let Some(result) = result {
        parser.wrapped(&mut children, Kind::Result, result);
    }
    if let Some(platform) = platform {
        parser.child(&mut children, Kind::Platform, platform);
    }
    let modifiers = NodeData::Function(Modifiers {
        is_static,
        is_suspend,
        is_internal: internal,
        is_impl,
    });
    Ok(parser.builder.list(Kind::Function, modifiers, children))
}

/// Strip the trailing `-impl`, `#internal` and `#internal.<n>` markers from a
/// function body.
fn strip_function_markers(mut body: &[u8]) -> (&[u8], bool, bool) {
    let mut internal = false;
    let mut is_impl = false;
    loop {
        // Older releases append a linker trampoline marker that is not part
        // of the mangled declaration.
        if let Some(rest) = body.strip_suffix(b"-trampoline") {
            body = rest;
        } else if let Some(rest) = strip_local_type_suffix(body) {
            body = rest;
        } else if let Some(rest) = body.strip_suffix(b"-impl") {
            is_impl = true;
            body = rest;
        } else {
            let (rest, found) = strip_internal_suffix(body);
            if found {
                internal = true;
                body = rest;
            } else {
                break;
            }
        }
    }
    (body, internal, is_impl)
}

/// Strip a trailing local declaration marker such as `-1:0`.
fn strip_local_type_suffix(body: &[u8]) -> Option<&[u8]> {
    let (head, tail) = rsplit_once(body, b"-")?;
    let (left, right) = split_once(tail, b":")?;
    if left.is_empty()
        || right.is_empty()
        || !left.iter().all(u8::is_ascii_digit)
        || !right.iter().all(u8::is_ascii_digit)
    {
        return None;
    }
    Some(head)
}

/// Strip one `#internal` or `#internal.<digits>` suffix.
fn strip_internal_suffix(body: &[u8]) -> (&[u8], bool) {
    if let Some(rest) = body.strip_suffix(b"#internal") {
        return (rest, true);
    }
    if let Some((rest, digits)) = rsplit_once(body, b"#internal.")
        && !digits.is_empty()
        && digits.iter().all(u8::is_ascii_digit)
    {
        return (rest, true);
    }
    (body, false)
}

/// A function body split into container path, member name and signature.
type FunctionHead<'a> = (&'a [u8], &'a [u8], &'a [u8]);

/// Split a function body into container path, member name and the rest.
///
/// Exported functions use `path#name`; private symbols use
/// `container.name` (`computePrivateSymbolName` prepends the container FQN).
/// The rest begins at the first marker or signature character.
fn split_function_head<'a>(
    cursor: &Cursor<'_, '_>,
    body: &'a [u8],
    internal: bool,
) -> Result<FunctionHead<'a>, ParseError> {
    if let Some(hash) = find(body, b"#") {
        let after = &body[hash + 1..];
        if is_marker(after) {
            // Private symbols use `container.name#marker`. A marker without
            // the private marker is not a form the compiler emits.
            if !internal {
                return Err(cursor.invalid_in(after, 0));
            }
            let head = &body[..hash];
            let (path, name) = split_last_dot(cursor, head)?;
            return Ok((path, name, &body[hash..]));
        }
        let name_end = find_name_end(after);
        let name = &after[..name_end];
        return Ok((&body[..hash], name, &after[name_end..]));
    }

    if !internal {
        return Err(cursor.invalid_in(body, 0));
    }
    let name_end = find_name_end(body);
    let head = &body[..name_end];
    let (path, name) = split_last_dot(cursor, head)?;
    Ok((path, name, &body[name_end..]))
}

/// Find where a member name ends: at a marker, signature or extension marker.
fn find_name_end(text: &[u8]) -> usize {
    for (index, byte) in text.iter().enumerate() {
        if text[index..].starts_with(b"__at__") {
            return index;
        }
        if matches!(byte, b'#' | b'(' | b'{' | b'%' | b'@') {
            return index;
        }
    }
    text.len()
}

/// Split `container.member` at the last dot.
fn split_last_dot<'a>(
    cursor: &Cursor<'_, '_>,
    text: &'a [u8],
) -> Result<(&'a [u8], &'a [u8]), ParseError> {
    let Some(dot) = rfind(text, b".") else {
        return Err(cursor.invalid_in(text, text.len()));
    };
    let (path, name) = (&text[..dot], &text[dot + 1..]);
    if path.is_empty() || name.is_empty() {
        return Err(cursor.invalid_in(text, dot));
    }
    Ok((path, name))
}

/// Linkage and modifier markers that may follow a `#`.
const MARKERS: [&[u8]; 4] = [b"static", b"suspend", b"companion", b"internal"];

/// True when `text` begins with a known linkage or modifier marker.
fn is_marker(text: &[u8]) -> bool {
    MARKERS.iter().any(|marker| {
        text.strip_prefix(*marker).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with(b"(")
                || rest.starts_with(b"{")
                || rest.starts_with(b"%")
                || rest.starts_with(b"@")
                || rest.starts_with(b"#")
                || rest.starts_with(b"-")
                || rest.starts_with(b"__at__")
        })
    })
}

/// Parse a `ktype:` body.
fn parse_type_body<'a>(
    cursor: &mut Cursor<'a, '_>,
    builder: Builder<'_, 'a>,
    body: &'a [u8],
    body_offset: usize,
) -> Result<NodeId, ParseError> {
    let (body, _) = strip_internal_marker(body);
    if body.is_empty() {
        return Err(cursor.invalid_in(body, 0));
    }
    let _ = cursor.advance(body_offset)?;
    let mut parser = Parser::new(cursor, builder, body_offset + body.len());
    let ty = parser.parse_type()?;
    if !parser.is_end() {
        return Err(parser.invalid());
    }
    let tree = parser.builder.tree;
    Ok(tree.parent(Kind::TypeSymbol, NodeData::None, [ty]))
}

/// Parse a path-only body (`kclass:`, `kfield:`, `kvar:`, …).
fn parse_named<'a>(
    cursor: &Cursor<'_, '_>,
    body: &'a [u8],
    allow_member: bool,
) -> Result<&'a [u8], ParseError> {
    let (body, _) = strip_internal_marker(body);
    if body.is_empty() {
        return Err(cursor.invalid_in(body, 0));
    }
    validate_path(cursor, body, allow_member)
}

/// Strip trailing `#internal` markers from a non-function body.
fn strip_internal_marker(mut body: &[u8]) -> (&[u8], bool) {
    let mut internal = false;
    loop {
        let (rest, found) = strip_internal_suffix(body);
        if found {
            internal = true;
            body = rest;
        } else {
            break;
        }
    }
    (body, internal)
}

/// Validate a qualified path.
fn validate_path<'a>(
    cursor: &Cursor<'_, '_>,
    path: &'a [u8],
    allow_member: bool,
) -> Result<&'a [u8], ParseError> {
    if path.is_empty() {
        return Err(cursor.invalid_in(path, 0));
    }
    let mut segment_len = 0_usize;
    let mut members = 0_usize;
    for (index, byte) in path.iter().enumerate() {
        if *byte == b'.' || (allow_member && *byte == b'#') {
            if segment_len == 0 {
                return Err(cursor.invalid_in(path, index));
            }
            if *byte == b'#' {
                members += 1;
                if members > 1 {
                    return Err(cursor.invalid_in(path, index));
                }
            }
            segment_len = 0;
        } else if is_path_byte(*byte) {
            segment_len += 1;
        } else {
            return Err(cursor.invalid_in(path, index));
        }
    }
    if segment_len == 0 {
        return Err(cursor.invalid_in(path, path.len()));
    }
    Ok(path)
}

/// Validate a member name.
fn validate_name<'a>(cursor: &Cursor<'_, '_>, name: &'a [u8]) -> Result<&'a [u8], ParseError> {
    if name.is_empty() {
        return Err(cursor.invalid_in(name, 0));
    }
    if let Some(bad) = name.iter().position(|byte| {
        byte.is_ascii_control()
            || matches!(byte, b'#' | b'(' | b')' | b'{' | b'}' | b'%' | b'@' | b' ')
    }) {
        return Err(cursor.invalid_in(name, bad));
    }
    Ok(name)
}

/// Bytes allowed in a qualified path segment.
///
/// Bytes from `0x80` up are part of a UTF-8 identifier (or a broken one, which
/// prints escaped).
const fn is_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'-' | b'<' | b'>') || byte >= 0x80
}

/// A bounded window over the shared cursor: one function signature or type
/// body.
///
/// The window can end before the symbol does, because trailing linkage markers
/// (`#internal`, `-impl`) are stripped before the signature is parsed.
struct Parser<'i, 's, 'c> {
    cursor: &'c mut Cursor<'i, 's>,
    builder: Builder<'c, 'i>,
    end: usize,
}

impl<'i, 's, 'c> Parser<'i, 's, 'c> {
    /// A malformed-input error at the current position.
    fn invalid(&self) -> ParseError {
        self.cursor.invalid()
    }

    const fn new(cursor: &'c mut Cursor<'i, 's>, builder: Builder<'c, 'i>, end: usize) -> Self {
        Self {
            cursor,
            builder,
            end,
        }
    }

    const fn mark(&self) -> Mark {
        self.builder.tree.arena().mark(&self.builder.loan.scratch)
    }

    /// Forget the nodes built since `mark`.
    fn rewind(&mut self, mark: Mark) {
        let arena = self.builder.tree.arena_mut();
        arena.rewind(&mut self.builder.loan.scratch, mark);
    }

    /// Add a child with text to `children`.
    fn child(&mut self, children: &mut List, kind: Kind, text: &[u8]) {
        let node = self.builder.tree.text(kind, NodeData::None, text);
        self.builder.append(children, node);
    }

    /// Add a child whose own children are `list` to `children`.
    fn group(&mut self, children: &mut List, kind: Kind, list: List) {
        let node = self.builder.list(kind, NodeData::None, list);
        self.builder.append(children, node);
    }

    /// Add a child whose only child is `ty` to `children`.
    fn wrapped(&mut self, children: &mut List, kind: Kind, ty: NodeId) {
        let node = self.builder.tree.parent(kind, NodeData::None, [ty]);
        self.builder.append(children, node);
    }

    fn remaining(&self) -> &'i [u8] {
        self.cursor
            .bytes_between(self.cursor.pos(), self.end)
            .unwrap_or(&[])
    }

    const fn is_end(&self) -> bool {
        self.cursor.pos() >= self.end
    }

    fn peek(&self) -> Option<u8> {
        self.remaining().first().copied()
    }

    fn peek_is(&self, byte: u8) -> bool {
        self.peek() == Some(byte)
    }

    fn bump(&mut self) -> Result<(), ParseError> {
        let _ = self.cursor.advance(1)?;
        Ok(())
    }

    fn skip_to_end(&mut self) -> Result<(), ParseError> {
        let remaining = self.end.saturating_sub(self.cursor.pos());
        let _ = self.cursor.advance(remaining)?;
        Ok(())
    }

    fn eat_char(&mut self, byte: u8) -> Result<bool, ParseError> {
        if self.peek_is(byte) {
            self.bump()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect_char(&mut self, byte: u8) -> Result<(), ParseError> {
        if self.eat_char(byte)? {
            Ok(())
        } else {
            Err(self.invalid())
        }
    }

    fn eat_str(&mut self, text: &[u8]) -> Result<bool, ParseError> {
        if self.remaining().starts_with(text) {
            let _ = self.cursor.advance(text.len())?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    fn expect_str(&mut self, text: &[u8]) -> Result<(), ParseError> {
        if self.eat_str(text)? {
            Ok(())
        } else {
            Err(self.invalid())
        }
    }

    /// Eat a `#` marker only when it is followed by a marker or signature
    /// delimiter, so `#staticx` is rejected rather than read as `#static`.
    fn eat_marker(&mut self, marker: &[u8]) -> Result<bool, ParseError> {
        if let Some(after) = self.remaining().strip_prefix(marker)
            && (after.is_empty()
                || after.starts_with(b"(")
                || after.starts_with(b"{")
                || after.starts_with(b"%")
                || after.starts_with(b"@")
                || after.starts_with(b"#")
                || after.starts_with(b"-")
                || after.starts_with(b"__at__"))
        {
            let _ = self.cursor.advance(marker.len())?;
            return Ok(true);
        }
        Ok(false)
    }

    fn eat_at_marker(&mut self) -> Result<bool, ParseError> {
        if self.eat_char(b'@')? {
            Ok(true)
        } else {
            self.eat_str(b"__at__")
        }
    }

    /// Parse a qualified path (used for companion-extension class names).
    fn parse_path(&mut self, allow_member: bool) -> Result<&'i [u8], ParseError> {
        let start = self.cursor.pos();
        let mut segment_len = 0_usize;
        let mut members = 0_usize;
        while let Some(byte) = self.peek() {
            if byte == b'.' || (allow_member && byte == b'#') {
                if segment_len == 0 {
                    return Err(self.invalid());
                }
                if byte == b'#' {
                    members += 1;
                    if members > 1 {
                        return Err(self.invalid());
                    }
                }
                segment_len = 0;
                self.bump()?;
            } else if is_path_byte(byte) {
                segment_len += 1;
                self.bump()?;
            } else {
                break;
            }
        }
        if segment_len == 0 {
            return Err(self.invalid());
        }
        let path = self
            .cursor
            .bytes_between(start, self.cursor.pos())
            .ok_or_else(|| self.invalid())?;
        Ok(path)
    }

    /// Parse one value-parameter list, after the opening `(`.
    fn parse_parameters(&mut self) -> Result<List, ParseError> {
        let mut params = List::new();
        if self.eat_char(b')')? {
            return Ok(params);
        }
        loop {
            let ty = self.parse_type()?;
            self.builder.append(&mut params, ty);
            if self.eat_char(b';')? {
                if self.peek_is(b')') {
                    return Err(self.invalid());
                }
            } else if self.eat_char(b')')? {
                break;
            } else {
                return Err(self.invalid());
            }
        }
        Ok(params)
    }

    /// Parse a type-parameter list, after the opening `{`.
    fn parse_type_parameters(&mut self) -> Result<List, ParseError> {
        let mut params = List::new();
        if self.eat_char(b'}')? {
            return Ok(params);
        }
        loop {
            let index = self.parse_u32()?;
            self.expect_str(SECTION_SIGN)?;
            self.expect_char(b'<')?;
            let mut bounds = List::new();
            if !self.eat_char(b'>')? {
                loop {
                    let bound = self.parse_type()?;
                    self.builder.append(&mut bounds, bound);
                    if self.eat_char(b'&')? {
                        continue;
                    }
                    self.expect_char(b'>')?;
                    break;
                }
            }
            let index = NodeData::Index(index);
            let param = self.builder.list(Kind::TypeParameter, index, bounds);
            self.builder.append(&mut params, param);
            if self.eat_char(b';')? {
                continue;
            }
            self.expect_char(b'}')?;
            break;
        }
        Ok(params)
    }

    /// Parse one type.
    fn parse_type(&mut self) -> Result<NodeId, ParseError> {
        self.cursor.enter()?;
        let result = self.parse_type_inner();
        self.cursor.leave();
        result
    }

    /// Parse a type without changing the recursion counter.
    fn parse_type_inner(&mut self) -> Result<NodeId, ParseError> {
        if self.eat_str(b"<dynamic>")? {
            return Ok(self.builder.tree.leaf(Kind::Dynamic, NodeData::None));
        }
        if self.eat_str(b"<ERROR CLASS>")? {
            return Ok(self.builder.tree.leaf(Kind::Error, NodeData::None));
        }
        if self.eat_char(b'[')? {
            let lower = self.parse_type()?;
            self.expect_char(b'~')?;
            let upper = self.parse_type()?;
            self.expect_char(b']')?;
            let tree = &mut *self.builder.tree;
            return Ok(tree.parent(Kind::Flexible, NodeData::None, [lower, upper]));
        }
        if let Some(reference) = self.try_type_parameter_reference()? {
            return self.finish_type(reference);
        }

        let name = self.parse_type_name()?;
        let arguments = if self.eat_char(b'<')? {
            self.parse_type_arguments()?
        } else {
            List::new()
        };
        let data = if self.eat_char(b'?')? {
            NodeData::Nullable
        } else {
            NodeData::None
        };
        let Builder { tree, loan } = &mut self.builder;
        let arguments = loan.scratch.iter(arguments);
        let ty = tree.text_parent(Kind::ClassType, data, name, arguments);
        self.finish_type(ty)
    }

    /// Attach a trailing `...` vararg marker, if present.
    fn finish_type(&mut self, ty: NodeId) -> Result<NodeId, ParseError> {
        if self.eat_str(b"...")? {
            Ok(self.builder.tree.parent(Kind::Vararg, NodeData::None, [ty]))
        } else {
            Ok(ty)
        }
    }

    /// Parse a type-parameter reference (`0:0`) when the input has that shape.
    fn try_type_parameter_reference(&mut self) -> Result<Option<NodeId>, ParseError> {
        let rest = self.remaining();
        let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
        if digits == 0 || rest.get(digits) != Some(&b':') {
            return Ok(None);
        }
        let container = parse_u32_digits(self.cursor, &rest[..digits])?;
        let _ = self.cursor.advance(digits + 1)?;
        let index = self.parse_u32()?;
        let nullable = self.eat_char(b'?')?;
        let reference = NodeData::Reference {
            container,
            index,
            nullable,
        };
        let tree = &mut *self.builder.tree;
        Ok(Some(tree.leaf(Kind::TypeParameterType, reference)))
    }

    /// Parse a qualified type name.
    fn parse_type_name(&mut self) -> Result<&'i [u8], ParseError> {
        let start = self.cursor.pos();
        while let Some(byte) = self.peek() {
            if self.remaining().starts_with(b"...") {
                break;
            }
            if is_type_name_stop(byte) {
                break;
            }
            self.bump()?;
        }
        let name = self
            .cursor
            .bytes_between(start, self.cursor.pos())
            .ok_or_else(|| self.invalid())?;
        validate_path(self.cursor, name, false)
    }

    /// Parse a type-argument list, after the opening `<`.
    fn parse_type_arguments(&mut self) -> Result<List, ParseError> {
        let mut arguments = List::new();
        if self.eat_char(b'>')? {
            return Err(self.invalid());
        }
        loop {
            if self.eat_char(b'*')? {
                let star = self.builder.tree.leaf(Kind::Star, NodeData::None);
                self.builder.append(&mut arguments, star);
            } else {
                let variance = if self.eat_str(b"out|")? {
                    Some(Variance::Out)
                } else if self.eat_str(b"in|")? {
                    Some(Variance::In)
                } else {
                    if is_bare_variance(self.remaining()) {
                        return Err(self.invalid());
                    }
                    None
                };
                let mut argument = self.parse_type()?;
                if let Some(variance) = variance {
                    let data = NodeData::Variance(variance);
                    let tree = &mut *self.builder.tree;
                    argument = tree.parent(Kind::Projection, data, [argument]);
                }
                self.builder.append(&mut arguments, argument);
            }
            if self.eat_char(b',')? {
                continue;
            }
            self.expect_char(b'>')?;
            break;
        }
        Ok(arguments)
    }

    /// Parse an unsigned decimal integer.
    fn parse_u32(&mut self) -> Result<u32, ParseError> {
        let start = self.cursor.pos();
        while self.peek().is_some_and(|byte| byte.is_ascii_digit()) {
            self.bump()?;
        }
        if self.cursor.pos() == start {
            return Err(self.invalid());
        }
        let digits = self
            .cursor
            .bytes_between(start, self.cursor.pos())
            .ok_or_else(|| self.invalid())?;
        parse_u32_digits(self.cursor, digits)
    }
}

/// Bytes that end a qualified type name.
const fn is_type_name_stop(byte: u8) -> bool {
    byte.is_ascii_control()
        || matches!(
            byte,
            b'<' | b'>'
                | b'?'
                | b','
                | b';'
                | b')'
                | b'}'
                | b']'
                | b'['
                | b'#'
                | b'('
                | b'{'
                | b'%'
                | b'|'
                | b'&'
                | b'@'
                | b'*'
                | b':'
                | b'~'
                | b' '
        )
}

/// True when a type argument is a bare `out`/`in` keyword without `|`.
fn is_bare_variance(text: &[u8]) -> bool {
    [b"out".as_slice(), b"in"].iter().any(|variance| {
        text.strip_prefix(*variance).is_some_and(|rest| {
            rest.is_empty()
                || rest.starts_with(b">")
                || rest.starts_with(b",")
                || rest.starts_with(b";")
                || rest.starts_with(b")")
                || rest.starts_with(b"}")
                || rest.starts_with(b"&")
        })
    })
}

/// Bytes that are structural markers, not part of a `%` platform suffix.
const fn is_platform_suffix_stop(byte: u8) -> bool {
    byte.is_ascii_control()
        || matches!(
            byte,
            b'#' | b'('
                | b')'
                | b'{'
                | b'}'
                | b'%'
                | b';'
                | b','
                | b'<'
                | b'>'
                | b'|'
                | b'*'
                | b'?'
                | b'['
                | b']'
                | b'~'
                | b' '
        )
}

/// Parse a decimal `u32`, rejecting overflow.
fn parse_u32_digits(cursor: &Cursor<'_, '_>, digits: &[u8]) -> Result<u32, ParseError> {
    if digits.is_empty() {
        return Err(cursor.invalid_in(digits, 0));
    }
    let mut value = 0_u32;
    for (index, byte) in digits.iter().enumerate() {
        if !byte.is_ascii_digit() {
            return Err(cursor.invalid_in(digits, index));
        }
        // An index past `u32::MAX` is out of range, not a budget failure.
        value = value
            .checked_mul(10)
            .and_then(|value| value.checked_add(u32::from(byte - b'0')))
            .ok_or_else(|| cursor.invalid_in(digits, index))?;
    }
    Ok(value)
}

/// Split `haystack` at the first occurrence of `needle`.
fn split_once<'a>(haystack: &'a [u8], needle: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let index = find(haystack, needle)?;
    Some((&haystack[..index], &haystack[index + needle.len()..]))
}

/// Split `haystack` at the last occurrence of `needle`.
fn rsplit_once<'a>(haystack: &'a [u8], needle: &[u8]) -> Option<(&'a [u8], &'a [u8])> {
    let index = rfind(haystack, needle)?;
    Some((&haystack[..index], &haystack[index + needle.len()..]))
}

#[cfg(test)]
mod tests;
