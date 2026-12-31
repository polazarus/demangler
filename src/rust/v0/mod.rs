//! v0 (`_R...`) front-end.
//!
//! Recursive descent over the RFC 2603 grammar, mirroring the shape of
//! `rustc-demangle`'s parser: the same recursion points, the same depth limit
//! and the same checked base-62/decimal arithmetic. Backrefs are resolved
//! through a per-offset cache, so every reference to one encoded position
//! shares a single node and the graph becomes a DAG.
//!
//! The symbol is read as bytes through [`crate::parse::Cursor`]: every length
//! and every backref is a byte offset, and an identifier may hold bytes that
//! are not UTF-8. Escaping is the printer's job.
//!
//! The unstable `w` splat marker is accepted as a [`Kind::Splat`] wrapper, and
//! printed with the pinned reference's `#[rustc_splat] ` spelling.

use alloc::vec::Vec;

use crate::arena::NodeId;
use crate::budget::ParseLimits;
use crate::parse::{Checkpoint, Cursor, Limits, State};
use crate::{BudgetKind, ParseError};

use super::arena::{Arena, Scratch, Text};
use super::node::{
    AdtConstKind, Builder, ConstValueKind, ImplKind, Kind, List, Namespace, NodeData, PatternKind,
    Span,
};

/// The production a cached offset was parsed as.
///
/// A backref inherits the production of its context, and one byte offset can
/// be a valid path *and* a valid type, so the cache only reuses a node that was
/// parsed as the same production.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Production {
    /// A `path`.
    Path,
    /// A `type`.
    Type,
    /// A `const`.
    Const,
}

/// A v0 symbol split into its root path, instantiating crate and end offset.
pub(super) struct Parsed {
    /// The demangled root path.
    pub(super) root: NodeId,
    /// The instantiating crate, when the symbol carries one.
    pub(super) instantiating_crate: Option<NodeId>,
    /// Absolute offset in the original symbol, just past the last parsed byte.
    pub(super) end: usize,
}

/// The v0 mangling prefixes, longest first, with their text spelling.
const PREFIXES: [(&[u8], &str); 3] = [(b"__R", "__R"), (b"_R", "_R"), (b"R", "R")];

/// The v0 mangling prefix of `symbol`: its length and spelling.
pub(super) fn prefix(symbol: &[u8]) -> Option<(usize, &'static str)> {
    PREFIXES
        .iter()
        .find(|(prefix, _)| symbol.starts_with(prefix))
        .map(|&(prefix, text)| (prefix.len(), text))
}

/// Parse a v0 symbol, including its optional instantiating crate.
pub(super) fn parse(
    symbol: &[u8],
    prefix_len: usize,
    limits: ParseLimits,
    arena: &mut Arena,
    scratch: &mut Scratch,
) -> Result<Parsed, ParseError> {
    let mut state = State::new(Limits::input_only(limits.input));
    let input = Cursor::new(symbol, 0, &mut state)?;
    let mut parser = Parser::new(input, prefix_len, limits, arena, scratch)?;
    let root = parser.path()?;
    // The instantiating crate is another path, parsed for validation only.
    let instantiating_crate = if parser.peek().is_some_and(|tag| tag.is_ascii_uppercase()) {
        let path = parser.path()?;
        Some(parser.node(
            Kind::InstantiatingCrate,
            Text::NONE,
            None,
            NodeData::None,
            &[path],
        )?)
    } else {
        None
    };
    Ok(Parsed {
        root,
        instantiating_crate,
        end: parser.pos(),
    })
}

/// The `basic-type` table, printed verbatim.
pub(super) const fn basic_type(tag: u8) -> Option<&'static str> {
    Some(match tag {
        b'b' => "bool",
        b'c' => "char",
        b'e' => "str",
        b'u' => "()",
        b'a' => "i8",
        b's' => "i16",
        b'l' => "i32",
        b'x' => "i64",
        b'n' => "i128",
        b'i' => "isize",
        b'h' => "u8",
        b't' => "u16",
        b'm' => "u32",
        b'y' => "u64",
        b'o' => "u128",
        b'j' => "usize",
        b'f' => "f32",
        b'd' => "f64",
        b'z' => "!",
        b'p' => "_",
        b'v' => "...",
        _ => return None,
    })
}

/// The number that a node of a parsed symbol carries, read again from its span.
///
/// The parser accepted these bytes, so nothing is checked. Zero for a kind that has
/// no number.
pub(super) fn number(symbol: &[u8], kind: Kind, span: Span) -> u64 {
    let bytes = symbol.get(span.start as usize..).unwrap_or_default();
    // A `disambiguator` or a `binder` is optional, and one more than its digits say.
    let (digits, extra) = match (kind, bytes) {
        (Kind::Ident, [b's', digits @ ..])
        | (Kind::CrateRoot, [b'C', b's', digits @ ..])
        | (Kind::Dyn, [b'D', b'G', digits @ ..])
        | (Kind::Fn, [b'F', b'G', digits @ ..]) => (digits, 1),
        (Kind::Lifetime, [b'L', digits @ ..]) => (digits, 0),
        _ => return 0,
    };
    let mut value = 0_u64;
    for (index, &byte) in digits.iter().enumerate() {
        match digit_62(byte) {
            Some(digit) => value = value.wrapping_mul(62).wrapping_add(u64::from(digit)),
            // `_` alone is zero, and digits before it count from one.
            None => return value.wrapping_add(u64::from(index > 0) + extra),
        }
    }
    0
}

