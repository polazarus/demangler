//! Bounded parser for Ada/GNAT external names.
//!
//! GNAT encodes a library-unit or subprogram name by replacing every `.` with
//! `__` and lowercasing the Ada identifier. The parser accepts exactly that
//! user-level spelling plus the compiler suffixes that GNAT's sources document:
//! operators, homonyms, protected operations, entries, tasks, elaboration and the
//! subprograms made for a type. Other suffixes are rejected rather than guessed.
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a symbol name
//! is a byte string, so the parser never requires the whole input to be UTF-8.
//! Ada identifiers in external names are ASCII lowercase letters, digits and
//! `_`; anything else is rejected. That is also why a compiler suffix can be
//! recognised safely: an uppercase byte can never be part of a user identifier.

use super::Ast;
use super::node::{Kind, MAX_INPUT_LEN, NodeData, ParseLimits, Stored, Suffix, Tree, TypeSupport};
use crate::parse::{Cursor, State};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// Parse an Ada/GNAT external name from raw bytes within `limits`.
pub fn parse_bytes(symbol: &[u8], limits: ParseLimits) -> Result<Ast<'_>, ParseError> {
    let symbol = crate::scheme::strip_decorations_bytes(symbol);
    if symbol.is_empty() {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    if symbol.len() > limits.input {
        return Err(ParseError::budget(BudgetKind::Input));
    }

    let body = strip_platform_prefix(symbol);

    let mut state = State::new(limits.cursor());
    let base = u32::try_from(symbol.len() - body.len()).unwrap_or(u32::MAX);
    let mut cursor = Cursor::new(body, base, &mut state)?;
    charge(&mut cursor, body.len())?;
    let mut tree = Tree::new(Stored::new(Kind::Name, NodeData::None, None));
    if let Some(suffix) = parse_qualified(&mut cursor, &mut tree)? {
        tree.root.data = NodeData::Suffix(suffix);
    }
    Ok(Ast { tree })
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

/// Strip one or two leading platform underscores from a high-confidence Ada
/// prefix.
///
/// A Mach-O symbol table prefixes every name with `_`, so `ada__foo` appears as
/// `_ada__foo` and, when the original name already starts with `_`,
/// `__ada__foo`. Only the `ada__` family is accepted here; general GNAT names
/// are not auto-detected.
///
/// `_ada_` before a name marks a subprogram that is a library unit.
fn strip_platform_prefix(symbol: &[u8]) -> &[u8] {
    if let Some(name) = symbol.strip_prefix(b"_ada_")
        && name.first().is_some_and(u8::is_ascii_lowercase)
    {
        name
    } else if symbol.starts_with(b"__ada__") {
        symbol.get(2..).unwrap_or(symbol)
    } else if symbol.starts_with(b"_ada__") {
        symbol.get(1..).unwrap_or(symbol)
    } else {
        symbol
    }
}

/// Parse the `__`-separated qualified name and what the compiler added to it.
///
/// Adds the identifiers to `tree` and returns the suffix, if any.
fn parse_qualified<'a>(
    cursor: &mut Cursor<'a, '_>,
    tree: &mut Tree<'a>,
) -> Result<Option<Suffix>, ParseError> {
    loop {
        if let Some((operator, len)) = operator(cursor.remaining()) {
            tree.push(Stored::new(
                Kind::Operator,
                NodeData::None,
                Some(operator.as_bytes()),
            ));
            advance(cursor, len)?;
        } else {
            let segment = parse_identifier(cursor)?;
            tree.push(Stored::new(Kind::Identifier, NodeData::None, Some(segment)));
            // The names inside a task have its name with `TK`.
            if cursor.remaining().starts_with(b"TK__") {
                advance(cursor, 2)?;
            }
        }
        match cursor.remaining() {
            [b'_', b'_', b'a'..=b'z' | b'O', ..] => advance(cursor, 2)?,
            _ => break,
        }
    }
    let suffix = match suffix(cursor.remaining()) {
        Some((suffix, len)) => {
            advance(cursor, len)?;
            suffix
        }
        None => internal_name(cursor, tree)?,
    };
    if !matches!(
        suffix,
        Some(
            Suffix::ProtectedOp
                | Suffix::EntryBarrier
                | Suffix::EntryBody
                | Suffix::TaskBody
                | Suffix::Elaborated
        )
    ) {
        parse_overload(cursor, tree)?;
    }
    parse_copy(cursor, tree)?;
    if cursor.peek().is_some() {
        return Err(cursor.invalid());
    }
    Ok(suffix)
}

