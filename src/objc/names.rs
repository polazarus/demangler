//! The names of an Objective-C symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Kind, MetadataKind, NodeData};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let kind = match root.data() {
        NodeData::Metadata(kind) => match describe_metadata(kind) {
            Some(kind) => kind,
            None => return (SymbolKind::CompilerGenerated, Names::default()),
        },
        NodeData::Method(_) => SymbolKind::Function,
        NodeData::None => return (SymbolKind::CompilerGenerated, Names::default()),
    };
    let mut names = Names::default();
    for part in root.children() {
        let slot = match part.kind() {
            Kind::Member | Kind::Selector => &mut names.own,
            Kind::Category => &mut names.near,
            _ => &mut names.outer,
        };
        *slot = part.text().unwrap_or_default();
    }
    (kind, names)
}

/// The kind of one runtime metadata record, unless it is about nothing that has
/// a name.
const fn describe_metadata(kind: MetadataKind) -> Option<SymbolKind> {
    match kind {
        MetadataKind::Class
        | MetadataKind::Metaclass
        | MetadataKind::ClassData
        | MetadataKind::MetaclassData
        | MetadataKind::Category
        | MetadataKind::Protocol
        | MetadataKind::ExceptionType => Some(SymbolKind::TypeInfo),
        // Numbered or unit-wide records are about nothing that has a name.
        MetadataKind::MethodName
        | MetadataKind::MethodType
        | MetadataKind::Module
        | MetadataKind::Symbols
        | MetadataKind::SelectorTable
        | MetadataKind::SelectorReferences => None,
        _ => Some(SymbolKind::CompilerGenerated),
    }
}
