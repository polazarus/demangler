//! Printer for parsed Objective-C symbols.
//!
//! Metadata is rendered with the project's stable canonical spelling; method
//! display forms are printed byte-for-byte as they were written.

use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Write the parsed symbol `root`.
pub fn print<W: fmt::Write + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let text = |kind| {
        let mut parts = root.children().iter();
        parts.find(|part| part.kind() == kind)?.text()
    };
    match root.data() {
        NodeData::Metadata(kind) => {
            out.write_str("Objective-C ")?;
            out.write_str(kind.description())?;
            write_name(" ", text(Kind::Subject), "", out)?;
            write_name(".", text(Kind::Member), "", out)?;
            write_name(" (", text(Kind::Category), ")", out)
        }
        NodeData::Method(kind) => {
            out.write_char(kind.sign())?;
            write_name("[", text(Kind::Class), "", out)?;
            write_name("(", text(Kind::Category), ")", out)?;
            write_name(" ", text(Kind::Selector), "]", out)
        }
        NodeData::None => {
            out.write_str("Objective-C block descriptor ")?;
            write_escaped(out, root.text().unwrap_or_default(), Escape::Verbatim)
        }
    }
}

/// Write a name, if there is one, between `before` and `after`.
fn write_name<W: fmt::Write + ?Sized>(
    before: &str,
    name: Option<&[u8]>,
    after: &str,
    out: &mut W,
) -> fmt::Result {
    let Some(name) = name else {
        return Ok(());
    };
    out.write_str(before)?;
    write_escaped(out, name, Escape::Identifier)?;
    out.write_str(after)
}
