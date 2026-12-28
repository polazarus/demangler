//! Bounded parser for OCaml native linker names.
//!
//! The grammar is the one the symbol printers of OCaml 5 and 4 produce, as
//! measured in `refs/ocaml.md`:
//!
//! ```text
//! symbol  := "_"? ( module | helper )
//! module  := "caml" path [ ( "." | "__" ) ( member | label ) ]
//! path    := segment ( "." segment )*
//! segment := upper ( alnum | "_" | escape )*
//! member  := marker | body "_" digits
//! body    := ( alnum | "_" | "." escape-start | escape )+
//! label   := digits
//! helper  := "caml_" name [ "." marker | "__" marker | clone-suffix ]
//! name    := alnum+ ( "_" alnum+ )*
//! escape  := "$" lower-hex lower-hex
//! ```
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a linker name
//! is a byte string, so the parser never requires the whole input to be UTF-8.
//! Every byte outside `[A-Za-z0-9_.]` is written by the compiler as a `$XX`
//! escape, so the accepted byte set is closed and a name that carries anything
//! else is rejected instead of guessed at.
//!
//! Two rules keep the path/member split unambiguous. A member may start with an
//! uppercase letter, because a functor is a module (`camlOcaml_probe.F_310`), so
//! the member is tried before the path grows. A member's only `.` is the
//! leading dot of an indexing operator, which the compiler always writes as `.`
//! followed by an escape (`.%()` is `.$25$28$29`), so any other dot ends the
//! member and starts another path segment or a static-data label.
//!
//! OCaml 4 has `__` before a member, and `$2e` for that leading dot. It also has `__`
//! inside a path, as OCaml 5 does; [`older_member`] tells them apart.

use super::Ast;
use super::node::{Kind, MarkerJoin, NodeData, Tree};
use crate::budget::ParseLimits;
use crate::flat::Node;
use crate::parse::{Cursor, State, find, split_clone_suffix};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// The section markers the compiler emits around every unit's data.
///
/// They are the only members without a numeric stamp: `asmcomp` emits one
/// `caml<unit>.code_begin`/`code_end`/`data_begin`/`data_end`/`frametable`/
/// `gc_roots` group plus `caml<unit>.entry`, the module initialiser.
const MARKERS: [&[u8]; 7] = [
    b"entry",
    b"code_begin",
    b"code_end",
    b"data_begin",
    b"data_end",
    b"frametable",
    b"gc_roots",
];

/// The runtime's C-level pseudo-units, whose markers are named `caml_<unit>`.
///
/// The runtime and the startup stub are C, not OCaml, so their unit names are
/// lowercase and carry the `caml_` prefix of the C runtime: `caml_startup`,
/// `caml_hot` and `caml_system` are the three the runtime emits.
const PSEUDO_UNITS: [&[u8]; 3] = [b"startup", b"hot", b"system"];

/// The assembler's doubled-underscore marker separator.
const DOUBLE_UNDERSCORE: &[u8] = b"__";

/// A symbol that is one name.
const fn leaf(kind: Kind, text: &[u8]) -> Tree<'_> {
    Tree::leaf(Node::new(kind, NodeData::None, Some(text)))
}

/// A symbol made of `unit` and something in it.
fn pair<'a>(kind: Kind, data: NodeData, unit: &'a [u8], part: Kind, text: &'a [u8]) -> Tree<'a> {
    let unit = Node {
        text: Some(unit),
        kind: Kind::Unit,
        data: NodeData::None,
    };
    let part = Node {
        text: Some(text),
        kind: part,
        data: NodeData::None,
    };
    Tree::parent(kind, data, [unit, part])
}

