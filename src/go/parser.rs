//! Bounded parser for Go linker symbol names.
//!
//! The grammar is the linker's own name layout, documented in `refs/go.md`;
//! the parser never allocates beyond the input-proportional suffix list and
//! rejects anything it cannot classify instead of guessing.
//!
//! The grammar is matched on bytes through the shared [`Cursor`]: a symbol name
//! is a byte string, so the parser never requires the whole input to be UTF-8.
//! Text is interpreted only when it is printed (see [`super::text`]).

use super::Ast;
use super::node::{
    Abi, ConstantClass, HARD_DEPTH, Kind, NodeData, ParseLimits, Stored, Tree, TypeKind,
};
use crate::parse::{Cursor, State, find, rfind};
use crate::{BudgetKind, ParseError, ParseErrorKind};

/// Compiler data symbol prefixes (`gcbits.0100`, `gclocals.<base64>`, …).
const DATA_PREFIXES: [&[u8]; 4] = [b"gcbits", b"gclocals", b"gcargs", b"gcbss"];

/// Compiler-internal function suffixes that carry digits or a `<n>` index.
const INTERNAL_SUFFIXES: [&[u8]; 7] = [
    b"arginfo",
    b"argliveinfo",
    b"args_stackmap",
    b"stkobj",
    b"opendefer",
    b"wrapinfo",
    b"spill",
];

/// The UTF-8 encoding of `·`, the separator Go assembly uses.
const MIDDLE_DOT: &[u8] = "·".as_bytes();

/// The byte length of `·`.
const MIDDLE_DOT_LEN: usize = MIDDLE_DOT.len();

/// Parse a Go symbol name from raw bytes within `limits`.
pub fn parse_bytes(symbol: &[u8], limits: ParseLimits) -> Result<Ast<'_>, ParseError> {
    let mut state = State::new(limits.cursor());
    let mut cursor = Cursor::new(symbol, 0, &mut state)?;
    let tree = parse_name(symbol, &mut cursor)?;
    Ok(Ast { tree })
}

/// The rest of a special symbol from before Go 1.20, `go.itab.*T,I`, after `go.`.
///
/// Only the kinds the toolchain has are taken: `go.` also starts a domain name, and
/// methods of the `go` package.
pub fn old_special(symbol: &[u8]) -> Option<&[u8]> {
    const KINDS: [&[u8]; 9] = [
        b"itab",
        b"string",
        b"func",
        b"info",
        b"link",
        b"cuinfo",
        b"constinfo",
        b"importpath",
        b"typelink",
    ];
    let rest = symbol.strip_prefix(b"go.")?;
    let is_special = rest == b"buildid"
        || find(rest, b".")
            .is_some_and(|dot| dot + 1 < rest.len() && KINDS.contains(&&rest[..dot]));
    is_special.then_some(rest)
}

/// A node with text.
pub const fn part(kind: Kind, text: &[u8]) -> Stored<'_> {
    Stored::new(kind, NodeData::None, Some(text))
}

/// A symbol without parts so far.
pub const fn symbol_of<'a>(kind: Kind) -> Tree<'a> {
    Tree::new(Stored::new(kind, NodeData::None, None))
}

/// Charge `units` of work against the shared budget without moving the cursor.
///
/// The shared cursor is the only work meter the combinator layer exposes, so a
/// scan that works on a slice charges by advancing over it and rewinding.
///
/// The cursor never moves, so its offset says nothing about the symbol and a
/// budget error carries none.
pub fn charge(cursor: &mut Cursor<'_, '_>, units: usize) -> Result<(), ParseError> {
    let checkpoint = cursor.checkpoint();
    let charged = cursor.advance(units).map(|_| ());
    cursor.reset(checkpoint);
    charged.map_err(|fail| ParseError::new(ParseError::from(fail).kind()))
}

