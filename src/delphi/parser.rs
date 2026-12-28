//! Bounded parser for Free Pascal linker names.
//!
//! Free Pascal's mangling is defined by `make_mangledname` in the compiler's
//! `symdef.pas` (release 3.2.2), summarised in `refs/delphi.md`:
//!
//! ```text
//! symbol      := [ data-prefix ] unit-part [ "$_$" scope ] [ "_$$_" name ]
//!              | "_$" unit "$_Ld" digits
//! data-prefix := "U_$" | "VMT_$" | "RTTI_$" | "INIT_$" | ...     (see `Kind`)
//! unit-part   := identifier | "P$" identifier        (program marker)
//! scope       := ( identifier "_$_" )+               (class/record scopes)
//! name        := identifier | "$" operator-name      (routine or data symbol)
//! signature   := ( "$" type )* [ "$$" type ] | "$" checksum
//! checksum    := ( "crc" | "CRC" ) hex{8}
//! ```
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a linker name
//! is a byte string, so the parser never requires the whole input to be UTF-8.
//! Free Pascal uppercases identifiers in linker names, so type tokens start
//! with an uppercase letter (or `_`); the lowercase compiler tokens
//! (`array_of_`, `error`, the `$crc`/`$CRC` checksums) are either handled
//! structurally or rejected.

use super::Ast;
use super::node::{Kind, NodeData, Stored, Tree};
use crate::budget::ParseLimits;
use crate::parse::{Cursor, State, split_clone_suffix};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// Free Pascal's open-array-of-`const` token.
const ARRAY_OF_CONST: &[u8] = b"array_of_const";

/// Free Pascal's open-array token prefix; the element type follows it.
const ARRAY_OF: &[u8] = b"array_of_";

/// The data symbols that have a marker in front.
///
/// Every marker ends with `$`, which no Pascal identifier and therefore no unit
/// name can contain, so the routine grammar can never start with these bytes
/// and the data grammar is tried first.
const DATA_KINDS: [Kind; 15] = [
    Kind::UnitInit,
    Kind::UnitFinalize,
    Kind::UnitVariable,
    Kind::VirtualMethodTable,
    Kind::RuntimeTypeInfo,
    Kind::TypeInit,
    Kind::TypedConstant,
    Kind::ResourceString,
    Kind::InterfaceId,
    Kind::InterfaceIdText,
    Kind::DebugType,
    Kind::DebugReference,
    Kind::DebugStart,
    Kind::DebugEnd,
    Kind::ThreadVariables,
];

/// Free Pascal's tokens for a parameter without a type and for an untyped file.
const UNTYPED: [&[u8]; 2] = [b"formal", b"file"];

/// What precedes the class in the name of the layout of its virtual method table.
const VMT_LAYOUT: &[u8] = b"vmtdef$";

/// The `$indirect` variant of a table.
///
/// Free Pascal emits every table twice, once plain and once with this marker
/// (measured on the fixture). `$` is not an identifier byte, so the marker
/// cannot be part of the type name.
const INDIRECT: &[u8] = b"$indirect";

/// The compiler-generated unit entry routines.
///
/// A unit with an `initialization` section links `<unit>_$$_init$`, one with a
/// `finalization` section `<unit>_$$_finalize$`, and a unit whose managed
/// variables need an implicit finalizer `<unit>_$$_finalize_implicit$`
/// (measured with Free Pascal 3.2.2). The trailing `$` is the compiler's; no
/// Pascal identifier can contain it, so the three names are matched exactly
/// instead of being guessed from a prefix.
pub const ENTRY_ROUTINES: [&[u8]; 4] = [
    b"init$",
    b"init_implicit$",
    b"finalize$",
    b"finalize_implicit$",
];

/// Parse a Free Pascal linker name from raw bytes within `limits`.
pub fn parse_bytes(symbol: &[u8], limits: ParseLimits) -> Result<Ast<'_>, ParseError> {
    let symbol = crate::scheme::strip_decorations_bytes(symbol);
    if symbol.is_empty() {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    if symbol.len() > limits.input {
        return Err(ParseError::budget(BudgetKind::Input));
    }
    // Every name has a separator or a prefix with a `$`.
    if !symbol.contains(&b'$') {
        return Err(ParseError::new(ParseErrorKind::NotThisScheme));
    }
    let (symbol, suffix) = split_clone_suffix(symbol);

    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;
    let tree = parse_name(&mut cursor)?;
    if !cursor.remaining().is_empty() {
        return Err(cursor.invalid());
    }
    Ok(Ast { tree, suffix })
}

