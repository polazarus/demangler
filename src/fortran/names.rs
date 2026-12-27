//! The names of a Fortran symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{HelperTag, Kind, NodeData, NodeRef};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let text = |index| root.child(index).and_then(NodeRef::text);
    let kind = match (root.kind(), root.data()) {
        (Kind::Main, _) => SymbolKind::Function,
        (_, NodeData::Helper(HelperTag::Vtab)) => SymbolKind::VTable,
        (_, NodeData::Helper(_)) => SymbolKind::CompilerGenerated,
        // A procedure, a variable and a common block share one spelling.
        _ => SymbolKind::Unspecified,
    };
    let own = if root.kind() == Kind::Main {
        Some(&b"main"[..])
    } else {
        root.text().or_else(|| root.children().last()?.text())
    };
    let names = Names {
        own: own.unwrap_or_default(),
        // The intrinsic module that declares the type.
        near: if root.child_count() > 2 {
            text(1).unwrap_or_default()
        } else {
            b""
        },
        outer: text(0).unwrap_or_default(),
        ..Names::default()
    };
    (kind, names)
}
