//! The names of an Ada symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{NodeData, Suffix};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let kind = match ast.tree.root.data {
        // GNAT gives a subprogram, an object and a task the same spelling.
        NodeData::None => SymbolKind::Unspecified,
        NodeData::Suffix(Suffix::ProtectedOp | Suffix::EntryBody | Suffix::TaskBody) => {
            SymbolKind::Function
        }
        NodeData::Suffix(Suffix::EntryBarrier | Suffix::ElabBody | Suffix::ElabSpec) => {
            SymbolKind::CompilerGenerated
        }
    };
    let names = Names {
        scopes: Some((&ast.tree, 0..ast.tree.parts().len())),
        ..Names::default()
    };
    (kind, names)
}