/// Classify a whole name.
fn parse_name<'a>(symbol: &'a [u8], cursor: &mut Cursor<'_, '_>) -> Result<Tree<'a>, ParseError> {
    if symbol.is_empty() {
        return Err(cursor.invalid_in(symbol, 0));
    }

    if let Some(rest) = symbol.strip_prefix(b"type:") {
        return parse_type_descriptor(rest).map(Tree::new);
    }
    if let Some(rest) = symbol.strip_prefix(b"go:") {
        return parse_special(rest, cursor);
    }
    if let Some(tree) = super::gccgo::parse(symbol, cursor)? {
        return Ok(tree);
    }
    // Go 1.20 replaced the dot with a colon.
    if let Some(rest) = old_special(symbol) {
        return parse_special(rest, cursor);
    }
    if let Some(rest) = symbol.strip_prefix(b"type.") {
        return parse_type_descriptor(rest).map(Tree::new);
    }
    if let Some(rest) = symbol.strip_prefix(b"go.shape.") {
        if rest.is_empty() {
            return Err(cursor.invalid_in(rest, 0));
        }
        return Ok(Tree::new(part(Kind::Shape, rest)));
    }
    if let Some(rest) = symbol.strip_prefix(b"$") {
        return parse_constant(rest).map(Tree::new);
    }

    // The object-file version marker is appended by `go tool nm` after the
    // whole name, so strip it before splitting the package and local parts.
    let (symbol, version) = split_version(symbol);
    let mut tree = symbol_of(Kind::Function);

    // `gclocals·<hash>` and friends are package-less compiler data symbols.
    // Recognize them before package splitting, so the printed `gclocals.<hash>`
    // form still parses as one symbol.
    if !parse_data(symbol, &mut tree) {
        let (body, abi) = split_abi(symbol);
        let (package, local) = split_package(body);
        if local.is_empty() {
            return Err(cursor.invalid_in(local, 0));
        }
        if !package.is_empty() {
            tree.push(part(Kind::Package, package));
        }
        if let Some(abi) = abi {
            tree.root.data = NodeData::Abi(abi);
        }
        parse_local(local, cursor, &mut tree)?;
    }
    if let Some(version) = version {
        tree.push(part(Kind::Version, version));
    }
    Ok(tree)
}

/// Split the object-file symbol version (`<N>`) appended to static symbols.
///
/// `cmd/internal/objfile`'s `goobjName` appends `<1>` to every static symbol
/// read from an object file or export archive. The marker is not part of the
/// Go name; it is kept separately so printing can reproduce the tool's output.
fn split_version(name: &[u8]) -> (&[u8], Option<&[u8]>) {
    let Some(rest) = name.strip_suffix(b">") else {
        return (name, None);
    };
    let Some(open) = rfind(rest, b"<") else {
        return (name, None);
    };
    let version = &rest[open + 1..];
    let body = &name[..open];
    if body.is_empty() || version.is_empty() || !version.iter().all(u8::is_ascii_digit) {
        return (name, None);
    }
    (body, Some(version))
}

/// Strip one trailing ABI marker.
fn split_abi(name: &[u8]) -> (&[u8], Option<Abi>) {
    for abi in [Abi::Abi0, Abi::Internal, Abi::Wrap] {
        if let Some(body) = name.strip_suffix(abi.suffix().as_bytes())
            && !body.is_empty()
        {
            return (body, Some(abi));
        }
    }
    (name, None)
}

/// Split the escaped package path from the local name.
///
/// This mirrors `ir.splitPkg` in the Go compiler: the package path ends at the
/// first `.` after the last `/` that precedes any byte illegal in an import
/// path. Only ASCII `.` separates a package from its local name; `·` is a name
/// component (see [`parse_suffix`]).
pub fn split_package(name: &[u8]) -> (&[u8], &[u8]) {
    let bytes = name;
    let mut last_slash = 0;
    let mut i = 0;
    while i < bytes.len() {
        let byte = bytes[i];
        if byte == b'/' {
            last_slash = i;
        } else if !is_import_path_byte(byte) {
            break;
        }
        i += 1;
    }

    let mut j = last_slash;
    while j < bytes.len() {
        if bytes[j] == b'.' {
            return (&name[..j], &name[j + 1..]);
        }
        j += 1;
    }
    (&[], name)
}

/// Bytes allowed in a `PathToPrefix`-escaped import path.
pub const fn is_import_path_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~' | b'+' | b'/' | b'%')
}