/// The value of each base-62 digit, and [`NOT_62`] for other bytes. A crate's
/// disambiguator is random, so branches on its digits would be mispredicted.
static DIGITS_62: [u8; 256] = {
    let mut values = [NOT_62; 256];
    let mut value = 0;
    while value < 62 {
        let digit = match value {
            0..10 => b'0' + value,
            10..36 => b'a' + value - 10,
            _ => b'A' + value - 36,
        };
        values[digit as usize] = value;
        value += 1;
    }
    values
};

const NOT_62: u8 = u8::MAX;

/// The value of a base-62 digit.
fn digit_62(byte: u8) -> Option<u8> {
    Some(DIGITS_62[usize::from(byte)]).filter(|&value| value != NOT_62)
}

/// True for the tags whose const literal is an integer with a type suffix.
const fn is_integer_type(tag: u8) -> bool {
    matches!(
        tag,
        b'h' | b't' | b'm' | b'y' | b'o' | b'j' | b'a' | b's' | b'l' | b'x' | b'n' | b'i'
    )
}

/// True for the integer tags that may carry the `n` (negative) marker.
const fn is_signed_integer_type(tag: u8) -> bool {
    matches!(tag, b'a' | b's' | b'l' | b'x' | b'n' | b'i')
}

/// A parsed identifier.
struct Ident {
    /// The `s` disambiguator, zero when the encoding carried none.
    disambiguator: u64,
    /// The printed name: symbol bytes, or a punycode decoding.
    text: Text,
    /// True when the name has no bytes.
    is_empty: bool,
    /// True when the encoding carried the `u` (punycode) marker.
    punycode: bool,
    /// The span of the whole identifier, disambiguator included.
    span: Span,
}

/// Decode a punycode identifier (RFC 3492).
///
/// `ascii` is the part before the last `_` and `punycode` the rest. A
/// malformed encoding produces the `punycode{ascii-punycode}` fallback text;
/// an ASCII part that is not UTF-8 takes the same fallback, which keeps its
/// bytes verbatim. The decoded name has no length cap: every insertion shifts
/// the chars after it, and that shift is charged to the work budget through
/// `builder`, so a long name costs its quadratic decoding in work units
/// instead of being refused at a fixed length.
fn decode_punycode(
    ascii: &[u8],
    punycode: &[u8],
    builder: &mut Builder<'_>,
) -> Result<Text, ParseError> {
    let Ok(ascii_text) = core::str::from_utf8(ascii) else {
        return punycode_fallback(ascii, punycode, builder);
    };
    let mut out: Vec<char> = Vec::new();
    let mut budget = Ok(());
    let decoded = punycode_decode(ascii_text, punycode, |index, c| {
        if index > out.len() {
            return Err(());
        }
        if let Err(error) = builder.charge(out.len() - index + 1) {
            budget = Err(error);
            return Err(());
        }
        out.insert(index, c);
        Ok(())
    });
    budget?;
    if decoded.is_err() {
        return punycode_fallback(ascii, punycode, builder);
    }
    builder.generate(|text| {
        let mut buf = [0_u8; 4];
        for c in out {
            text.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
        }
        Ok(())
    })
}

/// The reference's `punycode{ascii-punycode}` fallback text, as raw bytes.
fn punycode_fallback(
    ascii: &[u8],
    punycode: &[u8],
    builder: &mut Builder<'_>,
) -> Result<Text, ParseError> {
    builder.generate(|text| {
        text.extend_from_slice(b"punycode{");
        if !ascii.is_empty() {
            text.extend_from_slice(ascii);
            text.push(b'-');
        }
        text.extend_from_slice(punycode);
        text.push(b'}');
        Ok(())
    })
}

/// Decode RFC 3492 punycode, reporting every insertion through `insert`.
///
/// `insert` returns `Err` to abort the decoding. Ported from the reference
/// decoder, including its overflow checks.
#[expect(
    clippy::many_single_char_names,
    reason = "the variable names follow RFC 3492's decoding procedure"
)]
fn punycode_decode<F>(ascii: &str, punycode: &[u8], mut insert: F) -> Result<(), ()>
where
    F: FnMut(usize, char) -> Result<(), ()>,
{
    let mut punycode_bytes = punycode.iter().copied().peekable();
    if punycode_bytes.peek().is_none() {
        return Err(());
    }

    let mut len = 0_usize;

    // The ASCII part comes first, unencoded.
    for c in ascii.chars() {
        insert(len, c)?;
        len += 1;
    }

    // Punycode parameters and initial state.
    let base = 36_usize;
    let t_min = 1_usize;
    let t_max = 26_usize;
    let skew = 38_usize;
    let mut damp = 700_usize;
    let mut bias = 72_usize;
    let mut i = 0_usize;
    let mut n = 0x80_usize;

    loop {
        // Read one delta value.
        let mut delta = 0_usize;
        let mut w = 1_usize;
        let mut k = 0_usize;
        loop {
            k += base;
            let t = k.saturating_sub(bias).clamp(t_min, t_max);

            let digit = match punycode_bytes.next() {
                Some(digit @ b'a'..=b'z') => digit - b'a',
                Some(digit @ b'0'..=b'9') => 26 + (digit - b'0'),
                _ => return Err(()),
            };
            let digit = usize::from(digit);
            delta = delta
                .checked_add(digit.checked_mul(w).ok_or(())?)
                .ok_or(())?;
            if digit < t {
                break;
            }
            w = w.checked_mul(base - t).ok_or(())?;
        }

        // Compute the new insert position and character.
        len += 1;
        i = i.checked_add(delta).ok_or(())?;
        n = n.checked_add(i / len).ok_or(())?;
        i %= len;

        let scalar = u32::try_from(n).ok().and_then(char::from_u32).ok_or(())?;
        insert(i, scalar)?;
        i += 1;

        if punycode_bytes.peek().is_none() {
            return Ok(());
        }

        // Perform bias adaptation.
        delta /= damp;
        damp = 2;
        delta += delta / len;
        let mut k = 0_usize;
        while delta > ((base - t_min) * t_max) / 2 {
            delta /= base - t_min;
            k += base;
        }
        bias = k + ((base - t_min + 1) * delta) / (delta + skew);
    }
}

