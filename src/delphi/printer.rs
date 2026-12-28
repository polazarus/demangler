//! Printer for parsed Free Pascal linker names.
//!
//! The printed text is this crate's contract, not Pascal source: the unit,
//! scope chain and member are joined with `.`, the signature is written as a
//! parameter list and an optional result type, and every token is printed as
//! mangled. A compiler data symbol keeps its prefix (`U_$`, `VMT_$`, `RTTI_$`,
//! `INIT_$`, `INIT$_$`, `FINALIZE$_$`) and its `$indirect` marker verbatim.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Render the linker name `root`.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    out.write_str(root.kind().prefix())?;
    let mut parameters = 0;
    let name_only = out.omits_signature();
    for part in root.children() {
        if name_only && matches!(part.kind(), Kind::Parameter | Kind::Result | Kind::Checksum) {
            break;
        }
        match part.kind() {
            Kind::Unit => {}
            Kind::Program => out.write_str("P$")?,
            Kind::Checksum => out.write_str("($")?,
            Kind::Parameter => {
                out.write_str(if parameters == 0 { "(" } else { ", " })?;
                parameters += 1;
            }
            Kind::Result => out.write_str(if parameters == 0 { "(): " } else { "): " })?,
            _ => out.write_str(".")?,
        }
        match part.data() {
            NodeData::ArrayOf => out.write_role(Role::Qualifier, "array of ")?,
            NodeData::ArrayOfConst => out.write_role(Role::Type, "array of const")?,
            _ => {}
        }
        let role = match part.kind() {
            Kind::Name => Role::Name,
            Kind::Parameter | Kind::Result => Role::Type,
            Kind::Checksum => Role::Text,
            _ => Role::Scope,
        };
        out.with_role(role, |out| {
            write_escaped(out, part.text().unwrap_or_default(), Escape::Identifier)
        })?;
    }
    if root.kind() == Kind::Routine && !name_only {
        // A result has closed the list.
        match root.children().last().map(NodeRef::kind) {
            Some(Kind::Result) => {}
            Some(Kind::Parameter | Kind::Checksum) => out.write_str(")")?,
            _ => out.write_str("()")?,
        }
    }
    if root.data() == NodeData::Indirect {
        out.write_str("$indirect")?;
    }
    Ok(())
}
