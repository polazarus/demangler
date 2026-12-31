//! Legacy (`_ZN...E`) front-end.
//!
//! The legacy encoding is a flat, length-prefixed path with no types: every
//! element is a name segment, and the trailing element is usually the rustc
//! hash. Parsing is iterative (no recursion, no backrefs) and only checks the
//! length arithmetic; `$`-escapes are decoded while building the node text.
//!
//! The symbol is read as bytes through [`crate::parse::Cursor`]: lengths count
//! bytes, so an element may hold any byte sequence, including one that is not
//! UTF-8. Escaping is the printer's job.
//!
//! Reference: `refs/rust/rustc-demangle/src/legacy.rs` (decoder) and
//! `refs/rust/rustc/compiler/rustc_symbol_mangling/src/legacy.rs` (encoder).

use alloc::vec::Vec;

use crate::arena::{NodeId, Range};
use crate::budget::ParseLimits;
use crate::parse::{Cursor, FailMode, Limits, PResult, State};

use super::arena::{Arena, Scratch, Text};
use super::node::{Builder, Kind, NodeData, Span};
use crate::ParseError;

/// The legacy mangling prefixes, longest first, with their text spelling.
const PREFIXES: [(&[u8], &str); 3] = [(b"__ZN", "__ZN"), (b"_ZN", "_ZN"), (b"ZN", "ZN")];

/// The legacy mangling prefix of `symbol`: its length and spelling.
pub(super) fn prefix(symbol: &[u8]) -> Option<(usize, &'static str)> {
    PREFIXES
        .iter()
        .find(|(prefix, _)| symbol.starts_with(prefix))
        .map(|&(prefix, text)| (prefix.len(), text))
}

/// Parse a legacy symbol, returning the path node and the end offset.
pub(super) fn parse(
    symbol: &[u8],
    prefix_len: usize,
    limits: ParseLimits,
    arena: &mut Arena,
    scratch: &mut Scratch,
) -> Result<(NodeId, usize), ParseError> {
    let mut state = State::new(Limits::input_only(limits.input));
    let mut input = Cursor::new(symbol, 0, &mut state)?;
    let _ = input.advance(prefix_len)?;

    // Elements are length-prefixed and the path ends at `E`; an element parser
    // that backtracks at `E` (or at any other byte) ends the list, and the
    // terminator check below rejects a missing `E`.
    let elements = &mut scratch.elements;
    elements.clear();
    loop {
        let checkpoint = input.checkpoint();
        match element(&mut input) {
            Ok(span) => elements.push(span),
            Err(fail) if fail.mode == FailMode::Backtrack => {
                input.reset(checkpoint);
                break;
            }
            Err(fail) => return Err(fail.into()),
        }
    }
    let _ = input.tag(b"E")?;
    let end = input.pos();

    let mut builder = Builder::new(limits, arena, &mut scratch.stack);
    let children = builder.list();
    let count = elements.len();
    for (index, &span) in elements.iter().enumerate() {
        let range = Range::new(span.start as usize, span.len() as usize);
        // Only the last element can be the trailing rustc hash.
        let is_hash = index + 1 == count && is_rust_hash(&symbol[range.bounds()]);
        let text = unescape(symbol, range, &mut builder);
        let data = NodeData::Hash(is_hash);
        let node = builder.node(Kind::LegacyElement, text, Some(span), data, &[])?;
        builder.push(node);
    }
    let span = Span {
        start: position(prefix_len),
        end: position(end),
    };
    let root = builder.node_with_list(
        Kind::LegacyPath,
        Text::NONE,
        Some(span),
        NodeData::None,
        children,
    )?;
    Ok((root, end))
}

/// The span of one length-prefixed path element, without the length.
fn element(input: &mut Cursor<'_, '_>) -> PResult<Span> {
    let len = input.decimal()?;
    let start = input.checkpoint();
    let _ = input.advance(len)?;
    let span = input.span(start);
    Ok(Span {
        start: span.start,
        end: span.end,
    })
}