/// Parse a `type:` descriptor.
fn parse_type_descriptor(rest: &[u8]) -> Result<Stored<'_>, ParseError> {
    if rest.is_empty() {
        return Err(ParseError::invalid_at(b"type:".len()));
    }
    let (kind, payload) =
        if let Some(payload) = rest.strip_prefix(TypeKind::Pointer.prefix().as_bytes()) {
            (TypeKind::Pointer, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::Equal.prefix().as_bytes()) {
            (TypeKind::Equal, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::EqualFunc.prefix().as_bytes()) {
            (TypeKind::EqualFunc, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::Hash.prefix().as_bytes()) {
            (TypeKind::Hash, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::HashFunc.prefix().as_bytes()) {
            (TypeKind::HashFunc, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::GcProg.prefix().as_bytes()) {
            (TypeKind::GcProg, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::NameData.prefix().as_bytes()) {
            (TypeKind::NameData, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::ImportPath.prefix().as_bytes()) {
            (TypeKind::ImportPath, payload)
        } else if let Some(payload) = rest.strip_prefix(TypeKind::NoAlg.prefix().as_bytes()) {
            (TypeKind::NoAlg, payload)
        } else if let Some(hash) = rest.strip_prefix(b".")
            && is_type_hash(hash)
        {
            // The hash of a type string that starts with a dot.
            (TypeKind::Plain, rest)
        } else if rest.starts_with(b".") {
            // An unknown `.tag.` descriptor would be silently misread as a type
            // string; reject it instead.
            return Err(ParseError::invalid_at(b"type:".len()));
        } else {
            (TypeKind::Plain, rest)
        };
    Ok(Stored::new(
        Kind::TypeDescriptor,
        NodeData::Type(kind),
        Some(payload),
    ))
}

/// True for the hash that `typeSymbolMangle` in the linker puts for a long name: six
/// bytes in base64.
fn is_type_hash(bytes: &[u8]) -> bool {
    bytes.len() == 8
        && bytes
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/'))
}

/// True for `type.<hash>`, a hashed type name from before Go 1.20.
///
/// Digits alone would be a variable of a C function, `type.1234`.
pub fn is_old_type_hash(symbol: &[u8]) -> bool {
    symbol.strip_prefix(b"type.").is_some_and(|rest| {
        let hash = rest.strip_prefix(b".").unwrap_or(rest);
        is_type_hash(hash) && !is_index(hash)
    })
}

/// Parse a `go:` special symbol.
fn parse_special<'a>(rest: &'a [u8], cursor: &mut Cursor<'_, '_>) -> Result<Tree<'a>, ParseError> {
    let (kind, payload) = find(rest, b".").map_or((rest, &[][..]), |index| {
        (&rest[..index], &rest[index + 1..])
    });
    if kind.is_empty() {
        return Err(cursor.invalid_in(rest, 0));
    }
    if kind == b"itab" {
        let (concrete, iface) = split_itab(payload, cursor)?;
        let mut tree = symbol_of(Kind::InterfaceTable);
        tree.push(part(Kind::Type, concrete));
        tree.push(part(Kind::Type, iface));
        return Ok(tree);
    }
    if kind == b"string" {
        if payload.is_empty() {
            return Err(cursor.invalid_in(rest, rest.len()));
        }
        return Ok(Tree::new(part(Kind::String, payload)));
    }
    let mut tree = symbol_of(Kind::Special);
    tree.push(part(Kind::Name, kind));
    if !payload.is_empty() {
        tree.push(part(Kind::Payload, payload));
    }
    Ok(tree)
}

/// Split `go:itab`'s payload at its first depth-zero comma.
fn split_itab<'a>(
    payload: &'a [u8],
    cursor: &mut Cursor<'_, '_>,
) -> Result<(&'a [u8], &'a [u8]), ParseError> {
    let mut depth = 0_usize;
    for (index, byte) in payload.iter().enumerate() {
        charge(cursor, 1)?;
        match byte {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                let (concrete, rest) = payload.split_at(index);
                let iface = rest.get(1..).unwrap_or(&[]);
                if concrete.is_empty() || iface.is_empty() {
                    return Err(cursor.invalid_in(payload, index));
                }
                return Ok((concrete, iface));
            }
            _ => {}
        }
    }
    Err(cursor.invalid_in(payload, payload.len()))
}

/// Parse a `$` compiler constant.
fn parse_constant(rest: &[u8]) -> Result<Stored<'_>, ParseError> {
    let (class, value) =
        if let Some(value) = rest.strip_prefix(ConstantClass::F32.prefix().as_bytes()) {
            (ConstantClass::F32, value)
        } else if let Some(value) = rest.strip_prefix(ConstantClass::F64.prefix().as_bytes()) {
            (ConstantClass::F64, value)
        } else if let Some(value) = rest.strip_prefix(ConstantClass::I32.prefix().as_bytes()) {
            (ConstantClass::I32, value)
        } else if let Some(value) = rest.strip_prefix(ConstantClass::I64.prefix().as_bytes()) {
            (ConstantClass::I64, value)
        } else if let Some(value) = rest.strip_prefix(ConstantClass::I128.prefix().as_bytes()) {
            (ConstantClass::I128, value)
        } else {
            return Err(ParseError::invalid_at(b"$".len()));
        };
    if value.is_empty()
        || !value
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'+'))
    {
        return Err(ParseError::invalid_at(b"$".len()));
    }
    Ok(Stored::new(
        Kind::Constant,
        NodeData::Constant(class),
        Some(value),
    ))
}

