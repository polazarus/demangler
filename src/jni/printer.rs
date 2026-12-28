//! Java-like rendering of a parsed JNI name.
//!
//! The display form is documented in [`crate::jni`]: the dotted class path, the
//! method name and, for a long-form name, the argument list in parentheses.
//! Parsing has already checked every escape, so printing decodes them all.

use crate::role::{Role, Sink};
use core::fmt::{self, Write};

use super::node::{Kind, NodeData, NodeRef, decoded};

/// Write the Java-like spelling of the method `root`.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let name_only = out.omits_signature();
    for (index, part) in root.children().iter().enumerate() {
        if name_only && matches!(part.kind(), Kind::Primitive | Kind::Object) {
            break;
        }
        match part.kind() {
            Kind::Name => out.write_char('.')?,
            Kind::Primitive | Kind::Object => out.write_str(if index == 2 { "(" } else { ", " })?,
            Kind::Class | Kind::Method => {}
        }
        let dimensions = match part.data() {
            NodeData::Primitive {
                element,
                dimensions,
            } => {
                out.write_role(Role::Type, element.java_name())?;
                dimensions
            }
            data => {
                let role = if part.kind() == Kind::Name {
                    Role::Name
                } else {
                    Role::Scope
                };
                out.with_role(role, |out| {
                    write_decoded(part.text().unwrap_or_default(), out)
                })?;
                match data {
                    NodeData::Object { dimensions } => dimensions,
                    _ => 0,
                }
            }
        };
        for _ in 0..dimensions {
            out.write_str("[]")?;
        }
    }
    match root.data() {
        _ if name_only => Ok(()),
        NodeData::Signature if root.child_count() == 2 => out.write_str("()"),
        NodeData::Signature => out.write_char(')'),
        _ => Ok(()),
    }
}

/// Write an encoded name.
pub fn write_decoded<W: Write + ?Sized>(name: &[u8], out: &mut W) -> fmt::Result {
    match core::str::from_utf8(name) {
        Ok(text) if !name.contains(&b'_') => out.write_str(text),
        _ => decoded(name, '.').try_for_each(|ch| out.write_char(ch)),
    }
}
