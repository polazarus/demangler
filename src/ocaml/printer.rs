//! Printer for parsed OCaml linker names.
//!
//! The printed text is this crate's contract, not OCaml source: the
//! compilation-unit path and the member are joined with `.`, the numeric stamp
//! is dropped and the compiler's `$XX` escapes are decoded to the byte they
//! stand for. A static-data label keeps its number, and a runtime helper is
//! printed as it stands, because its linker name already is the C identifier.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{MarkerJoin, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Render one parsed name.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    if let Some(text) = root.text() {
        return out.with_role(Role::Name, |out| write_name(out, text));
    }
    let join = match root.data() {
        NodeData::Join(join) => join,
        NodeData::None => MarkerJoin::Dot,
    };
    let count = root.child_count();
    for (index, part) in root.children().iter().enumerate() {
        if index > 0 {
            out.write_str(join.as_str())?;
        }
        let role = if index + 1 == count {
            Role::Name
        } else {
            Role::Scope
        };
        out.with_role(role, |out| write_name(out, part.text().unwrap_or_default()))?;
    }
    Ok(())
}

/// Write mangled name bytes, decoding `$XX` escapes.
///
/// The compiler escapes every byte outside `[A-Za-z0-9_.]`, so decoding turns
/// `$2b$21` back into the operator `+!`. A `.` is never escaped (it is the path
/// separator), so a hand-written `$2e` is kept verbatim and the printed dotted
/// path stays unambiguous, unless it starts an operator in a name of OCaml 4; an escape for a non-printable byte is kept too,
/// because there is no readable spelling for it.
pub fn write_name<W: fmt::Write + ?Sized>(out: &mut W, bytes: &[u8]) -> fmt::Result {
    let mut literal = 0;
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'$'
            && let (Some(high), Some(low)) =
                (hex_value(bytes, index + 1), hex_value(bytes, index + 2))
        {
            let byte = high * 16 + low;
            // OCaml 4 also escapes the first dot of an indexing operator, `.%()`.
            let is_older_index = index == 0 && bytes.get(3) == Some(&b'$');
            if byte.is_ascii_graphic() && (byte != b'.' || is_older_index) {
                write_escaped(out, &bytes[literal..index], Escape::Verbatim)?;
                if byte == b'\\' {
                    // Identifier bytes use the reversible escape policy; a
                    // decoded backslash must not become a raw `\`.
                    out.write_str("\\\\")?;
                } else {
                    out.write_char(char::from(byte))?;
                }
                index += 3;
                literal = index;
                continue;
            }
        }
        index += 1;
    }
    write_escaped(out, &bytes[literal..], Escape::Verbatim)
}

/// The value of the lowercase hexadecimal digit at `index`, if there is one.
fn hex_value(bytes: &[u8], index: usize) -> Option<u8> {
    match bytes.get(index)? {
        byte @ b'0'..=b'9' => Some(byte - b'0'),
        byte @ b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}