/// The value of one lowercase hex nibble.
const fn hex_value(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

/// Decode the integer value of a hex-nibble string, like the reference.
fn parse_uint(nibbles: &[u8]) -> Option<u64> {
    let trimmed = match nibbles.iter().position(|&byte| byte != b'0') {
        Some(index) => &nibbles[index..],
        None => &[],
    };
    if trimmed.len() > 16 {
        return None;
    }
    trimmed.iter().try_fold(0_u64, |value, &byte| {
        value
            .checked_mul(16)?
            .checked_add(u64::from(hex_value(byte)?))
    })
}

/// Append the bytes a hex-nibble string spells, like the reference.
///
/// The nibbles are arbitrary bytes: a literal that is not UTF-8 is kept as
/// bytes and escaped by the printer, never replaced. `start` is the symbol
/// offset of `nibbles`, for error offsets.
fn parse_str(nibbles: &[u8], start: usize, decoded: &mut Vec<u8>) -> Result<(), ParseError> {
    if !nibbles.len().is_multiple_of(2) {
        return Err(ParseError::invalid_at(start + nibbles.len()));
    }
    for (index, pair) in nibbles.as_chunks::<2>().0.iter().enumerate() {
        let at = start + 2 * index;
        let high = hex_value(pair[0]).ok_or_else(|| ParseError::invalid_at(at))?;
        let low = hex_value(pair[1]).ok_or_else(|| ParseError::invalid_at(at + 1))?;
        decoded.push(high << 4 | low);
    }
    Ok(())
}

/// A byte cursor over one v0 symbol.
struct Parser<'a, 's, 'p> {
    /// The symbol bytes, positioned just past the mangling prefix.
    input: Cursor<'a, 's>,
    /// Length of the mangling prefix: backref indices are offsets into the
    /// encoding, which starts just past it.
    base: usize,
    /// Current recursion depth.
    depth: usize,
    /// Maximum recursion depth this parse accepts.
    max_depth: usize,
    /// Node and work budget accounting.
    builder: Builder<'p>,
    /// Where `cache` has each absolute offset; see [`Scratch::cached`].
    cached: &'p mut Vec<u32>,
    /// The latest node parsed at an offset; see [`Scratch::cache`]. A cache hit
    /// must advance the cursor, otherwise a caller parsing at an already-seen
    /// offset would stop making progress.
    cache: &'p mut Vec<(Production, NodeId, usize)>,
    /// Late-bound lifetimes in scope for the current production.
    binder_depth: u64,
}

impl<'a, 's, 'p> Parser<'a, 's, 'p> {
    /// A malformed-input error at the current position.
    fn invalid(&self) -> ParseError {
        self.input.invalid()
    }

    /// A budget error of `kind` at the current position.
    fn budget(&self, kind: BudgetKind) -> ParseError {
        self.input.budget(kind)
    }

    /// Start parsing `symbol` just past its v0 prefix.
    fn new(
        mut input: Cursor<'a, 's>,
        prefix_len: usize,
        limits: ParseLimits,
        arena: &'p mut Arena,
        scratch: &'p mut Scratch,
    ) -> Result<Self, ParseError> {
        let len = input.remaining().len();
        let _ = input.advance(prefix_len)?;
        // Paths always start with an uppercase tag.
        if !input.peek().is_some_and(|tag| tag.is_ascii_uppercase()) {
            return Err(input.invalid());
        }
        let Scratch {
            stack,
            cached,
            cache,
            ..
        } = scratch;
        stack.clear();
        cached.clear();
        cached.resize(len, 0);
        cache.clear();
        Ok(Self {
            input,
            base: prefix_len,
            depth: 0,
            max_depth: limits.depth,
            builder: Builder::new(limits, arena, stack),
            cached,
            cache,
            binder_depth: 0,
        })
    }

    /// Build a node, charging the budgets.
    fn node(
        &mut self,
        kind: Kind,
        text: Text,
        span: Option<Span>,
        data: NodeData<'_>,
        children: &[NodeId],
    ) -> Result<NodeId, ParseError> {
        self.debug_check_number(kind, span, data);
        self.builder.node(kind, text, span, data, children)
    }

