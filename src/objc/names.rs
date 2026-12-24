//! The names of an Objective-C symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Item, Metadata, MetadataKind};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    match ast.item() {
        Item::Metadata(metadata) => describe_metadata(metadata),
        Item::Method(method) => (
            SymbolKind::Function,
            Names {
                own: method.selector,
                near: method.category.unwrap_or_default(),
                outer: method.class,
                ..Names::default()
            },
        ),
        Item::BlockDescriptor(_) => (SymbolKind::CompilerGenerated, Names::default()),
    }
}

/// The kind and names of one runtime metadata record.
fn describe_metadata<'d>(metadata: &'d Metadata<'_>) -> (SymbolKind, Names<'d>) {
    let kind = match metadata.kind() {
        MetadataKind::Class
        | MetadataKind::Metaclass
        | MetadataKind::ClassData
        | MetadataKind::MetaclassData
        | MetadataKind::Category
        | MetadataKind::Protocol
        | MetadataKind::ExceptionType => SymbolKind::TypeInfo,
        // Numbered or unit-wide records are about nothing that has a name.
        MetadataKind::MethodName
        | MetadataKind::MethodType
        | MetadataKind::Module
        | MetadataKind::Symbols
        | MetadataKind::SelectorTable
        | MetadataKind::SelectorReferences => {
            return (SymbolKind::CompilerGenerated, Names::default());
        }
        _ => SymbolKind::CompilerGenerated,
    };
    let names = Names {
        own: metadata.member.unwrap_or_default(),
        near: metadata.category.unwrap_or_default(),
        outer: metadata.subject.unwrap_or_default(),
        ..Names::default()
    };
    (kind, names)
}