/// Parse the local part of the symbol `tree`.
fn parse_local<'a>(
    local: &'a [u8],
    cursor: &mut Cursor<'_, '_>,
    tree: &mut Tree<'a>,
) -> Result<(), ParseError> {
    // `pkg..inittask` splits at the first `.`, leaving `.inittask` as the
    // local part; the doubled dot is part of the compiler's naming.
    if let Some(rest) = local.strip_prefix(b".") {
        if rest == b"inittask" {
            tree.root.kind = Kind::InitTask;
            return Ok(());
        }
        if let Some(ty) = rest.strip_prefix(b"dict.")
            && !ty.is_empty()
        {
            tree.root.kind = Kind::Dictionary;
            tree.push(part(Kind::Type, ty));
            return Ok(());
        }
        for kind in [
            Kind::InterfaceSwitch,
            Kind::TypeAssert,
            Kind::GoBytes,
            Kind::StaticTemp,
        ] {
            // The table spells the prefix as printed, after the package's dot.
            let prefix = kind.local_prefix().as_bytes();
            if let Some(index) = local.strip_prefix(prefix)
                && is_index(index)
            {
                tree.root.kind = kind;
                tree.push(part(Kind::Index, index));
                return Ok(());
            }
        }
        return Err(cursor.invalid_in(rest, 0));
    }

    if let Some(rest) = local.strip_prefix(b"glob..") {
        let function = rest.strip_suffix("·f".as_bytes());
        let rest = function.unwrap_or(rest);
        if rest.is_empty()
            || !rest
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
        {
            return Err(cursor.invalid_in(rest, 0));
        }
        tree.root.kind = Kind::GlobalClosure;
        tree.push(part(Kind::Name, rest));
        if function.is_some() {
            tree.push(Stored::new(Kind::FuncValue, NodeData::None, None));
        }
        return Ok(());
    }

    if parse_data(local, tree) {
        return Ok(());
    }
    parse_function(local, cursor, tree)
}

/// True for a non-empty run of ASCII digits.
pub fn is_index(index: &[u8]) -> bool {
    !index.is_empty() && index.iter().all(u8::is_ascii_digit)
}

/// Parse a compiler data symbol into `tree`, if the local part has that shape.
fn parse_data<'a>(local: &'a [u8], tree: &mut Tree<'a>) -> bool {
    let Some((name, payload)) = split_data(local) else {
        return false;
    };
    tree.root.kind = Kind::Data;
    tree.push(part(Kind::Name, name));
    tree.push(part(Kind::Payload, payload));
    true
}

/// Split a compiler data symbol into its identifier and opaque payload.
fn split_data(local: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = ident_end(local, 0)?;
    let name = local.get(..end)?;
    if !DATA_PREFIXES.contains(&name) {
        return None;
    }
    let separator = dot_len(local, end)?;
    let payload = local.get(end + separator..)?;
    if !payload.iter().all(|byte| {
        byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'=' | b'*' | b'_' | b'-')
    }) {
        return None;
    }
    Some((name, payload))
}

/// Parse a function, method, closure or wrapper.
fn parse_function<'a>(
    local: &'a [u8],
    cursor: &mut Cursor<'_, '_>,
    tree: &mut Tree<'a>,
) -> Result<(), ParseError> {
    let mut pos = 0;
    let method = local.starts_with(b"(");
    if method {
        let end = scan_balanced(local, 0, cursor)?;
        let inner = local
            .get(1..end - 1)
            .ok_or_else(|| cursor.invalid_in(local, 1))?;
        let (pointer, ty) = inner
            .strip_prefix(b"*")
            .map_or((NodeData::None, inner), |ty| (NodeData::Pointer, ty));
        if ty.is_empty() {
            return Err(cursor.invalid_in(local, 1));
        }
        let separator = dot_len(local, end).ok_or_else(|| cursor.invalid_in(local, end))?;
        pos = end + separator;
        tree.push(Stored::new(Kind::Receiver, pointer, Some(ty)));
    }

    let name_end = if method {
        qualified_name_end(local, pos).or_else(|| ident_end(local, pos))
    } else {
        ident_end(local, pos)
    }
    .ok_or_else(|| cursor.invalid_in(local, pos))?;
    let mut end = name_end;
    if local.get(end) == Some(&b'[') {
        end = scan_balanced(local, end, cursor)?;
    }
    let name = local
        .get(pos..end)
        .ok_or_else(|| cursor.invalid_in(local, pos))?;

    tree.push(part(Kind::Name, name));

    let mut next = end;
    while next < local.len() {
        let (suffix, after) = parse_suffix(local, next, cursor)?;
        tree.push(suffix);
        next = after;
    }
    Ok(())
}