    /// Where debug assertions are on, check that [`number`] finds what was parsed.
    fn debug_check_number(&self, kind: Kind, span: Option<Span>, data: NodeData<'_>) {
        if cfg!(debug_assertions)
            && let NodeData::Disambiguator(parsed)
            | NodeData::Lifetime(parsed)
            | NodeData::Binder(parsed)
            | NodeData::Function { binder: parsed, .. } = data
        {
            let symbol = self.input.bytes_between(0, self.input.input_len());
            let found = symbol
                .zip(span)
                .map(|(symbol, span)| number(symbol, kind, span));
            assert_eq!(found, Some(parsed), "the number of a {kind:?}");
        }
    }

    /// Build a childless node spanning `start..self.pos()`.
    fn leaf(
        &mut self,
        kind: Kind,
        text: Text,
        start: Checkpoint,
        data: NodeData<'_>,
    ) -> Result<NodeId, ParseError> {
        let span = self.span(start);
        self.node(kind, text, Some(span), data, &[])
    }

    /// Build a node spanning `start..self.pos()` with a list of children.
    fn listed(
        &mut self,
        kind: Kind,
        text: Text,
        start: Checkpoint,
        data: NodeData<'_>,
        list: List,
    ) -> Result<NodeId, ParseError> {
        let span = self.span(start);
        self.debug_check_number(kind, Some(span), data);
        self.builder
            .node_with_list(kind, text, Some(span), data, list)
    }

    /// The offset of the next unread byte in the symbol.
    const fn pos(&self) -> usize {
        self.input.pos()
    }

    /// The span of `start..self.pos()`.
    fn span(&self, start: Checkpoint) -> Span {
        let span = self.input.span(start);
        Span {
            start: span.start,
            end: span.end,
        }
    }

    /// The span of the byte range `start..end`.
    fn span_of(start: usize, end: usize) -> Span {
        Span {
            start: offset(start),
            end: offset(end),
        }
    }

    /// Enter one recursion level.
    fn push_depth(&mut self) -> Result<(), ParseError> {
        self.depth = self.depth.saturating_add(1);
        if self.depth > self.max_depth {
            return Err(self.budget(BudgetKind::ParseDepth));
        }
        Ok(())
    }

    /// Leave one recursion level.
    const fn pop_depth(&mut self) {
        self.depth = self.depth.saturating_sub(1);
    }

    /// The next byte, without consuming it.
    fn peek(&self) -> Option<u8> {
        self.input.peek()
    }

    /// Consume `byte` if it is next.
    fn eat(&mut self, byte: u8) -> bool {
        if self.peek() == Some(byte) {
            let _ = self.input.advance(1);
            true
        } else {
            false
        }
    }

    /// Consume and return the next byte.
    fn bump(&mut self) -> Result<u8, ParseError> {
        let byte = self.peek().ok_or_else(|| self.invalid())?;
        let _ = self.input.advance(1)?;
        Ok(byte)
    }

    /// Consume a decimal digit.
    fn digit_10(&mut self) -> Result<u8, ParseError> {
        match self.peek() {
            Some(digit @ b'0'..=b'9') => {
                let _ = self.input.advance(1)?;
                Ok(digit - b'0')
            }
            _ => Err(self.invalid()),
        }
    }

    /// Consume a base-62 digit.
    fn digit_62(&mut self) -> Result<u8, ParseError> {
        let digit = self
            .peek()
            .and_then(digit_62)
            .ok_or_else(|| self.invalid())?;
        let _ = self.input.advance(1)?;
        Ok(digit)
    }

    /// A base-62 number terminated by `_`; `_` alone is zero.
    fn integer_62(&mut self) -> Result<u64, ParseError> {
        if self.eat(b'_') {
            return Ok(0);
        }
        let mut value: u64 = 0;
        while !self.eat(b'_') {
            let digit = u64::from(self.digit_62()?);
            value = value.checked_mul(62).ok_or_else(|| self.invalid())?;
            value = value.checked_add(digit).ok_or_else(|| self.invalid())?;
        }
        value.checked_add(1).ok_or_else(|| self.invalid())
    }

    /// `tag` + base-62 + 1, or zero when the tag is absent.
    fn opt_integer_62(&mut self, tag: u8) -> Result<u64, ParseError> {
        if !self.eat(tag) {
            return Ok(0);
        }
        self.integer_62()?
            .checked_add(1)
            .ok_or_else(|| self.invalid())
    }

    /// A `disambiguator`: `s` + base-62 + 1.
    fn disambiguator(&mut self) -> Result<u64, ParseError> {
        self.opt_integer_62(b's')
    }

    /// A `namespace` tag.
    fn namespace(&mut self) -> Result<Namespace, ParseError> {
        Ok(match self.bump()? {
            b'C' => Namespace::Closure,
            b'S' => Namespace::Shim,
            tag @ b'A'..=b'Z' => Namespace::Other(char::from(tag)),
            b'a'..=b'z' => Namespace::Internal,
            _ => return Err(self.invalid()),
        })
    }