/// `offset` as a span bound, saturating at `u32::MAX`.
fn position(offset: usize) -> u32 {
    u32::try_from(offset).unwrap_or(u32::MAX)
}

/// A rustc hash is `h` followed by hex digits.
fn is_rust_hash(raw: &[u8]) -> bool {
    raw.strip_prefix(b"h")
        .is_some_and(|digits| digits.iter().all(u8::is_ascii_hexdigit))
}

/// Decode the `$`-escapes of one path element.
///
/// An element that needs no rewriting stays where it is in the symbol. An
/// unrecognised escape ends decoding, and the rest is kept verbatim — exactly
/// like the reference printer. Bytes that are not part of an escape are copied
/// unchanged, so a non-UTF-8 element survives decoding.
fn unescape(symbol: &[u8], range: Range, builder: &mut Builder<'_>) -> Text {
    let element = &symbol[range.bounds()];
    // Fast path: only `..` and `$` are rewritten.
    if !element.contains(&b'$') && !element.windows(2).any(|pair| pair == b"..") {
        return Text::symbol(range.bounds().start, element.len());
    }
    let decoded = builder.generate(|out| {
        decode_escapes(element, out);
        Ok::<_, core::convert::Infallible>(())
    });
    match decoded {
        Ok(text) => text,
    }
}

/// Append `element` to `out`, decoded.
fn decode_escapes(element: &[u8], out: &mut Vec<u8>) {
    let mut rest = element;
    // A leading `_$` keeps the escape but drops the `_`.
    if rest.starts_with(b"_$") {
        rest = &rest[1..];
    }

    loop {
        if let Some(tail) = rest.strip_prefix(b".") {
            if let Some(tail) = tail.strip_prefix(b".") {
                out.extend_from_slice(b"::");
                rest = tail;
            } else {
                out.push(b'.');
                rest = tail;
            }
            continue;
        }

        let Some(tail) = rest.strip_prefix(b"$") else {
            match rest.iter().position(|&byte| byte == b'$' || byte == b'.') {
                Some(index) => {
                    out.extend_from_slice(&rest[..index]);
                    rest = &rest[index..];
                }
                None => break,
            }
            continue;
        };

        let Some(end) = tail.iter().position(|&byte| byte == b'$') else {
            break;
        };
        let escape = &tail[..end];
        let after = &tail[end + 1..];
        let Some(unescaped) = unescape_token(escape) else {
            break;
        };
        match unescaped {
            Unescaped::Text(text) => out.extend_from_slice(text),
            Unescaped::Char(c) => {
                let mut buf = [0_u8; 4];
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
        }
        rest = after;
    }

    out.extend_from_slice(rest);
}

/// The decoded form of a `$...$` escape.
enum Unescaped<'a> {
    /// A fixed replacement such as `$LT$` → `<`.
    Text(&'a [u8]),
    /// A `$u<hex>$` scalar value.
    Char(char),
}

/// Decode one escape, or `None` when it is unknown.
fn unescape_token(escape: &[u8]) -> Option<Unescaped<'_>> {
    let text: &[u8] = match escape {
        b"SP" => b"@",
        b"BP" => b"*",
        b"RF" => b"&",
        b"LT" => b"<",
        b"GT" => b">",
        b"LP" => b"(",
        b"RP" => b")",
        b"C" => b",",
        _ => {
            let digits = escape.strip_prefix(b"u")?;
            if digits.is_empty() {
                return None;
            }
            let value = digits.iter().try_fold(0_u32, |value, &byte| {
                let digit = match byte {
                    b'0'..=b'9' => u32::from(byte - b'0'),
                    b'a'..=b'f' => u32::from(byte - b'a') + 10,
                    _ => return None,
                };
                value.checked_mul(16)?.checked_add(digit)
            })?;
            let c = char::from_u32(value)?;
            // Control characters stay escaped.
            if c.is_control() {
                return None;
            }
            return Some(Unescaped::Char(c));
        }
    };
    Some(Unescaped::Text(text))
}

#[cfg(test)]
mod tests;
