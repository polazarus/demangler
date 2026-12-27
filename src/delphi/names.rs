//! The names of a Delphi symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Kind, NodeRef};
use super::parser::ENTRY_ROUTINES;
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let parts = root.children();
    let first = |kind| parts.iter().position(|part| part.kind() == kind);
    let name = first(Kind::Name);
    let mut own = name
        .and_then(|at| parts.get(at)?.text())
        .unwrap_or_default();
    let kind = match root.kind() {
        // The unit's own entry routines have no name in the source.
        Kind::Routine if ENTRY_ROUTINES.contains(&own) => {
            own = b"";
            SymbolKind::CompilerGenerated
        }
        Kind::Routine => match own {
            b"$createclass" => SymbolKind::Constructor,
            b"$destroyclass" => SymbolKind::Destructor,
            _ => SymbolKind::Function,
        },
        // The name is a number the compiler gave it.
        Kind::LocalData => {
            own = b"";
            SymbolKind::CompilerGenerated
        }
        Kind::UnitVariable | Kind::TypedConstant => SymbolKind::Variable,
        Kind::VirtualMethodTable => SymbolKind::VTable,
        Kind::RuntimeTypeInfo => SymbolKind::TypeInfo,
        _ => SymbolKind::CompilerGenerated,
    };
    let names = Names {
        own,
        scopes: name.map(|name| (&ast.tree as _, 1..name)),
        // A namespaced unit is one name, dots included.
        outer: root.child(0).and_then(NodeRef::text).unwrap_or_default(),
        ..Names::default()
    };
    (kind, names)
}
