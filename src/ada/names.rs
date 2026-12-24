//! The names of an Ada symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::Suffix;
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let kind = match ast.name.suffix {
        // GNAT gives a subprogram, an object and a task the same spelling.
        None => SymbolKind::Unspecified,
        Some(Suffix::ProtectedOp | Suffix::EntryBody | Suffix::TaskBody) => SymbolKind::Function,
        Some(Suffix::EntryBarrier | Suffix::ElabBody | Suffix::ElabSpec) => {
            SymbolKind::CompilerGenerated
        }
    };
    let names = Names {
        scopes: &ast.name.segments,
        ..Names::default()
    };
    (kind, names)
}
