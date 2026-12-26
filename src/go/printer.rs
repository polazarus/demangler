//! Printer for parsed Go symbol names.
//!
//! Printing never allocates for the common case: identifiers and separators
//! are written straight into the formatter, and `%XX` escapes are decoded into
//! a bounded `String` only when the input contains one. Text is rendered from
//! symbol bytes, so a name that is not valid UTF-8 prints `\xNN` escapes.

use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use super::text::decoded;
use crate::parse::{Escape, write_escaped};

/// Write `bytes` as identifier text.
fn write_text<W: fmt::Write + ?Sized>(f: &mut W, bytes: &[u8]) -> fmt::Result {
    write_escaped(f, bytes, Escape::Identifier)
}

/// Write `bytes` with `%XX` escapes decoded.
fn write_unescaped<W: fmt::Write + ?Sized>(f: &mut W, bytes: &[u8]) -> fmt::Result {
    f.write_str(&decoded(bytes))
}

/// Write the parsed name `root`.
pub fn print<W: fmt::Write + ?Sized>(root: NodeRef<'_>, f: &mut W) -> fmt::Result {
    let text = root.text().unwrap_or_default();
    match (root.kind(), root.data()) {
        (Kind::TypeDescriptor, NodeData::Type(kind)) => {
            f.write_str("type:")?;
            f.write_str(kind.prefix())?;
            if kind.is_opaque() {
                write_escaped(f, text, Escape::Verbatim)
            } else {
                write_unescaped(f, text)
            }
        }
        (Kind::Constant, NodeData::Constant(class)) => {
            f.write_str("$")?;
            f.write_str(class.prefix())?;
            write_text(f, text)
        }
        (Kind::Shape, _) => {
            f.write_str("go.shape.")?;
            write_unescaped(f, text)
        }
        (Kind::String, _) => {
            f.write_str("go:string.")?;
            write_escaped(f, text, Escape::Verbatim)
        }
        (Kind::InterfaceTable, _) => {
            for (part, before) in root.children().iter().zip(["go:itab.", ","]) {
                f.write_str(before)?;
                write_unescaped(f, part.text().unwrap_or_default())?;
            }
            Ok(())
        }
        (Kind::Special, _) => {
            f.write_str("go:")?;
            for part in root.children() {
                let text = part.text().unwrap_or_default();
                if part.kind() == Kind::Payload {
                    f.write_str(".")?;
                    write_unescaped(f, text)?;
                } else {
                    write_text(f, text)?;
                }
            }
            Ok(())
        }
        _ => print_symbol(root, f),
    }
}

/// Write a package-qualified or package-local symbol.
fn print_symbol<W: fmt::Write + ?Sized>(root: NodeRef<'_>, f: &mut W) -> fmt::Result {
    let mut parts = root.children().iter();
    if let Some(package) = root.child(0)
        && package.kind() == Kind::Package
    {
        let _ = parts.next();
        write_unescaped(f, package.text().unwrap_or_default())?;
        f.write_str(".")?;
    }
    f.write_str(root.kind().local_prefix())?;
    parts.try_for_each(|part| print_part(part, f))
}

/// Write a part of a symbol after its package.
fn print_part<W: fmt::Write + ?Sized>(part: NodeRef<'_>, f: &mut W) -> fmt::Result {
    let text = part.text().unwrap_or_default();
    let before = match part.kind() {
        Kind::Name | Kind::Type => return write_unescaped(f, text),
        Kind::Receiver => {
            let pointer = part.data() == NodeData::Pointer;
            f.write_str(if pointer { "(*" } else { "(" })?;
            write_unescaped(f, text)?;
            return f.write_str(").");
        }
        Kind::Inlined => {
            f.write_str(".")?;
            return write_unescaped(f, text);
        }
        Kind::Version => {
            f.write_str("<")?;
            write_text(f, text)?;
            return f.write_str(">");
        }
        Kind::Closure => ".func",
        Kind::GoWrap => ".gowrap",
        Kind::DeferWrap => ".deferwrap",
        Kind::Range => "-range",
        Kind::MethodValue => "-fm",
        Kind::FuncValue => ".f",
        Kind::JumpTable => ".jump",
        Kind::Payload | Kind::Nested | Kind::Internal => ".",
        _ => "",
    };
    f.write_str(before)?;
    write_text(f, text)
}

#[cfg(test)]
mod tests;