    /// An `identifier`: optional disambiguator, then the name.
    fn ident(&mut self) -> Result<Ident, ParseError> {
        let start = self.input.checkpoint();
        let disambiguator = self.disambiguator()?;
        let is_punycode = self.eat(b'u');
        // The reference stops reading the length after a leading zero, so the
        // loop is written out rather than shared with the legacy front-end.
        let mut len = usize::from(self.digit_10()?);
        if len != 0 {
            while let Ok(digit) = self.digit_10() {
                len = len.checked_mul(10).ok_or_else(|| self.invalid())?;
                len = len
                    .checked_add(usize::from(digit))
                    .ok_or_else(|| self.invalid())?;
            }
        }
        // Skip the optional `_` separator between the length and the bytes.
        let _ = self.eat(b'_');
        let raw = self.input.advance(len)?;
        let text = if is_punycode {
            // The last `_` separates the ASCII part from the punycode part.
            let (ascii, punycode) = raw.iter().rposition(|&byte| byte == b'_').map_or_else(
                || (&[][..], raw),
                |index| (&raw[..index], &raw[index + 1..]),
            );
            if punycode.is_empty() {
                return Err(self.invalid());
            }
            decode_punycode(ascii, punycode, &mut self.builder)?
        } else {
            Text::symbol(self.pos() - len, len)
        };
        Ok(Ident {
            disambiguator,
            text,
            is_empty: raw.is_empty(),
            punycode: is_punycode,
            span: self.span(start),
        })
    }

    /// A `path`.
    fn path(&mut self) -> Result<NodeId, ParseError> {
        self.enter(Production::Path)
    }

    /// A `type`.
    fn ty(&mut self) -> Result<NodeId, ParseError> {
        self.enter(Production::Type)
    }

    /// A `const`.
    fn const_value(&mut self) -> Result<NodeId, ParseError> {
        self.enter(Production::Const)
    }

    /// Parse the production at the cursor, reusing a cached node when the same
    /// production was already parsed at this offset.
    fn enter(&mut self, production: Production) -> Result<NodeId, ParseError> {
        // Charge every production entry, including cache hits, so total parser
        // work is bounded even when a caller re-enters cached spans.
        self.builder.charge(1)?;
        let start = self.pos();
        let checkpoint = self.input.checkpoint();
        if let Some(&(cached, node, end)) = self.cached_at(start)
            && cached == production
        {
            let skip = end.checked_sub(start).ok_or_else(|| self.invalid())?;
            let _ = self.input.advance(skip)?;
            return Ok(node);
        }
        let node = match production {
            Production::Path => self.path_inner(checkpoint)?,
            Production::Type => self.type_inner(checkpoint)?,
            Production::Const => self.const_inner(checkpoint)?,
        };
        let end = self.pos();
        self.remember(start, (production, node, end));
        Ok(node)
    }

    /// Cache the production parsed at the absolute offset `start`.
    ///
    /// Another production at the same offset replaces the entry, so the cache
    /// never outgrows the input.
    fn remember(&mut self, start: usize, entry: (Production, NodeId, usize)) {
        let Some(slot) = self.cached.get_mut(start) else {
            return;
        };
        let known = usize::try_from(*slot)
            .ok()
            .and_then(|slot| self.cache.get_mut(slot.checked_sub(1)?));
        if let Some(known) = known {
            *known = entry;
        } else if let Ok(next) = u32::try_from(self.cache.len() + 1) {
            self.cache.push(entry);
            *slot = next;
        }
    }

    /// The latest production parsed at the absolute offset `start`.
    fn cached_at(&self, start: usize) -> Option<&(Production, NodeId, usize)> {
        let entry = usize::try_from(*self.cached.get(start)?).ok()?;
        self.cache.get(entry.checked_sub(1)?)
    }

    /// Parse a `path` whose first tag is at `start`.
    fn path_inner(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        self.push_depth()?;
        let node = self.path_body(start);
        self.pop_depth();
        node
    }

    /// The body of [`Parser::path_inner`].
    fn path_body(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        match self.bump()? {
            b'C' => {
                let disambiguator = self.disambiguator()?;
                let ident = self.ident()?;
                self.leaf(
                    Kind::CrateRoot,
                    ident.text,
                    start,
                    NodeData::Disambiguator(disambiguator),
                )
            }
            b'N' => {
                let namespace = self.namespace()?;
                let parent = self.path()?;
                let ident = self.ident()?;
                let ident = self.node(
                    Kind::Ident,
                    ident.text,
                    Some(ident.span),
                    NodeData::Disambiguator(ident.disambiguator),
                    &[],
                )?;
                self.node(
                    Kind::Nested,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::Namespace(namespace),
                    &[parent, ident],
                )
            }
            tag @ (b'M' | b'X' | b'Y') => {
                let kind = match tag {
                    b'M' => ImplKind::Inherent,
                    b'X' => ImplKind::TraitImpl,
                    _ => ImplKind::TraitDef,
                };
                let children = self.builder.list();
                if kind != ImplKind::TraitDef {
                    // The impl path's own disambiguator is never printed; the
                    // path itself is kept for inspection.
                    let _ = self.disambiguator()?;
                    let child = self.path()?;
                    self.builder.push(child);
                }
                let child = self.ty()?;
                self.builder.push(child);
                if kind != ImplKind::Inherent {
                    let child = self.path()?;
                    self.builder.push(child);
                }
                self.listed(
                    Kind::Impl,
                    Text::NONE,
                    start,
                    NodeData::Impl(kind),
                    children,
                )
            }
            b'I' => {
                let base = self.path()?;
                let children = self.builder.list();
                self.builder.push(base);
                while !self.eat(b'E') {
                    let child = self.generic_arg()?;
                    self.builder.push(child);
                }
                self.listed(
                    Kind::GenericArgs,
                    Text::NONE,
                    start,
                    NodeData::None,
                    children,
                )
            }
            b'B' => {
                let target = self.backref()?;
                self.enter_at(target, Production::Path)
            }
            _ => Err(self.invalid()),
        }
    }