/// Advance the cursor by `len` bytes, translating budget failures.
fn advance(cursor: &mut Cursor<'_, '_>, len: usize) -> Result<(), ParseError> {
    let _ = cursor.advance(len)?;
    Ok(())
}

/// A node with text.
const fn part(kind: Kind, text: &[u8]) -> Stored<'_> {
    Stored::new(kind, NodeData::None, Some(text))
}

/// A symbol without parts.
const fn symbol<'a>(kind: Kind) -> Tree<'a> {
    Tree::new(Stored::new(kind, NodeData::None, None))
}

/// Parse one complete linker name.
fn parse_name<'a>(cursor: &mut Cursor<'a, '_>) -> Result<Tree<'a>, ParseError> {
    if cursor.starts_with(b"_$") {
        return parse_local_data(cursor);
    }
    for kind in DATA_KINDS {
        let prefix = kind.prefix().as_bytes();
        if !cursor.starts_with(prefix) {
            continue;
        }
        // A data prefix ends with `$`, which no unit name can contain, so the
        // routine grammar can never start with the same bytes. Falling back
        // keeps a unit whose name matches a prefix parseable: `U_$$_PROC` is
        // the routine `PROC` of `unit U`, not a `U_$` symbol.
        let checkpoint = cursor.checkpoint();
        advance(cursor, prefix.len())?;
        match parse_data_name(cursor, kind) {
            Ok(tree) => return Ok(tree),
            Err(error) if error.budget_kind().is_none() => cursor.reset(checkpoint),
            Err(error) => return Err(error),
        }
    }

    let mut tree = symbol(Kind::Routine);
    parse_unit_part(cursor, &mut tree)?;
    parse_scopes(cursor, &mut tree)?;
    tree.push(part(Kind::Name, parse_routine(cursor)?));
    parse_signature(cursor, &mut tree)?;
    Ok(tree)
}

/// Parse `_$<unit>$_Ld<n>`.
fn parse_local_data<'a>(cursor: &mut Cursor<'a, '_>) -> Result<Tree<'a>, ParseError> {
    let mut tree = symbol(Kind::LocalData);
    advance(cursor, 2)?;
    tree.push(part(Kind::Unit, parse_identifier(cursor, true)?));
    let Some(number) = cursor.remaining().strip_prefix(b"$_Ld") else {
        return Err(cursor.invalid());
    };
    if number.is_empty() || !number.iter().all(u8::is_ascii_digit) {
        return Err(cursor.invalid());
    }
    advance(cursor, 2)?;
    let name = cursor.remaining();
    tree.push(part(Kind::Name, name));
    advance(cursor, name.len())?;
    Ok(tree)
}

/// Parse one compiler-generated data symbol after its prefix.
///
/// The data of a whole unit names the unit alone; every other data symbol
/// carries the same scope chain and name a routine does, without a signature.
fn parse_data_name<'a>(cursor: &mut Cursor<'a, '_>, kind: Kind) -> Result<Tree<'a>, ParseError> {
    let mut tree = symbol(kind);
    parse_unit_part(cursor, &mut tree)?;
    if !kind.is_unit_data() {
        parse_scopes(cursor, &mut tree)?;
        let start = cursor.pos();
        // The layout of the virtual method table of a class.
        if matches!(kind, Kind::DebugType | Kind::DebugReference) && cursor.starts_with(VMT_LAYOUT)
        {
            advance(cursor, VMT_LAYOUT.len())?;
        }
        // The class has its declared case and, if it is nested, its scope.
        let _ = parse_identifier(cursor, cursor.pos() != start)?;
        let name = cursor.bytes_between(start, cursor.pos());
        tree.push(part(Kind::Name, name.ok_or_else(|| cursor.invalid())?));
    }
    // Only a table is emitted twice; a variable has no `$indirect` form.
    if kind.may_be_indirect() && parse_indirect(cursor)? {
        tree.root.data = NodeData::Indirect;
    }
    Ok(tree)
}

/// Parse the optional `P$` program marker and the unit name.
fn parse_unit_part<'a>(cursor: &mut Cursor<'a, '_>, tree: &mut Tree<'a>) -> Result<(), ParseError> {
    let kind = if cursor.starts_with(b"P$") {
        advance(cursor, 2)?;
        Kind::Program
    } else {
        Kind::Unit
    };
    tree.push(part(kind, parse_identifier(cursor, true)?));
    Ok(())
}

