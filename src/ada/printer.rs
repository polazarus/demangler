//! Printer for parsed Ada/GNAT names.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{Kind, NodeData, NodeRef, Suffix};
use crate::parse::{Escape, write_escaped};

/// Render a qualified Ada name and its compiler suffix.
///
/// The elaboration suffixes print as Ada attribute-style text. The operation,
/// entry and task suffixes name a generated subprogram of the entity, so they
/// print nothing: `pkg__prot__setN` and `pkg__prot__setP` both render as
/// `pkg.prot.set`, which is what `c++filt -s gnat` prints too. So do the number of a
/// homonym and that of a local symbol.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let mut copy = None;
    let own = root
        .children()
        .iter()
        .rposition(|part| !matches!(part.kind(), Kind::Overload | Kind::Copy));
    for (index, part) in root.children().iter().enumerate() {
        let text = part.text().unwrap_or_default();
        match part.kind() {
            Kind::Overload => {}
            Kind::Copy => copy = Some(text),
            _ => {
                if index > 0 {
                    out.write_str(".")?;
                }
                let role = if own == Some(index) {
                    Role::Name
                } else {
                    Role::Scope
                };
                out.with_role(role, |out| write_escaped(out, text, Escape::Identifier))?;
            }
        }
    }
    if let NodeData::Suffix(suffix) = root.data() {
        let text = match suffix {
            Suffix::ElabBody => "'Elab_Body",
            Suffix::ElabSpec => "'Elab_Spec",
            Suffix::Elaborated => "'Elaborated",
            Suffix::Size => "'Size",
            Suffix::Alignment => "'Alignment",
            Suffix::TypeSupport(support) => support.text(),
            Suffix::ProtectedOp | Suffix::EntryBarrier | Suffix::EntryBody | Suffix::TaskBody => "",
        };
        out.write_role(Role::Qualifier, text)?;
    }
    match copy {
        Some(text) if text.iter().any(u8::is_ascii_lowercase) => {
            out.with_role(Role::Suffix, |out| {
                out.write_str(" (")?;
                write_escaped(out, text, Escape::Identifier)?;
                out.write_str(")")
            })
        }
        _ => Ok(()),
    }
}