/// Parse one suffix component starting at `pos`.
fn parse_suffix<'a>(
    local: &'a [u8],
    pos: usize,
    cursor: &mut Cursor<'_, '_>,
) -> Result<(Stored<'a>, usize), ParseError> {
    charge(cursor, 1)?;

    if local.get(pos) == Some(&b'-') {
        let rest = local
            .get(pos + 1..)
            .ok_or_else(|| cursor.invalid_in(local, pos + 1))?;
        if rest.starts_with(b"fm") {
            return Ok((
                Stored::new(Kind::MethodValue, NodeData::None, None),
                pos + 1 + b"fm".len(),
            ));
        }
        if rest.starts_with(b"range") {
            let start = pos + 1 + b"range".len();
            let end = digit_end(local, start);
            if end == start {
                return Err(cursor.invalid_in(local, start));
            }
            return Ok((part(Kind::Range, local.get(start..end).unwrap_or(&[])), end));
        }
        return Err(cursor.invalid_in(local, pos + 1));
    }

    let separator = dot_len(local, pos).ok_or_else(|| cursor.invalid_in(local, pos))?;
    let after = pos + separator;

    // `·f` is the function-value marker; the middle dot distinguishes it from
    // an inlined function named `f`.
    if separator == MIDDLE_DOT_LEN && local.get(after..) == Some(b"f") {
        return Ok((
            Stored::new(Kind::FuncValue, NodeData::None, None),
            local.len(),
        ));
    }

    for (prefix, kind) in [
        (b"func".as_slice(), Kind::Closure),
        (b"gowrap".as_slice(), Kind::GoWrap),
        (b"deferwrap".as_slice(), Kind::DeferWrap),
    ] {
        if local
            .get(after..)
            .is_some_and(|rest| rest.starts_with(prefix))
        {
            let start = after + prefix.len();
            let end = digit_end(local, start);
            if end > start {
                let digits = local.get(start..end).unwrap_or(&[]);
                return Ok((part(kind, digits), end));
            }
        }
    }

    let run_end = component_end(local, after);
    let component = local.get(after..run_end).unwrap_or(&[]);
    if let Some(index) = component.strip_prefix(b"jump")
        && is_index(index)
    {
        return Ok((part(Kind::JumpTable, index), run_end));
    }
    for prefix in INTERNAL_SUFFIXES {
        if let Some(tail) = component.strip_prefix(prefix)
            && tail
                .iter()
                .all(|byte| byte.is_ascii_digit() || matches!(byte, b'<' | b'>'))
        {
            return Ok((part(Kind::Internal, component), run_end));
        }
    }

    let digits_end = digit_end(local, after);
    if digits_end > after {
        return Ok((
            part(Kind::Nested, local.get(after..digits_end).unwrap_or(&[])),
            digits_end,
        ));
    }

    // An inlined component can itself be a method name when the inlined call
    // had a receiver: `(*sweepLocked).sweep.(*mheap).freeSpan.func3`.
    let mut end = if local.get(after) == Some(&b'(') {
        let receiver_end = scan_balanced(local, after, cursor)?;
        let separator =
            dot_len(local, receiver_end).ok_or_else(|| cursor.invalid_in(local, receiver_end))?;
        ident_end(local, receiver_end + separator)
            .ok_or_else(|| cursor.invalid_in(local, receiver_end + separator))?
    } else {
        qualified_name_end(local, after)
            .or_else(|| ident_end(local, after))
            .ok_or_else(|| cursor.invalid_in(local, after))?
    };
    if local.get(end) == Some(&b'[') {
        end = scan_balanced(local, end, cursor)?;
    }
    let name = local.get(after..end).unwrap_or(&[]);
    Ok((part(Kind::Inlined, name), end))
}

