//! The names of a Fortran symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{HelperTag, Name};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let (kind, own, outer): (_, &'d [u8], &'d [u8]) = match ast.name {
        // A procedure, a variable and a common block share one spelling.
        Name::Module { module, member } => (SymbolKind::Unspecified, member, module),
        Name::External { name } => (SymbolKind::Unspecified, name, b""),
        Name::Main => (SymbolKind::Function, b"main", b""),
        Name::TypeHelper {
            module,
            tag,
            type_name,
        } => {
            let kind = match tag {
                HelperTag::Vtab => SymbolKind::VTable,
                HelperTag::DefInit | HelperTag::Copy | HelperTag::Final => {
                    SymbolKind::CompilerGenerated
                }
            };
            (kind, type_name, module)
        }
    };
    let names = Names {
        own,
        outer,
        ..Names::default()
    };
    (kind, names)
}
