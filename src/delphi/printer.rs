//! Printer for parsed Free Pascal linker names.
//!
//! The printed text is this crate's contract, not Pascal source: the unit,
//! scope chain and member are joined with `.`, the signature is written as a
//! parameter list and an optional result type, and every token is printed as
//! mangled. A compiler data symbol keeps its prefix (`U_$`, `VMT_$`, `RTTI_$`,
//! `INIT_$`, `INIT$_$`, `FINALIZE$_$`) and its `$indirect` marker verbatim.

use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Render the linker name `root`.
pub fn print<W: fmt::Write + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    out.write_str(match root.kind() {
        Kind::UnitVariable => "U_$",
        Kind::VirtualMethodTable => "VMT_$",
        Kind::RuntimeTypeInfo => "RTTI_$",
        Kind::TypeInit => "INIT_$",
        Kind::UnitInit => "INIT$_$",
        Kind::UnitFinalize => "FINALIZE$_$",
        _ => "",
    })?;
    let mut parameters = 0;
    for part in root.children() {
        match part.kind() {
            Kind::Unit => {}
            Kind::Program => out.write_str("P$")?,
            Kind::Parameter => {
                out.write_str(if parameters == 0 { "(" } else { ", " })?;
                parameters += 1;
            }
            Kind::Result => out.write_str(if parameters == 0 { "(): " } else { "): " })?,
            _ => out.write_str(".")?,
        }
        match part.data() {
            NodeData::ArrayOf => out.write_str("array of ")?,
            NodeData::ArrayOfConst => out.write_str("array of const")?,
            _ => {}
        }
        write_escaped(out, part.text().unwrap_or_default(), Escape::Identifier)?;
    }
    if root.kind() == Kind::Routine {
        // A result has closed the list.
        match root.children().last().map(NodeRef::kind) {
            Some(Kind::Result) => {}
            Some(Kind::Parameter) => out.write_str(")")?,
            _ => out.write_str("()")?,
        }
    }
    if root.data() == NodeData::Indirect {
        out.write_str("$indirect")?;
    }
    Ok(())
}