/// The operator that `O<name>` at the start of `rest` encodes, quoted, and the length
/// of the encoding.
fn operator(rest: &[u8]) -> Option<(&'static str, usize)> {
    const OPERATORS: [(&[u8], &str); 19] = [
        (b"Oabs", "\"abs\""),
        (b"Oand", "\"and\""),
        (b"Omod", "\"mod\""),
        (b"Onot", "\"not\""),
        (b"Oor", "\"or\""),
        (b"Orem", "\"rem\""),
        (b"Oxor", "\"xor\""),
        (b"Oeq", "\"=\""),
        (b"One", "\"/=\""),
        (b"Olt", "\"<\""),
        (b"Ole", "\"<=\""),
        (b"Ogt", "\">\""),
        (b"Oge", "\">=\""),
        (b"Oadd", "\"+\""),
        (b"Osubtract", "\"-\""),
        (b"Oconcat", "\"&\""),
        (b"Omultiply", "\"*\""),
        (b"Odivide", "\"/\""),
        (b"Oexpon", "\"**\""),
    ];
    let len = rest
        .iter()
        .skip(1)
        .take_while(|byte| byte.is_ascii_lowercase())
        .count()
        + 1;
    let name = rest.get(..len)?;
    let (_, operator) = OPERATORS.iter().find(|(code, _)| *code == name)?;
    Some((operator, len))
}

/// The suffix at the start of `rest`, and its length.
fn suffix(rest: &[u8]) -> Option<(Option<Suffix>, usize)> {
    let suffix = match rest {
        [b'N' | b'P'] => (Suffix::ProtectedOp, 1),
        b"_E" => (Suffix::Elaborated, 2),
        b"TKB" => (Suffix::TaskBody, 3),
        [b'_', b'B' | b'E', ..] => entry_suffix(rest)?,
        [b'_', b'_', b'_', ..] => {
            let (name, suffix) = [
                (&b"___elabb"[..], Suffix::ElabBody),
                (b"___elabs", Suffix::ElabSpec),
                (b"___size", Suffix::Size),
                (b"___alignment", Suffix::Alignment),
            ]
            .into_iter()
            .find(|(name, _)| rest.starts_with(name))?;
            (suffix, name.len())
        }
        [first, second, ..] => (
            Suffix::TypeSupport(TypeSupport::from_code([*first, *second])?),
            2,
        ),
        _ => return None,
    };
    Some((Some(suffix.0), suffix.1))
}

/// Parse `___<name>`, a name the compiler declares, which starts with an underscore.
fn internal_name<'a>(
    cursor: &mut Cursor<'a, '_>,
    tree: &mut Tree<'a>,
) -> Result<Option<Suffix>, ParseError> {
    // Those of `snames.ads` that a package or a subprogram may contain.
    const NAMES: [&[u8]; 14] = [
        b"_chain",
        b"_controller",
        b"_finalizer",
        b"_finalizer_old",
        b"_finalization_controller",
        b"_init",
        b"_invariant",
        b"_master",
        b"_object",
        b"_post",
        b"_postconditions",
        b"_pre",
        b"_spec",
        b"_wrapped_statements",
    ];
    if !cursor.remaining().starts_with(b"___") {
        return Ok(None);
    }
    advance(cursor, 2)?;
    let rest = cursor.remaining();
    let len = rest
        .windows(2)
        .position(|pair| !(pair[1].is_ascii_lowercase() || (pair[0] != b'_' && pair[1] == b'_')))
        .map_or(rest.len(), |at| at + 1);
    let name = &rest[..len];
    let name = name.strip_suffix(b"_").unwrap_or(name);
    if name == b"_assign" {
        tree.push(Stored::new(Kind::Operator, NodeData::None, Some(b"\":=\"")));
    } else if NAMES.contains(&name) {
        tree.push(Stored::new(Kind::Identifier, NodeData::None, Some(name)));
    } else {
        return Err(cursor.invalid());
    }
    advance(cursor, name.len())?;
    Ok(None)
}

/// Parse `__2`, which tells homonyms apart, and `Xb`, which tells the packages that are
/// inside a package body.
fn parse_overload<'a>(cursor: &mut Cursor<'a, '_>, tree: &mut Tree<'a>) -> Result<(), ParseError> {
    if let [b'_', b'_', b'0'..=b'9', ..] = cursor.remaining() {
        advance(cursor, 2)?;
        let rest = cursor.remaining();
        let len = rest
            .iter()
            .enumerate()
            .take_while(|(at, byte)| {
                byte.is_ascii_digit()
                    || (**byte == b'_' && rest.get(at + 1).is_some_and(u8::is_ascii_digit))
            })
            .count();
        tree.push(Stored::new(
            Kind::Overload,
            NodeData::None,
            Some(&rest[..len]),
        ));
        advance(cursor, len)?;
    }
    if cursor.peek() == Some(b'X') {
        advance(cursor, 1)?;
        while matches!(cursor.peek(), Some(b'b' | b'n')) {
            advance(cursor, 1)?;
        }
    }
    Ok(())
}

