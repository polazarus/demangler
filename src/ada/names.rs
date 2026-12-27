//! The names of an Ada symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Kind, NodeData, Suffix};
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
        NodeData::Suffix(_) => SymbolKind::CompilerGenerated,
    };
    let parts = ast.tree.parts();
    let names = parts
        .iter()
        .take_while(|part| matches!(part.kind, Kind::Identifier | Kind::Operator))
        .count();
    let names = Names {
        scopes: Some((&ast.tree, 0..names)),
        ..Names::default()
    };
    (kind, names)
}
