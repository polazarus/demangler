//! The names of a JNI symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let names = Names {
        own: ast.method().as_bytes(),
        outer: ast.class().as_bytes(),
        separators: b".",
        ..Names::default()
    };
    (SymbolKind::Function, names)
}