    /// A `generic-arg`: lifetime, const or type.
    fn generic_arg(&mut self) -> Result<NodeId, ParseError> {
        if self.eat(b'L') {
            self.lifetime()
        } else if self.eat(b'K') {
            self.const_value()
        } else {
            self.ty()
        }
    }

    /// A `lifetime`: `L` + base-62. The caller consumes the `L`.
    fn lifetime(&mut self) -> Result<NodeId, ParseError> {
        let start = self.pos().saturating_sub(1);
        let index = self.integer_62()?;
        if index > self.binder_depth {
            return Err(self.invalid());
        }
        let span = Self::span_of(start, self.pos());
        self.node(
            Kind::Lifetime,
            Text::NONE,
            Some(span),
            NodeData::Lifetime(index),
            &[],
        )
    }

    /// Resolve a `backref` whose `B` tag was just consumed.
    ///
    /// Returns the offset of the target production.
    fn backref(&mut self) -> Result<usize, ParseError> {
        self.builder.charge(1)?;
        // Backref indices count from the start of the encoding.
        let backref_offset = self.pos().saturating_sub(self.base).saturating_sub(1);
        let target = usize::try_from(self.integer_62()?).map_err(|_| self.invalid())?;
        // Backrefs must point strictly before themselves, which makes cycles
        // impossible by construction.
        if target >= backref_offset {
            return Err(self.invalid());
        }
        // The reference re-parses the target at the backref site's depth, so a
        // chain of backrefs is depth-limited.
        self.push_depth()?;
        Ok(target)
    }

    /// Parse `production` at `offset`, then leave the backref's depth level.
    fn enter_at(&mut self, offset: usize, production: Production) -> Result<NodeId, ParseError> {
        let saved = self.input.checkpoint();
        self.input.seek(self.base.saturating_add(offset))?;
        let node = self.enter(production);
        self.input.reset(saved);
        self.pop_depth();
        node
    }

    /// Parse a `type` whose first tag is at `start`.
    fn type_inner(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        // The unstable splat marker prefixes a type. The reference consumes at
        // most one marker per type, so `ww...` is invalid rather than nested.
        if self.eat(b'w') {
            if self.peek() == Some(b'w') {
                return Err(self.invalid());
            }
            let ty = self.ty()?;
            return self.node(
                Kind::Splat,
                Text::NONE,
                Some(self.span(start)),
                NodeData::None,
                &[ty],
            );
        }
        let tag = self.bump()?;
        if basic_type(tag).is_some() {
            return self.leaf(Kind::BasicType, Text::NONE, start, NodeData::None);
        }
        self.push_depth()?;
        let node = self.type_body(tag, start);
        self.pop_depth();
        node
    }

    /// The body of [`Parser::type_inner`], after its tag.
    fn type_body(&mut self, tag: u8, start: Checkpoint) -> Result<NodeId, ParseError> {
        match tag {
            b'R' | b'Q' => {
                let children = self.builder.list();
                if self.eat(b'L') {
                    let child = self.lifetime()?;
                    self.builder.push(child);
                }
                let child = self.ty()?;
                self.builder.push(child);
                self.listed(
                    Kind::Ref,
                    Text::NONE,
                    start,
                    NodeData::Mutability(tag == b'Q'),
                    children,
                )
            }
            b'P' | b'O' => {
                let pointee = self.ty()?;
                self.node(
                    Kind::RawPtr,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::Mutability(tag == b'O'),
                    &[pointee],
                )
            }
            b'A' => {
                let element = self.ty()?;
                let len = self.const_value()?;
                self.node(
                    Kind::Array,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::None,
                    &[element, len],
                )
            }
            b'S' => {
                let element = self.ty()?;
                self.node(
                    Kind::Slice,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::None,
                    &[element],
                )
            }
            b'T' => {
                let children = self.builder.list();
                while !self.eat(b'E') {
                    let child = self.ty()?;
                    self.builder.push(child);
                }
                self.listed(Kind::Tuple, Text::NONE, start, NodeData::None, children)
            }
            b'B' => {
                let target = self.backref()?;
                self.enter_at(target, Production::Type)
            }
            b'F' => self.fn_sig(start),
            b'D' => self.dyn_bounds(start),
            b'W' => {
                let ty = self.ty()?;
                let pattern = self.pattern()?;
                self.node(
                    Kind::PatternType,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::None,
                    &[ty, pattern],
                )
            }
            // Every other tag starts a path, which `type_inner` already
            // consumed the first byte of.
            _ => {
                self.input.reset(start);
                self.path()
            }
        }
    }

