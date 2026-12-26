//! Dotted rendering of a parsed gfortran name.
//!
//! The display form is documented in [`crate::fortran`]: a module symbol prints
//! as `<module>.<member>`, an external name without its appended underscore, the
//! main program as `main`, and a generated derived-type helper as
//! `<module>.<Type>'<helper>`. Parsing has already validated every byte, so
//! printing only writes text.

use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Write the dotted spelling of the symbol `root`.
pub fn print<W: fmt::Write + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    if root.kind() == Kind::Main {
        return out.write_str("main");
    }
    if let Some(name) = root.text() {
        return write_escaped(out, name, Escape::Identifier);
    }
    for (index, part) in root.children().iter().enumerate() {
        if index > 0 {
            out.write_str(".")?;
        }
        write_escaped(out, part.text().unwrap_or_default(), Escape::Identifier)?;
    }
    match root.data() {
        NodeData::Helper(tag) => out.write_str(tag.suffix()),
        NodeData::None => Ok(()),
    }
}
