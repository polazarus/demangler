//! Names of GCC's Go compiler (gccgo), whose encoding `names.cc` in its front end
//! describes.
//!
//! A name is `package.name` or `package.type.method`, each part encoded with
//! underscores: `archive_1tar.Header` is `archive/tar.Header`. That looks like a
//! name of the Go toolchain with odd identifiers, so only the names that nothing
//! else writes are read here: those with two dots, before a suffix
//! (`archive_1tar.Header..d`) or after the name of a table (`type.._2int`).

use alloc::borrow::Cow;
use alloc::vec::Vec;

use super::node::{Kind, NodeData, Tree};
use super::parser::{charge, is_index, part, symbol_of};
use crate::ParseError;
use crate::parse::{Cursor, find};

/// Suffixes of a function, a type or a package that have no number.
const SUFFIXES: [&[u8]; 10] = [
    b"f", b"d", b"p", b"g", b"r", b"eq", b"hash", b"stub", b"import", b"types",
];

/// Parse `symbol`, or give `None` if it is not surely a name of gccgo.
pub fn parse<'a>(
    symbol: &'a [u8],
    cursor: &mut Cursor<'_, '_>,
) -> Result<Option<Tree<'a>>, ParseError> {
    let Some((head, tail)) = split(symbol) else {
        return Ok(None);
    };
    charge(cursor, symbol.len())?;
    Ok(match head {
        b"type" => type_descriptor(tail),
        b"imt" => interface_table(tail, NodeData::None),
        b"pimt" => interface_table(tail, NodeData::Pointer),
        b"go" | b"gcbits" if is_part(tail) || is_index(tail) => {
            let mut tree = symbol_of(Kind::GccgoData);
            tree.push(part(Kind::Name, head));
            tree.push(part(Kind::Payload, tail));
            Some(tree)
        }
        _ => symbol_with_suffix(head, tail),
    })
}

/// `name` before and after its first two dots.
fn split(name: &[u8]) -> Option<(&[u8], &[u8])> {
    let dots = find(name, b"..")?;
    Some((&name[..dots], &name[dots + 2..]))
}

/// `type..<type literal>`, or its GC symbol.
fn type_descriptor(tail: &[u8]) -> Option<Tree<'_>> {
    let (literal, gc) = match split(tail) {
        Some((literal, b"g")) => (literal, true),
        Some(_) => return None,
        None => (tail, false),
    };
    // Only a named type has no escape, and it does not get a symbol of this form.
    if !(is_part(literal) && literal.contains(&b'_')) {
        return None;
    }
    let mut tree = symbol_of(Kind::GccgoType);
    tree.push(part(Kind::Type, literal));
    if gc {
        tree.push(part(Kind::GccgoSuffix, b"g"));
    }
    Some(tree)
}

/// `imt..<interface>..<type>`.
fn interface_table(tail: &[u8], pointer: NodeData) -> Option<Tree<'_>> {
    let (interface, concrete) = split(tail)?;
    let mut tree = symbol_of(Kind::GccgoInterfaceTable);
    tree.root.data = pointer;
    let is_type = |ty: &[u8]| ty.split(|byte| *byte == b'.').all(is_part);
    if !(is_type(interface) && is_type(concrete)) {
        return None;
    }
    tree.push(part(Kind::Type, interface));
    tree.push(part(Kind::Type, concrete));
    Some(tree)
}

