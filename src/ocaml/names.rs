//! The names of an OCaml symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::Form;
use super::printer::write_name;
use crate::SymbolKind;
use crate::symbol::flat::{Escapes, Names};

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let (kind, own, outer): (_, &'d [u8], &'d [u8]) = match ast.form {
        // The record, markers and static data of a unit are about the unit.
        Form::Module { path } | Form::Section { path, .. } | Form::Label { path, .. } => {
            (SymbolKind::CompilerGenerated, b"", path)
        }
        Form::Marker { unit, .. } => (SymbolKind::CompilerGenerated, b"", unit),
        // `fun` is a keyword, so only the compiler names a value so.
        Form::Member {
            path,
            member: member @ b"fun",
        } => (SymbolKind::Closure, member, path),
        // The name does not tell a function from another value.
        Form::Member { path, member } => (SymbolKind::Unspecified, member, path),
        Form::Helper { symbol } => (SymbolKind::Unspecified, symbol, b""),
    };
    let names = Names {
        own,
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