    /// A `fn-sig`: `[binder] ["U"] ["K" abi] {type} "E" type`.
    fn fn_sig(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        let binder = self.opt_integer_62(b'G')?;
        let is_unsafe = self.eat(b'U');
        let abi = if self.eat(b'K') {
            if self.eat(b'C') {
                Text::symbol(self.pos() - 1, 1)
            } else {
                // An ABI name is a plain identifier: the reference rejects an
                // empty name and a punycode one.
                let ident = self.ident()?;
                if ident.is_empty || ident.punycode {
                    return Err(self.invalid());
                }
                ident.text
            }
        } else {
            Text::NONE
        };
        let outer_binder = self.binder_depth;
        self.binder_depth = self.binder_depth.saturating_add(binder);
        let children = self.builder.list();
        while !self.eat(b'E') {
            let child = self.ty()?;
            self.builder.push(child);
        }
        // A bare `u` tag is `()`; the reference prints no `-> ()` for it.
        let ret_elided = self.peek() == Some(b'u');
        let child = self.ty()?;
        self.builder.push(child);
        self.binder_depth = outer_binder;
        self.listed(
            Kind::Fn,
            abi,
            start,
            NodeData::Function {
                binder,
                is_unsafe,
                abi: None,
                ret_elided,
            },
            children,
        )
    }

    /// A `dyn-bounds`: `[binder] {dyn-trait} "E" "L" <base-62>`.
    fn dyn_bounds(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        let binder = self.opt_integer_62(b'G')?;
        let outer_binder = self.binder_depth;
        self.binder_depth = self.binder_depth.saturating_add(binder);
        let children = self.builder.list();
        while !self.eat(b'E') {
            let child = self.dyn_trait()?;
            self.builder.push(child);
        }
        self.binder_depth = outer_binder;
        if !self.eat(b'L') {
            return Err(self.invalid());
        }
        let child = self.lifetime()?;
        self.builder.push(child);
        self.listed(
            Kind::Dyn,
            Text::NONE,
            start,
            NodeData::Binder(binder),
            children,
        )
    }

    /// A `dyn-trait`: a path followed by its `p` associated bindings.
    fn dyn_trait(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.checkpoint();
        let path = self.path()?;
        let children = self.builder.list();
        self.builder.push(path);
        loop {
            let binding_start = self.input.checkpoint();
            if !self.eat(b'p') {
                break;
            }
            let ident = self.ident()?;
            let name = self.node(
                Kind::Ident,
                ident.text,
                Some(ident.span),
                NodeData::Disambiguator(ident.disambiguator),
                &[],
            )?;
            let value = if self.eat(b'K') {
                self.const_value()?
            } else {
                self.ty()?
            };
            let child = self.node(
                Kind::DynAssocBinding,
                Text::NONE,
                Some(self.span(binding_start)),
                NodeData::None,
                &[name, value],
            )?;
            self.builder.push(child);
        }
        self.listed(Kind::DynTrait, Text::NONE, start, NodeData::None, children)
    }

    /// A `pattern`: a range, an or-pattern or `!null`.
    fn pattern(&mut self) -> Result<NodeId, ParseError> {
        let start = self.input.checkpoint();
        let children = self.builder.list();
        let kind = match self.bump()? {
            b'R' => {
                let low = self.const_value()?;
                let high = self.const_value()?;
                self.builder.push(low);
                self.builder.push(high);
                PatternKind::Range
            }
            b'O' => {
                self.push_depth()?;
                while !self.eat(b'E') {
                    let child = self.pattern()?;
                    self.builder.push(child);
                }
                self.pop_depth();
                PatternKind::Or
            }
            b'N' => PatternKind::NeverNull,
            _ => return Err(self.invalid()),
        };
        self.listed(
            Kind::Pattern,
            Text::NONE,
            start,
            NodeData::Pattern(kind),
            children,
        )
    }

    /// Parse a `const` whose first tag is at `start`.
    fn const_inner(&mut self, start: Checkpoint) -> Result<NodeId, ParseError> {
        let tag = self.bump()?;
        self.push_depth()?;
        let node = self.const_body(tag, start);
        self.pop_depth();
        node
    }