/// Parse the optional `$_$`-separated class/record scope chain.
///
/// Consumes the `_$$_` separator that ends the chain.
fn parse_scopes<'a>(cursor: &mut Cursor<'a, '_>, tree: &mut Tree<'a>) -> Result<(), ParseError> {
    if cursor.starts_with(b"$_$") {
        advance(cursor, 3)?;
        loop {
            tree.push(part(Kind::Scope, parse_identifier(cursor, false)?));
            if !cursor.starts_with(b"_$_") {
                return Err(cursor.invalid());
            }
            advance(cursor, 3)?;
            // A class scope always ends with `_$_`, so the signature separator
            // `_$$_` only follows the last component.
            if cursor.starts_with(b"_$$_") {
                break;
            }
        }
    }
    if !cursor.starts_with(b"_$$_") {
        return Err(cursor.invalid());
    }
    advance(cursor, 4)
}

/// Parse the optional `$indirect` marker of a table symbol.
fn parse_indirect(cursor: &mut Cursor<'_, '_>) -> Result<bool, ParseError> {
    if !cursor.starts_with(INDIRECT) {
        return Ok(false);
    }
    advance(cursor, INDIRECT.len())?;
    Ok(true)
}

/// Parse an identifier, optionally with `.`-separated namespace segments.
///
/// Unit names may be namespaced (`ns.esc`), so the unit allows dots; class and
/// routine names never contain one. Dots are structural, so a leading, trailing
/// or doubled dot is rejected.
fn parse_identifier<'a>(
    cursor: &mut Cursor<'a, '_>,
    namespaced: bool,
) -> Result<&'a [u8], ParseError> {
    let start = cursor.pos();
    loop {
        let segment = cursor.pos();
        while matches!(cursor.peek(), Some(byte) if is_identifier_byte(byte))
            && !at_separator(cursor)
        {
            advance(cursor, 1)?;
        }
        if cursor.pos() == segment {
            return Err(cursor.invalid());
        }
        while let Some(len) = generic_marker(cursor.remaining()) {
            advance(cursor, len)?;
            while matches!(cursor.peek(), Some(byte) if is_identifier_byte(byte))
                && !at_separator(cursor)
            {
                advance(cursor, 1)?;
            }
        }
        if !namespaced || cursor.peek() != Some(b'.') {
            break;
        }
        advance(cursor, 1)?;
    }
    cursor
        .bytes_between(start, cursor.pos())
        .ok_or_else(|| cursor.invalid())
}

/// The length of the marker for the arguments of a generic: `$<count>$CRC<hex>`, or
/// `$<count>` alone in the name of a static member of the generic itself.
fn generic_marker(rest: &[u8]) -> Option<usize> {
    let rest = rest.strip_prefix(b"$")?;
    let digits = rest.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits > 0 && rest.get(digits) == Some(&b'_') {
        return Some(1 + digits);
    }
    let checksum = rest.get(digits..)?.strip_prefix(b"$")?;
    (digits > 0 && is_checksum(checksum.get(..CHECKSUM_LEN)?)).then_some(2 + digits + CHECKSUM_LEN)
}

/// The length of `crc` and eight hexadecimal digits.
const CHECKSUM_LEN: usize = 11;

/// True for the checksum that Free Pascal puts for text that is too long.
fn is_checksum(bytes: &[u8]) -> bool {
    let digits = bytes
        .strip_prefix(b"crc")
        .or_else(|| bytes.strip_prefix(b"CRC"));
    digits.is_some_and(|digits| digits.len() == 8 && digits.iter().all(u8::is_ascii_hexdigit))
}

/// True when the cursor is at a Free Pascal scope separator.
///
/// `_` is an identifier byte, so the identifier scan stops before a separator
/// instead of swallowing its leading underscore. A class name may itself end
/// with `_`: `TFOO_` mangles as `TFOO__$__$$_…`, and the scan stops before the
/// `_$_` that follows it.
fn at_separator(cursor: &Cursor<'_, '_>) -> bool {
    cursor.starts_with(b"_$$_") || cursor.starts_with(b"_$_")
}

/// Parse a routine name, including the `$` prefix Free Pascal adds to operator
/// and class-constructor names (`$plus`, `$create`) and the trailing `$` of a
/// compiler-generated unit entry.
fn parse_routine<'a>(cursor: &mut Cursor<'a, '_>) -> Result<&'a [u8], ParseError> {
    for entry in ENTRY_ROUTINES {
        if cursor.starts_with(entry) {
            advance(cursor, entry.len())?;
            return Ok(entry);
        }
    }
    let start = cursor.pos();
    if cursor.peek() == Some(b'$') {
        advance(cursor, 1)?;
        let name_start = cursor.pos();
        while matches!(cursor.peek(), Some(byte) if is_operator_byte(byte)) {
            advance(cursor, 1)?;
        }
        if cursor.pos() == name_start {
            return Err(cursor.invalid());
        }
    } else {
        return parse_identifier(cursor, false);
    }
    cursor
        .bytes_between(start, cursor.pos())
        .ok_or_else(|| cursor.invalid())
}

