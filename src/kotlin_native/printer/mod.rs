//! Canonical printer for Kotlin/Native symbols.
//!
//! Kotlin/Native has no standard demangled spelling; stack traces show the raw
//! `kfun:` names. This printer defines the crate's stable, Kotlin-like
//! spelling. It writes straight into the formatter and allocates nothing.

use crate::role::{Role, Sink};
use core::fmt;

use super::node::{Children, Kind, NodeData, NodeRef};
use crate::parse::{Escape, write_escaped};

/// Write the parsed symbol `root`.
pub fn print<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    match root.kind() {
        Kind::Function => print_function(root, out),
        Kind::TypeSymbol => print_list(root.children(), "", out),
        _ => print_path(root, Role::Name, out),
    }
}

/// Write the text of `node`.
fn print_text<W: fmt::Write + ?Sized>(node: NodeRef<'_>, out: &mut W) -> fmt::Result {
    write_escaped(out, node.text().unwrap_or_default(), Escape::Identifier)
}

/// Write a qualified path, decoding the `#` member separator to `.`. Its last name has
/// the role `last`.
fn print_path<W: Sink + ?Sized>(node: NodeRef<'_>, last: Role, out: &mut W) -> fmt::Result {
    let path = node.text().unwrap_or_default();
    let count = path.split(|byte| *byte == b'#').count();
    for (index, part) in path.split(|byte| *byte == b'#').enumerate() {
        if index > 0 {
            out.write_char('.')?;
        }
        let (scope, name) = match part.iter().rposition(|byte| *byte == b'.') {
            Some(dot) if last != Role::Scope => part.split_at(dot + 1),
            _ => (&[][..], part),
        };
        let role = if index + 1 == count {
            last
        } else {
            Role::Scope
        };
        out.with_role(Role::Scope, |out| {
            write_escaped(out, scope, Escape::Identifier)
        })?;
        out.with_role(role, |out| write_escaped(out, name, Escape::Identifier))?;
    }
    Ok(())
}

/// Write a parsed function.
fn print_function<W: Sink + ?Sized>(root: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let name_only = out.omits_signature();
    if let NodeData::Function(modifiers) = root.data()
        && !name_only
    {
        if modifiers.is_static {
            out.write_role(Role::Qualifier, "static ")?;
        }
        if modifiers.is_suspend {
            out.write_role(Role::Qualifier, "suspend ")?;
        }
    }
    for part in root.children() {
        if name_only && !matches!(part.kind(), Kind::Path | Kind::Name | Kind::Companion) {
            continue;
        }
        let children = part.children();
        match part.kind() {
            Kind::Path => print_path(part, Role::Scope, out)?,
            Kind::Name => {
                out.write_char('.')?;
                out.with_role(Role::Name, |out| print_text(part, out))?;
            }
            Kind::Companion => {
                out.write_str(" companion@")?;
                print_text(part, out)?;
            }
            Kind::ContextParameters => {
                out.write_str(" context(")?;
                print_list(children, ", ", out)?;
                out.write_char(')')?;
            }
            Kind::Receiver => {
                out.write_char('@')?;
                print_list(children, "", out)?;
            }
            Kind::Parameters => {
                out.write_char('(')?;
                print_list(children, ", ", out)?;
                out.write_char(')')?;
            }
            Kind::TypeParameters => {
                out.write_char('<')?;
                print_list(children, ", ", out)?;
                out.write_char('>')?;
            }
            Kind::Result => {
                out.write_str(": ")?;
                print_list(children, "", out)?;
            }
            // The suffix is compiler data, so it is printed as written.
            _ => {
                out.write_str(" %")?;
                write_escaped(out, part.text().unwrap_or_default(), Escape::Verbatim)?;
            }
        }
    }
    Ok(())
}

/// Write `nodes` with `separator` between them.
fn print_list<W: Sink + ?Sized>(nodes: Children<'_>, separator: &str, out: &mut W) -> fmt::Result {
    for (index, node) in nodes.iter().enumerate() {
        if index > 0 {
            out.write_str(separator)?;
        }
        print_node(node, out)?;
    }
    Ok(())
}

/// Write one type, type argument or type parameter.
fn print_node<W: Sink + ?Sized>(node: NodeRef<'_>, out: &mut W) -> fmt::Result {
    let children = node.children();
    match (node.kind(), node.data()) {
        (Kind::TypeParameter, NodeData::Index(index)) => {
            write!(out, "T{index}")?;
            if !children.is_empty() {
                out.write_str(": ")?;
            }
            print_list(children, " & ", out)
        }
        (
            Kind::TypeParameterType,
            NodeData::Reference {
                container,
                index,
                nullable,
            },
        ) => {
            write!(out, "T{container}:{index}")?;
            out.write_str(if nullable { "?" } else { "" })
        }
        (Kind::Projection, NodeData::Variance(variance)) => {
            out.write_str(variance.as_str())?;
            out.write_char(' ')?;
            print_list(children, "", out)
        }
        (Kind::Star, _) => out.write_char('*'),
        (Kind::Dynamic, _) => out.write_str("dynamic"),
        (Kind::Error, _) => out.write_str("<ERROR CLASS>"),
        (Kind::Flexible, _) => print_list(children, "..", out),
        (Kind::Vararg, _) => {
            out.write_role(Role::Qualifier, "vararg ")?;
            print_list(children, "", out)
        }
        (_, data) => {
            out.with_role(Role::Scope, |out| print_text(node, out))?;
            if !children.is_empty() {
                out.write_char('<')?;
                print_list(children, ", ", out)?;
                out.write_char('>')?;
            }
            out.write_str(if data == NodeData::Nullable { "?" } else { "" })
        }
    }
}

#[cfg(test)]
mod tests;