/// The byte length of a `.` or `·` separator at `pos`.
fn dot_len(bytes: &[u8], pos: usize) -> Option<usize> {
    if bytes.get(pos) == Some(&b'.') {
        Some(1)
    } else if bytes.get(pos..pos + MIDDLE_DOT_LEN) == Some(MIDDLE_DOT) {
        Some(MIDDLE_DOT_LEN)
    } else {
        None
    }
}

/// End of an identifier at `pos`, or `None` when there is none.
fn ident_end(bytes: &[u8], pos: usize) -> Option<usize> {
    let mut end = pos;
    while let Some(byte) = bytes.get(end) {
        end += match byte {
            b'0'..=b'9' if end == pos => return None,
            b'0'..=b'9' | b'A'..=b'Z' | b'a'..=b'z' | b'_' => 1,
            0x80.. => match unicode_letter(bytes.get(end..)?) {
                Some((letter, _)) if end == pos && letter.is_numeric() => return None,
                Some((_, length)) => length,
                None => break,
            },
            _ => break,
        };
    }
    (end > pos).then_some(end)
}

/// The letter or digit that starts `bytes`, and its length.
fn unicode_letter(bytes: &[u8]) -> Option<(char, usize)> {
    let chunk = bytes.get(..4).unwrap_or(bytes).utf8_chunks().next()?;
    let letter = chunk
        .valid()
        .chars()
        .next()
        .filter(|c| c.is_alphanumeric())?;
    Some((letter, letter.len_utf8()))
}

/// End of a package-qualified method name (`pkg/path.Method`) at `pos`.
///
/// `ir.MethodSymSuffix` prefixes an unexported method with its escaped package
/// path when the method comes from a different package than the receiver type,
/// producing `(*T).pkg/path.method`. `objabi.PathToPrefix` escapes every `.` in
/// the last path segment, so the first `.` after the last `/` separates the
/// path from the method name. A `/` cannot occur in an identifier, so its
/// presence distinguishes a qualifier from a plain method name followed by an
/// inlined-function suffix.
fn qualified_name_end(bytes: &[u8], pos: usize) -> Option<usize> {
    let mut last_slash = None;
    let mut i = pos;
    while i < bytes.len() && is_import_path_byte(bytes[i]) {
        if bytes[i] == b'/' {
            last_slash = Some(i);
        }
        i += 1;
    }
    let slash = last_slash?;
    let mut separator = slash;
    while bytes.get(separator).is_some_and(|byte| *byte != b'.') {
        if !is_import_path_byte(bytes[separator]) {
            return None;
        }
        separator += 1;
    }
    if bytes.get(separator) != Some(&b'.') {
        return None;
    }
    ident_end(bytes, separator + 1)
}

/// End of a run of ASCII digits at `pos` (equal to `pos` when there is none).
fn digit_end(bytes: &[u8], pos: usize) -> usize {
    let mut end = pos;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    end
}

/// End of a compiler-internal suffix component (`arginfo1<1>`, `stkobj`, …).
fn component_end(bytes: &[u8], pos: usize) -> usize {
    let mut end = pos;
    while bytes
        .get(end)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'<' | b'>'))
    {
        end += 1;
    }
    end
}

/// End of the balanced group that starts at `start`.
///
/// The group is scanned iteratively, so the closer stack is sized for the hard
/// depth ceiling and the resolved budget is enforced against it.
fn scan_balanced(
    bytes: &[u8],
    start: usize,
    cursor: &mut Cursor<'_, '_>,
) -> Result<usize, ParseError> {
    let depth_limit = usize::from(cursor.depth_limit());
    let mut closers = [0_u8; HARD_DEPTH];
    let mut depth = 0;
    let mut i = start;
    while i < bytes.len() {
        charge(cursor, 1)?;
        match bytes[i] {
            opener @ (b'(' | b'[' | b'{') => {
                if depth >= depth_limit {
                    return Err(cursor.error_in(
                        ParseErrorKind::Budget(BudgetKind::ParseDepth),
                        bytes,
                        i,
                    ));
                }
                closers[depth] = match opener {
                    b'(' => b')',
                    b'[' => b']',
                    _ => b'}',
                };
                depth += 1;
            }
            closer @ (b')' | b']' | b'}') => {
                if depth == 0 || closers[depth - 1] != closer {
                    return Err(cursor.invalid_in(bytes, i));
                }
                depth -= 1;
                if depth == 0 {
                    return Ok(i + 1);
                }
            }
            _ => {}
        }
        i += 1;
    }
    Err(cursor.error_in(ParseErrorKind::UnexpectedEnd, bytes, bytes.len()))
}

#[cfg(test)]
mod tests;