/// Parse the `$`-separated parameter list and the optional `$$` result type.
fn parse_signature<'a>(cursor: &mut Cursor<'a, '_>, tree: &mut Tree<'a>) -> Result<(), ParseError> {
    loop {
        match cursor.peek() {
            None => return Ok(()),
            Some(b'$') => {
                if cursor.starts_with(b"$$") {
                    advance(cursor, 2)?;
                    tree.push(parse_type(cursor, Kind::Result)?);
                    return Ok(());
                }
                advance(cursor, 1)?;
                // The checksum covers the whole signature, the result included.
                let rest = cursor.remaining();
                if tree
                    .parts()
                    .last()
                    .is_some_and(|last| last.kind == Kind::Name)
                    && is_checksum(rest)
                {
                    tree.push(part(Kind::Checksum, rest));
                    return advance(cursor, rest.len());
                }
                tree.push(parse_type(cursor, Kind::Parameter)?);
            }
            Some(_) => return Err(cursor.invalid()),
        }
    }
}

/// Parse one parameter or result type token.
fn parse_type<'a>(cursor: &mut Cursor<'a, '_>, kind: Kind) -> Result<Stored<'a>, ParseError> {
    if cursor.starts_with(ARRAY_OF_CONST) && ends_token(cursor, ARRAY_OF_CONST.len()) {
        advance(cursor, ARRAY_OF_CONST.len())?;
        return Ok(Stored::new(kind, NodeData::ArrayOfConst, None));
    }
    if cursor.starts_with(ARRAY_OF) {
        advance(cursor, ARRAY_OF.len())?;
        let element = parse_type_name(cursor)?;
        return Ok(Stored::new(kind, NodeData::ArrayOf, Some(element)));
    }
    for token in UNTYPED {
        if cursor.starts_with(token) && ends_token(cursor, token.len()) {
            advance(cursor, token.len())?;
            return Ok(part(kind, token));
        }
    }
    Ok(part(kind, parse_type_name(cursor)?))
}

/// True when the byte `offset` bytes ahead is absent or starts the next token.
fn ends_token(cursor: &Cursor<'_, '_>, offset: usize) -> bool {
    matches!(cursor.peek_at(offset), None | Some(b'$'))
}

/// Parse a named type token: an identifier, optionally with `.`-separated
/// nested-type segments.
///
/// Free Pascal uppercases identifiers in linker names, so a token that starts
/// with a lowercase letter is a compiler marker rather than a type name: the
/// `error` placeholder or the
/// `$_nestedprovar` spelling. They are rejected instead of guessed.
///
/// A `file of X` parameter mangles as `$FILE$OF$X`, which is byte-identical to
/// three parameters named `FILE`, `OF` and `X`. `file` and `of` are reserved
/// words, so those two tokens cannot be type names; rejecting them keeps the
/// ambiguous form out instead of printing a guess.
fn parse_type_name<'a>(cursor: &mut Cursor<'a, '_>) -> Result<&'a [u8], ParseError> {
    match cursor.peek() {
        Some(byte) if byte.is_ascii_uppercase() || byte == b'_' => {}
        _ => return Err(cursor.invalid()),
    }
    let name = parse_identifier(cursor, true)?;
    if name == b"FILE" || name == b"OF" {
        return Err(cursor.invalid());
    }
    Ok(name)
}

/// True for an identifier byte: ASCII letters, digits and `_`.
const fn is_identifier_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// True for the body of a `$`-prefixed operator name.
///
/// Free Pascal's operator and class-constructor names are lowercase
/// (`$plus`, `$minus`, `$create`, `$destroy`).
const fn is_operator_byte(byte: u8) -> bool {
    byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_'
}

/// True for `_$<unit>$_Ld<n>`, whose start a Swift name could have, too.
pub fn is_local_data(symbol: &[u8]) -> bool {
    symbol.starts_with(b"_$") && crate::parse::rfind(symbol, b"$_Ld").is_some() && is_delphi(symbol)
}

/// True when a symbol is a fully valid Free Pascal linker name.
///
/// Free Pascal names have no unambiguous prefix, so detection is a full parse:
/// a name is claimed only when the whole grammar is accepted. Ordinary C names
/// never contain `$` and are therefore never claimed. Detection runs with the
/// compiled-in budget; a [`crate::Demangler`] applies its configured budget to
/// the dispatch parse.
#[must_use]
pub fn is_delphi(symbol: &[u8]) -> bool {
    super::parse_bytes_with_budget(symbol, crate::Scheme::Delphi.default_budget()).is_ok()
}
