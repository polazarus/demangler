//! Printer for parsed Go symbol names.
//!
//! Printing never allocates for the common case: identifiers and separators
//! are written straight into the formatter, and `%XX` escapes are decoded into
//! a bounded `String` only when the input contains one. Text is rendered from
//! symbol bytes, so a name that is not valid UTF-8 prints `\xNN` escapes.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{Kind, NodeData, NodeRef};
use super::text::{decoded, gccgo_decoded};
use crate::parse::{Escape, write_escaped};

/// Write `bytes` as identifier text.
fn write_text<W: fmt::Write + ?Sized>(f: &mut W, bytes: &[u8]) -> fmt::Result {
    write_escaped(f, bytes, Escape::Identifier)
}

/// Write `bytes` with `%XX` escapes decoded.
fn write_unescaped<W: fmt::Write + ?Sized>(f: &mut W, bytes: &[u8]) -> fmt::Result {
    f.write_str(&decoded(bytes))
}

/// Write a name of GCC's compiler, with its escapes decoded.
fn print_gccgo<W: Sink + ?Sized>(root: NodeRef<'_>, f: &mut W) -> fmt::Result {
    match (root.kind(), root.data()) {
        (Kind::GccgoType, _) => f.write_str("type..")?,
        (Kind::GccgoInterfaceTable, NodeData::Pointer) => f.write_str("pimt..")?,
        (Kind::GccgoInterfaceTable, _) => f.write_str("imt..")?,
        _ => {}
    }
    for (index, part) in root.children().iter().enumerate() {
        f.write_str(match part.kind() {
            Kind::Closure => "..func",
            _ if index == 0 => "",
            Kind::Name | Kind::Internal => ".",
            _ => "..",
        })?;
        let role = match part.kind() {
            Kind::Name => Role::Name,
            Kind::Closure => Role::Text,
            _ => Role::Scope,
        };
        f.write_role(role, &gccgo_decoded(part.text().unwrap_or_default()))?;
    }
    Ok(())
}

/// Write the parsed name `root`.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, f: &mut W) -> fmt::Result {
    if root.kind().is_gccgo() {
        return print_gccgo(root, f);
    }
    let text = root.text().unwrap_or_default();
    match (root.kind(), root.data()) {
        (Kind::TypeDescriptor, NodeData::Type(kind)) => {
            f.write_str("type:")?;
            f.write_str(kind.prefix())?;
            if kind.is_opaque() {
                write_escaped(f, text, Escape::Verbatim)
            } else {
                f.with_role(Role::Name, |f| write_unescaped(f, text))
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
fn print_symbol<W: Sink + ?Sized>(root: NodeRef<'_>, f: &mut W) -> fmt::Result {
    let mut parts = root.children().iter();
    if let Some(package) = root.child(0)
        && package.kind() == Kind::Package
    {
        let _ = parts.next();
        f.with_role(Role::Scope, |f| {
            write_unescaped(f, package.text().unwrap_or_default())
        })?;
        f.write_str(".")?;
    }
    f.write_str(root.kind().local_prefix())?;
    parts.try_for_each(|part| print_part(part, f))
}

/// Write a part of a symbol after its package.
fn print_part<W: Sink + ?Sized>(part: NodeRef<'_>, f: &mut W) -> fmt::Result {
    let text = part.text().unwrap_or_default();
    let before = match part.kind() {
        Kind::Name | Kind::Type => {
            return f.with_role(Role::Name, |f| write_unescaped(f, text));
        }
        Kind::Receiver => {
            let pointer = part.data() == NodeData::Pointer;
            f.write_str(if pointer { "(*" } else { "(" })?;
            f.with_role(Role::Scope, |f| write_unescaped(f, text))?;
            return f.write_str(").");
        }
        Kind::Inlined => {
            return f.with_role(Role::Name, |f| {
                f.write_str(".")?;
                write_unescaped(f, text)
            });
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
    // What the compiler adds after a name is part of it.
    f.with_role(Role::Name, |f| {
        f.write_str(before)?;
        write_text(f, text)
    })
}

#[cfg(test)]
mod tests;
