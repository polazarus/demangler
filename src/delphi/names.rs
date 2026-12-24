//! The names of a Delphi symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::Kind;
use super::parser::ENTRY_ROUTINES;
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let name = &ast.name;
    let mut own: &'d [u8] = name.member.unwrap_or_default();
    let kind = match name.kind {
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
        Kind::UnitVariable => SymbolKind::Variable,
        Kind::VirtualMethodTable => SymbolKind::VTable,
        Kind::RuntimeTypeInfo => SymbolKind::TypeInfo,
        Kind::TypeInit | Kind::UnitInit | Kind::UnitFinalize => SymbolKind::CompilerGenerated,
    };
    let names = Names {
        own,
        scopes: &name.scopes,
        // A namespaced unit is one name, dots included.
        outer: name.unit,
        ..Names::default()
    };
    (kind, names)
}