/// `<package>.<name>..<suffix>`, where the name of a type has no package if the
/// language defines it.
fn symbol_with_suffix<'a>(head: &'a [u8], tail: &'a [u8]) -> Option<Tree<'a>> {
    let mut tree = symbol_of(Kind::GccgoSymbol);
    let mut names = head.split(|byte| *byte == b'.');
    let first = names.next()?;
    let mut last = None;
    if !is_part(first) {
        return None;
    }
    let alone = first.len() == head.len();
    let of_type = matches!(
        split(tail).map_or(tail, |(suffix, _)| suffix),
        b"d" | b"p" | b"g" | b"eq" | b"hash"
    );
    let kind = if alone && of_type {
        Kind::Name
    } else {
        Kind::Package
    };
    tree.push(part(kind, first));
    for name in names {
        if !is_part(name) {
            return None;
        }
        tree.push(part(Kind::Name, name));
        last = Some(name);
    }

    let (tail, clone) = split_clone(tail);
    let mut rest = Some(tail);
    while let Some(tail) = rest {
        let (suffix, next) =
            split(tail).map_or((tail, None), |(suffix, next)| (suffix, Some(next)));
        rest = next;
        let suffix = match suffix.strip_prefix(b"func") {
            // The Go toolchain has `pkg.glob..func1`, too.
            Some(number) if is_index(number) && (last != Some(b"glob") || rest.is_some()) => {
                part(Kind::Closure, number)
            }
            None if is_suffix(suffix) => part(Kind::GccgoSuffix, suffix),
            _ => return None,
        };
        tree.push(suffix);
    }
    if let Some(clone) = clone {
        tree.push(part(Kind::Internal, clone));
    }
    Some(tree)
}

/// Split off what GCC adds to the name of a copy it makes of a function, such as
/// `isra.0` or `cold`.
fn split_clone(tail: &[u8]) -> (&[u8], Option<&[u8]>) {
    for clone in [&b".isra."[..], b".part.", b".constprop.", b".cold"] {
        if let Some(at) = find(tail, clone)
            && at > 0
            && tail[at + 1..]
                .iter()
                .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'.')
        {
            return (&tail[..at], Some(&tail[at + 1..]));
        }
    }
    (tail, None)
}

/// True for a suffix other than `funcN`.
fn is_suffix(suffix: &[u8]) -> bool {
    let numbered = [&b"init"[..], b"thunk"]
        .iter()
        .any(|name| suffix.strip_prefix(*name).is_some_and(is_index));
    numbered || SUFFIXES.contains(&suffix)
}

/// True for an encoded part of a name: letters, digits and escapes, not starting
/// with a digit.
fn is_part(bytes: &[u8]) -> bool {
    let mut rest = bytes;
    if rest.first().is_none_or(u8::is_ascii_digit) {
        return false;
    }
    while let Some((byte, after)) = rest.split_first() {
        rest = match byte {
            b'_' => match escape(after) {
                Some((_, after)) => after,
                None => return false,
            },
            byte if byte.is_ascii_alphanumeric() => after,
            _ => return false,
        };
    }
    true
}

/// The character of the escape that starts after an underscore, and what follows.
fn escape(bytes: &[u8]) -> Option<(char, &[u8])> {
    let (code, rest) = bytes.split_first()?;
    let digits = match code {
        b'x' => 2,
        b'u' => 4,
        b'U' => 8,
        _ => {
            let byte = match code {
                b'_' => b'_',
                b'0'..=b'9' => b"./*,{}[]()"[usize::from(code - b'0')],
                b'a' => b'"',
                b'b' => b' ',
                b'c' => b';',
                _ => return None,
            };
            return Some((char::from(byte), rest));
        }
    };
    let (hex, rest) = rest.split_at_checked(digits)?;
    let value = hex.iter().try_fold(0_u32, |value, digit| {
        Some((value << 4) | char::from(*digit).to_digit(16)?)
    })?;
    Some((char::from_u32(value)?, rest))
}

/// `bytes` with the escapes decoded.
pub fn unescape(bytes: &[u8]) -> Cow<'_, [u8]> {
    if !bytes.contains(&b'_') {
        return Cow::Borrowed(bytes);
    }
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((byte, after)) = rest.split_first() {
        rest = after;
        match escape(after).filter(|_| *byte == b'_') {
            Some((character, after)) => {
                decoded.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
                rest = after;
            }
            None => decoded.push(*byte),
        }
    }
    Cow::Owned(decoded)
}
