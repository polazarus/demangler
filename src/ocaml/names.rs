//! The names of an OCaml symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Kind, NodeRef};
use super::printer::write_name;
use crate::SymbolKind;
use crate::symbol::flat::{Escapes, Names};

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let text = |index| root.child(index).and_then(NodeRef::text);
    let unit = text(0).unwrap_or_default();
    let (kind, own, outer) = match root.kind() {
        // The name does not tell a function from another value.
        Kind::Helper => (SymbolKind::Unspecified, root.text(), &b""[..]),
        // `fun` is a keyword, so only the compiler names a value so.
        Kind::Value if text(1) == Some(b"fun") => (SymbolKind::Closure, text(1), unit),
        Kind::Value => (SymbolKind::Unspecified, text(1), unit),
        // The record, markers and static data of a unit are about the unit.
        _ => (
            SymbolKind::CompilerGenerated,
            None,
            root.text().unwrap_or(unit),
        ),
    };
    let names = Names {
        own: own.unwrap_or_default(),
        outer,
        separators: b".",
        escapes: Some(Escapes {
            marker: b'$',
            write: |f, bytes| write_name(f, bytes),
        }),
        ..Names::default()
    };
    (kind, names)
}
