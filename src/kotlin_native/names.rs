//! The names of a Kotlin/Native symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Function, Symbol, Type};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The compiler's initializer of a file's or an object's globals. A file name
/// may follow it.
const INIT_GLOBAL: &[u8] = b"$init_global";

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let (kind, path): (_, &'d [u8]) = match ast.symbol() {
        Symbol::Function(function) => return describe_function(function),
        Symbol::Type(Type::Class {
            name, arguments, ..
        }) => {
            let names = Names {
                args: !arguments.is_empty(),
                ..path_names(b"", name)
            };
            return (SymbolKind::Type, names);
        }
        Symbol::Type(_) => return (SymbolKind::Type, Names::default()),
        Symbol::Class(path) => (SymbolKind::TypeInfo, path),
        Symbol::TypeAlias(path) => (SymbolKind::Type, path),
        Symbol::Property(path) | Symbol::Field(path) | Symbol::Variable(path) => {
            (SymbolKind::Variable, path)
        }
        Symbol::Object(path) | Symbol::Package(path) | Symbol::Namespace(path) => {
            (SymbolKind::Unspecified, path)
        }
    };
    (kind, path_names(b"", path))
}

/// The kind and names of a `kfun:` symbol.
fn describe_function<'d>(function: &'d Function<'_>) -> (SymbolKind, Names<'d>) {
    let path: &'d [u8] = function.path;
    if function.name.starts_with(INIT_GLOBAL) {
        return (SymbolKind::CompilerGenerated, path_names(b"", path));
    }
    // With a file name, `$init_global$_Strings.kt` splits at its dot.
    let last = path.iter().rposition(|byte| *byte == b'.');
    if let Some(at) = last
        && path[at + 1..].starts_with(INIT_GLOBAL)
    {
        return (SymbolKind::CompilerGenerated, path_names(b"", &path[..at]));
    }
    // A bridge forwards to the function whose name follows the marker.
    let bridged = function
        .name
        .strip_prefix(b"$<bridge-")
        .and_then(|rest| Some(&rest[rest.iter().position(|byte| *byte == b'>')? + 1..]));
    let name = bridged.unwrap_or(function.name);
    let (kind, name) = match property(name) {
        Some(property) => (SymbolKind::Accessor, property),
        None if matches!(name, b"<init>" | b"<constructor>") => (SymbolKind::Constructor, name),
        None if is_lambda(name) => (SymbolKind::Closure, name),
        None => (SymbolKind::Function, name),
    };
    let kind = if bridged.is_some() {
        SymbolKind::Thunk
    } else {
        kind
    };
    (kind, path_names(name, path))
}

/// The property of an accessor's name, `<get-value>` or `<set-value>`.
fn property(name: &[u8]) -> Option<&[u8]> {
    name.strip_prefix(b"<get-")
        .or_else(|| name.strip_prefix(b"<set-"))?
        .strip_suffix(b">")
}

/// True for a lambda's body, `main$lambda$0`.
fn is_lambda(name: &[u8]) -> bool {
    let digits = name.iter().rev().take_while(|b| b.is_ascii_digit()).count();
    digits > 0 && name[..name.len() - digits].ends_with(b"$lambda$")
}

/// A name within a dotted path, whose last separator may be `#`.
fn path_names<'d>(own: &'d [u8], path: &'d [u8]) -> Names<'d> {
    Names {
        own,
        outer: path,
        separators: b".#",
        ..Names::default()
    }
}