    /// The body of [`Parser::const_inner`], after its tag.
    #[expect(
        clippy::too_many_lines,
        reason = "one match arm per grammar production"
    )]
    fn const_body(&mut self, tag: u8, start: Checkpoint) -> Result<NodeId, ParseError> {
        match tag {
            b'p' => {
                let value = self.leaf(
                    Kind::ConstValue,
                    Text::NONE,
                    start,
                    NodeData::Const(ConstValueKind::Placeholder),
                )?;
                self.const_node(start, &[value])
            }
            _ if is_integer_type(tag) => {
                let ty = self.leaf(Kind::BasicType, Text::NONE, start, NodeData::None)?;
                let negative = is_signed_integer_type(tag) && self.eat(b'n');
                let (nibbles, span) = self.nibbles()?;
                let value = self.node(
                    Kind::ConstValue,
                    Text::symbol(span.start as usize, nibbles.len()),
                    Some(span),
                    NodeData::Const(ConstValueKind::Integer { negative }),
                    &[],
                )?;
                self.const_node(start, &[ty, value])
            }
            b'b' => {
                let (nibbles, span) = self.nibbles()?;
                let flag = match parse_uint(nibbles) {
                    Some(0) => false,
                    Some(1) => true,
                    _ => return Err(self.invalid()),
                };
                let value = self.node(
                    Kind::ConstValue,
                    Text::NONE,
                    Some(span),
                    NodeData::Const(ConstValueKind::Bool(flag)),
                    &[],
                )?;
                self.const_node(start, &[value])
            }
            b'c' => {
                let (nibbles, span) = self.nibbles()?;
                let c = parse_uint(nibbles)
                    .and_then(|value| u32::try_from(value).ok())
                    .and_then(char::from_u32)
                    .ok_or_else(|| self.invalid())?;
                let mut buf = [0_u8; 4];
                let utf8 = c.encode_utf8(&mut buf).as_bytes();
                let text = self.builder.generate(|text| {
                    text.extend_from_slice(utf8);
                    Ok::<_, ParseError>(())
                })?;
                let value = self.node(
                    Kind::ConstValue,
                    text,
                    Some(span),
                    NodeData::Const(ConstValueKind::Char),
                    &[],
                )?;
                self.const_node(start, &[value])
            }
            b'e' => {
                let (nibbles, span) = self.nibbles()?;
                let text = self
                    .builder
                    .generate(|text| parse_str(nibbles, span.start as usize, text))?;
                let value = self.node(
                    Kind::ConstValue,
                    text,
                    Some(span),
                    NodeData::Const(ConstValueKind::Str),
                    &[],
                )?;
                self.const_node(start, &[value])
            }
            // `Re` is a `&str` literal; every other `R`/`Q` wraps a const.
            b'R' | b'Q' => {
                if tag == b'R' && self.eat(b'e') {
                    let (nibbles, span) = self.nibbles()?;
                    let text = self
                        .builder
                        .generate(|text| parse_str(nibbles, span.start as usize, text))?;
                    let value = self.node(
                        Kind::ConstValue,
                        text,
                        Some(span),
                        NodeData::Const(ConstValueKind::StrRef),
                        &[],
                    )?;
                    return self.const_node(start, &[value]);
                }
                let inner = self.const_value()?;
                let value = self.node(
                    Kind::ConstValue,
                    Text::NONE,
                    Some(self.span(start)),
                    NodeData::Const(ConstValueKind::Ref {
                        mutability: tag == b'Q',
                    }),
                    &[inner],
                )?;
                self.const_node(start, &[value])
            }
            b'A' | b'T' => {
                let children = self.builder.list();
                while !self.eat(b'E') {
                    let child = self.const_value()?;
                    self.builder.push(child);
                }
                let kind = if tag == b'A' {
                    ConstValueKind::Array
                } else {
                    ConstValueKind::Tuple
                };
                let value = self.listed(
                    Kind::ConstValue,
                    Text::NONE,
                    start,
                    NodeData::Const(kind),
                    children,
                )?;
                self.const_node(start, &[value])
            }
            b'V' => {
                let path = self.path()?;
                let children = self.builder.list();
                self.builder.push(path);
                let kind = match self.bump()? {
                    b'U' => AdtConstKind::Unit,
                    b'T' => {
                        while !self.eat(b'E') {
                            let child = self.const_value()?;
                            self.builder.push(child);
                        }
                        AdtConstKind::Tuple
                    }
                    b'S' => {
                        loop {
                            let field_start = self.input.checkpoint();
                            if self.eat(b'E') {
                                break;
                            }
                            let ident = self.ident()?;
                            let name = self.node(
                                Kind::Ident,
                                ident.text,
                                Some(ident.span),
                                NodeData::Disambiguator(ident.disambiguator),
                                &[],
                            )?;
                            let value = self.const_value()?;
                            let child = self.node(
                                Kind::AdtField,
                                Text::NONE,
                                Some(self.span(field_start)),
                                NodeData::None,
                                &[name, value],
                            )?;
                            self.builder.push(child);
                        }
                        AdtConstKind::Struct
                    }
                    _ => return Err(self.invalid()),
                };
                let value = self.listed(
                    Kind::ConstValue,
                    Text::NONE,
                    start,
                    NodeData::Const(ConstValueKind::Adt(kind)),
                    children,
                )?;
                self.const_node(start, &[value])
            }
            b'B' => {
                let target = self.backref()?;
                self.enter_at(target, Production::Const)
            }
            _ => Err(self.invalid()),
        }
    }

    /// A `Const` node wrapping `children`, spanning `start..self.pos()`.
    fn const_node(&mut self, start: Checkpoint, children: &[NodeId]) -> Result<NodeId, ParseError> {
        self.node(
            Kind::Const,
            Text::NONE,
            Some(self.span(start)),
            NodeData::None,
            children,
        )
    }

    /// A run of lowercase hex nibbles terminated by `_`, with the span of the
    /// digits alone.
    fn nibbles(&mut self) -> Result<(&'a [u8], Span), ParseError> {
        let start = self.pos();
        let nibbles = self.hex_nibbles()?;
        let span = Self::span_of(start, self.pos().saturating_sub(1));
        Ok((nibbles, span))
    }

    /// A run of lowercase hex nibbles terminated by `_`.
    fn hex_nibbles(&mut self) -> Result<&'a [u8], ParseError> {
        let start = self.pos();
        loop {
            match self.bump()? {
                b'0'..=b'9' | b'a'..=b'f' => {}
                b'_' => break,
                _ => return Err(self.invalid()),
            }
        }
        self.input
            .bytes_between(start, self.pos().saturating_sub(1))
            .ok_or_else(|| self.invalid())
    }
}

/// `offset` as a span bound, saturating at `u32::MAX`.
fn offset(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests;