/// Parse an OCaml linker name from raw bytes within `limits`.
pub fn parse_bytes(symbol: &[u8], limits: ParseLimits) -> Result<Ast<'_>, ParseError> {
    let symbol = crate::scheme::strip_decorations_bytes(symbol);
    if symbol.is_empty() {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    if symbol.len() > limits.input {
        return Err(ParseError::budget(BudgetKind::Input));
    }
    let (symbol, suffix) = split_clone_suffix(symbol);

    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;

    // Darwin and PE prefix external symbols with `_`; the canonical spelling
    // the printer emits drops it.
    if cursor.peek() == Some(b'_') {
        advance(&mut cursor, 1)?;
    }
    let start = cursor.pos();
    if !cursor.starts_with(b"caml") {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    advance(&mut cursor, 4)?;

    let tree = if cursor.peek() == Some(b'_') {
        parse_helper(&mut cursor, start)?
    } else {
        parse_module(&mut cursor)?
    };
    if !cursor.remaining().is_empty() {
        return Err(cursor.invalid());
    }
    // The runtime is written in C; no C compiler sees what `ocamlopt` makes.
    if !suffix.is_empty() && tree.root.kind != Kind::Helper {
        return Err(cursor.invalid());
    }
    Ok(Ast { tree, suffix })
}

/// Advance the cursor by `len` bytes, translating budget failures.
fn advance(cursor: &mut Cursor<'_, '_>, len: usize) -> Result<(), ParseError> {
    let _ = cursor.advance(len)?;
    Ok(())
}

/// Parse `caml<path>` and the optional `.`-separated member or static-data
/// label.
fn parse_module<'a>(cursor: &mut Cursor<'a, '_>) -> Result<Tree<'a>, ParseError> {
    let start = cursor.pos();
    parse_segment(cursor)?;
    loop {
        if cursor.remaining().is_empty() {
            let path = cursor
                .bytes_between(start, cursor.pos())
                .ok_or_else(|| cursor.invalid())?;
            return older_member(path);
        }
        if cursor.peek() != Some(b'.') {
            return Err(cursor.invalid());
        }
        // A member may start with an uppercase letter: a functor is a module, so
        // `camlOcaml_probe.F_310` is the member `F` of unit `Ocaml_probe`, not the
        // path `Ocaml_probe.F`. The member is therefore tried first, and the
        // path only grows when the rest is not a complete member.
        let checkpoint = cursor.checkpoint();
        let separator = cursor.pos();
        advance(cursor, 1)?;
        if let Some(member) = parse_member(cursor)? {
            let path = cursor
                .bytes_between(start, separator)
                .ok_or_else(|| cursor.invalid())?;
            // A marker ends the name; a value goes on with its stamp.
            return Ok(if separator + 1 + member.len() == cursor.pos() {
                pair(Kind::Section, NodeData::None, path, Kind::Marker, member)
            } else {
                pair(Kind::Value, NodeData::None, path, Kind::Name, member)
            });
        }
        cursor.reset(checkpoint);
        // `caml<path>.<N>`: a compiler-emitted static-data label. The label is a
        // bare decimal number, so it can never be a member, a marker or a path
        // segment, and it must consume the rest of the name.
        if cursor.peek_at(1).is_some_and(|byte| byte.is_ascii_digit()) {
            advance(cursor, 1)?;
            let label_start = cursor.pos();
            while matches!(cursor.peek(), Some(byte) if byte.is_ascii_digit()) {
                advance(cursor, 1)?;
            }
            if !cursor.remaining().is_empty() {
                return Err(cursor.invalid());
            }
            let path = cursor
                .bytes_between(start, separator)
                .ok_or_else(|| cursor.invalid())?;
            let label = cursor
                .bytes_between(label_start, cursor.pos())
                .ok_or_else(|| cursor.invalid())?;
            return Ok(pair(Kind::Label, NodeData::None, path, Kind::Number, label));
        }
        if !cursor
            .peek_at(1)
            .is_some_and(|byte| byte.is_ascii_uppercase())
        {
            return Err(cursor.invalid());
        }
        advance(cursor, 1)?;
        parse_segment(cursor)?;
    }
}

/// Parse `caml_<name>`, then a pseudo-unit marker or a host-compiler fragment.
///
/// `start` is the offset of the `caml` prefix, which the helper form keeps.
fn parse_helper<'a>(cursor: &mut Cursor<'a, '_>, start: usize) -> Result<Tree<'a>, ParseError> {
    advance(cursor, 1)?;
    let name_start = cursor.pos();
    loop {
        parse_word(cursor)?;
        if cursor.peek() != Some(b'_') {
            break;
        }
        // A doubled underscore is not a helper-name separator: it starts the
        // assembler's `caml_<unit>__<marker>` spelling.
        if cursor.peek_at(1) == Some(b'_') {
            break;
        }
        advance(cursor, 1)?;
    }
    let name = cursor
        .bytes_between(name_start, cursor.pos())
        .ok_or_else(|| cursor.invalid())?;
    if cursor.remaining().is_empty() {
        let symbol = cursor
            .bytes_between(start, cursor.pos())
            .ok_or_else(|| cursor.invalid())?;
        return Ok(leaf(Kind::Helper, symbol));
    }
    if !PSEUDO_UNITS.contains(&name) {
        return Err(cursor.invalid());
    }
    let join = if cursor.starts_with(DOUBLE_UNDERSCORE) {
        MarkerJoin::DoubleUnderscore
    } else if cursor.peek() == Some(b'.') {
        MarkerJoin::Dot
    } else {
        return Err(cursor.invalid());
    };
    advance(cursor, join.as_str().len())?;
    let marker = cursor.remaining();
    if !is_marker(marker) {
        return Err(cursor.invalid());
    }
    advance(cursor, marker.len())?;
    Ok(pair(
        Kind::RuntimeSection,
        NodeData::Join(join),
        name,
        Kind::Marker,
        marker,
    ))
}

/// Parse one module-path segment: an uppercase letter, then identifier bytes.
fn parse_segment(cursor: &mut Cursor<'_, '_>) -> Result<(), ParseError> {
    match cursor.peek() {
        Some(byte) if byte.is_ascii_uppercase() => advance(cursor, 1)?,
        _ => return Err(cursor.invalid()),
    }
    loop {
        match cursor.peek() {
            Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' => advance(cursor, 1)?,
            Some(b'$') => parse_escape(cursor)?,
            _ => break,
        }
    }
    Ok(())
}

/// Parse a complete member at the cursor.
///
/// A member is a compiler marker or `<body>_<digits>`, and it must consume the
/// rest of the input. `Ok(None)` means the rest is not a member; the cursor has
/// moved and the caller restores its checkpoint.
fn parse_member<'a>(cursor: &mut Cursor<'a, '_>) -> Result<Option<&'a [u8]>, ParseError> {
    let start = cursor.pos();
    loop {
        match cursor.peek() {
            Some(byte) if byte.is_ascii_alphanumeric() || byte == b'_' => advance(cursor, 1)?,
            Some(b'$') => parse_escape(cursor)?,
            // The only `.` a member carries is the leading dot of an indexing
            // operator, which the compiler always writes as `.` + `$XX`
            // (`.%()` is `.$25$28$29`). Any other dot ends the member.
            Some(b'.') if cursor.pos() == start && cursor.peek_at(1) == Some(b'$') => {
                advance(cursor, 1)?;
            }
            _ => break,
        }
    }
    if cursor.pos() == start || !cursor.remaining().is_empty() {
        return Ok(None);
    }
    let member = cursor
        .bytes_between(start, cursor.pos())
        .ok_or_else(|| cursor.invalid())?;
    if is_marker(member) {
        return Ok(Some(member));
    }
    Ok(stamped_body(member))
}

/// Parse a `caml_` helper name component: one alphanumeric run.
fn parse_word(cursor: &mut Cursor<'_, '_>) -> Result<(), ParseError> {
    let start = cursor.pos();
    while matches!(cursor.peek(), Some(byte) if byte.is_ascii_alphanumeric()) {
        advance(cursor, 1)?;
    }
    if cursor.pos() == start {
        return Err(cursor.invalid());
    }
    Ok(())
}

/// Consume one `$XX` escape. The compiler writes the two digits in lowercase.
fn parse_escape(cursor: &mut Cursor<'_, '_>) -> Result<(), ParseError> {
    let (Some(high), Some(low)) = (cursor.peek_at(1), cursor.peek_at(2)) else {
        return Err(cursor.invalid());
    };
    if !is_lower_hex(high) || !is_lower_hex(low) {
        return Err(cursor.invalid());
    }
    advance(cursor, 3)
}

/// True when `member` is one of the compiler's section markers.
fn is_marker(member: &[u8]) -> bool {
    MARKERS.contains(&member)
}

/// Read `path`, which has no `.`, as a name of OCaml 4, which has `__` between a unit
/// and its member (`Stdlib__List__map_11`), or as a unit.
///
/// A segment of the unit starts with an upper-case letter, so that the member starts
/// at the first one that does not: `Ast_helper__assert__932` is `assert_`, with the
/// stamp 932. Only the units of the standard library had lower-case names, until 4.11:
/// `Stdlib__list__map_11`.
///
/// `Lib__Test_1` is taken for a unit, though it might be a functor of OCaml 4, unless it
/// is in the standard library: `Stdlib__Set__Make_11`.
fn older_member(path: &[u8]) -> Result<Tree<'_>, ParseError> {
    let join = DOUBLE_UNDERSCORE.len();
    let mut end = 0;
    let (unit, member) = loop {
        let Some(at) = path
            .get(end..)
            .and_then(|rest| find(rest, DOUBLE_UNDERSCORE))
        else {
            return Ok(leaf(Kind::Unit, path));
        };
        let (unit, rest) = path.split_at(end + at);
        let member = rest.get(join..).unwrap_or_default();
        // No unit of the standard library ends with a stamp.
        let is_functor = unit.starts_with(b"Stdlib")
            && find(member, DOUBLE_UNDERSCORE).is_none()
            && stamped_body(member).is_some();
        if is_functor || !member.first().is_some_and(u8::is_ascii_uppercase) {
            break (unit, member);
        }
        end += at + join;
    };
    let (unit, member) = match find(member, DOUBLE_UNDERSCORE) {
        Some(at)
            if unit == b"Stdlib"
                && member.first().is_some_and(u8::is_ascii_lowercase)
                && member.len() > at + join =>
        {
            let (unit, member) = path.split_at(unit.len() + join + at);
            (unit, member.get(join..).unwrap_or_default())
        }
        _ => (unit, member),
    };
    Ok(if is_marker(member) {
        pair(Kind::Section, NodeData::None, unit, Kind::Marker, member)
    } else if !member.is_empty() && member.iter().all(u8::is_ascii_digit) {
        pair(Kind::Label, NodeData::None, unit, Kind::Number, member)
    } else if let Some(name) = stamped_body(member) {
        pair(Kind::Value, NodeData::None, unit, Kind::Name, name)
    } else if member
        .strip_suffix(b"_closure")
        .is_some_and(|member| stamped_body(member).is_some())
    {
        // The optimizer of OCaml 4, `flambda`, makes these.
        return Err(ParseError::new(ParseErrorKind::Unsupported));
    } else {
        leaf(Kind::Unit, path)
    })
}

/// The body of a stamped member, `<body>_<digits>`, without its stamp.
fn stamped_body(member: &[u8]) -> Option<&[u8]> {
    let index = member.iter().rposition(|byte| *byte == b'_')?;
    let body = member.get(..index)?;
    let stamp = member.get(index.checked_add(1)?..)?;
    if body.is_empty() || stamp.is_empty() || !stamp.iter().all(u8::is_ascii_digit) {
        return None;
    }
    Some(body)
}

/// True for a lowercase hexadecimal digit.
const fn is_lower_hex(byte: u8) -> bool {
    byte.is_ascii_digit() || matches!(byte, b'a'..=b'f')
}

/// True when a symbol is a fully valid OCaml linker name.
///
/// Detection is a full parse: the `caml` prefix alone is not enough, because
/// `caml_`-prefixed C names and identifiers such as `camlist` share it.
/// Detection runs with the compiled-in budget; a [`crate::Demangler`] applies
/// its configured budget to the dispatch parse.
#[must_use]
pub fn is_ocaml(symbol: &[u8]) -> bool {
    super::parse_bytes_with_budget(symbol, crate::Scheme::OCaml.default_budget()).is_ok()
}