/// Parse what GCC adds to a name: `.2` for a local symbol, `.part.0`, `.cold`.
fn parse_copy<'a>(cursor: &mut Cursor<'a, '_>, tree: &mut Tree<'a>) -> Result<(), ParseError> {
    let rest = cursor.remaining();
    let Some(suffixes) = rest.strip_prefix(b".") else {
        return Ok(());
    };
    // Each word may have a number after it.
    let known = |word: &[u8]| {
        matches!(
            word,
            b"cold" | b"part" | b"isra" | b"constprop" | b"lto_priv"
        ) || (!word.is_empty() && word.iter().all(u8::is_ascii_digit))
    };
    if !suffixes.split(|byte| *byte == b'.').all(known) {
        return Err(cursor.invalid());
    }
    tree.push(Stored::new(Kind::Copy, NodeData::None, Some(rest)));
    advance(cursor, rest.len())
}

/// Match an entry barrier or entry body suffix on the remaining bytes.
///
/// GNAT appends `_B<digits>s` to the barrier procedure and `_E<digits>s` to the
/// body procedure of an entry or entry family, where `<digits>` is the entry's
/// number. The number is not interpreted, so both procedures print the entry
/// name. The suffix must consume the rest of the symbol; `c++filt -s gnat`
/// accepts the same shape, including one with no digits at all
/// (`pkg__foo_Bs`), so the digits are optional here too.
fn entry_suffix(rest: &[u8]) -> Option<(Suffix, usize)> {
    let suffix = match rest {
        [b'_', b'B', ..] => Suffix::EntryBarrier,
        [b'_', b'E', ..] => Suffix::EntryBody,
        _ => return None,
    };
    let mut len = 2;
    while matches!(rest.get(len), Some(b'0'..=b'9')) {
        len += 1;
    }
    if rest.get(len) != Some(&b's') {
        return None;
    }
    len += 1;
    (len == rest.len()).then_some((suffix, len))
}

/// Parse one lowercase Ada identifier.
///
/// An identifier starts with a lowercase ASCII letter. Digits and `_` may
/// follow, but `_` must be followed by another identifier character, so a
/// trailing underscore and a `__` separator are both left for the caller.
fn parse_identifier<'a>(cursor: &mut Cursor<'a, '_>) -> Result<&'a [u8], ParseError> {
    let start = cursor.pos();
    let Some(first) = cursor.peek() else {
        return Err(cursor.invalid());
    };
    if !first.is_ascii_lowercase() {
        return Err(cursor.invalid());
    }
    advance(cursor, 1)?;
    loop {
        match cursor.peek() {
            Some(byte) if byte.is_ascii_lowercase() || byte.is_ascii_digit() => {
                advance(cursor, 1)?;
            }
            Some(b'_') => {
                let Some(next) = cursor.peek_at(1) else {
                    break;
                };
                if next.is_ascii_lowercase() || next.is_ascii_digit() {
                    advance(cursor, 1)?;
                } else {
                    break;
                }
            }
            _ => break,
        }
    }
    cursor
        .bytes_between(start, cursor.pos())
        .ok_or_else(|| cursor.invalid())
}

/// Advance the cursor by `len` bytes, translating budget failures.
fn advance(cursor: &mut Cursor<'_, '_>, len: usize) -> Result<(), ParseError> {
    let _ = cursor.advance(len)?;
    Ok(())
}

/// True when a symbol has a high-confidence GNAT prefix.
///
/// Only the `ada__`, `_ada__`, `__ada__`, `system__` and `gnat__` prefixes are
/// considered. This is a prefix prefilter: [`crate::ada::parse`] still rejects
/// unsupported bodies such as task and runtime suffixes. General `pkg__subp`
/// names are valid Ada but indistinguishable from plain C, so they are not
/// auto-detected and remain available through [`crate::ada::parse`].
#[must_use]
pub fn is_ada(symbol: &[u8]) -> bool {
    is_ada_with(symbol, MAX_INPUT_LEN)
}

/// [`is_ada`] with one configured input ceiling.
///
/// Detection uses this so a raised input budget reaches a long Ada name; the
/// public [`is_ada`] keeps the compiled-in default.
#[must_use]
pub fn is_ada_with(symbol: &[u8], max_input: usize) -> bool {
    let symbol = crate::scheme::strip_decorations_bytes(symbol);
    if symbol.is_empty() || symbol.len() > max_input {
        return false;
    }
    let body = strip_platform_prefix(symbol);
    body.starts_with(b"ada__") || body.starts_with(b"system__") || body.starts_with(b"gnat__")
}
