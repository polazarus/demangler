//! The names of a Kotlin/Native symbol, for [`SymbolInfo`](crate::SymbolInfo).

use super::Ast;
use super::node::{Kind, NodeRef};
use crate::SymbolKind;
use crate::symbol::flat::Names;

/// The compiler's initializer of a file's or an object's globals. A file name
/// may follow it.
const INIT_GLOBAL: &[u8] = b"$init_global";

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let kind = match root.kind() {
        Kind::Function => {
            let text = |index| root.child(index).and_then(NodeRef::text);
            return describe_function(text(0).unwrap_or_default(), text(1).unwrap_or_default());
        }
        Kind::TypeSymbol => {
            // Only a class has a name.
            let class = root.child(0).filter(|ty| ty.kind() == Kind::ClassType);
            let names = class.map_or_else(Names::default, |class| Names {
                args: !class.is_leaf(),
                ..path_names(b"", class.text().unwrap_or_default())
            });
            return (SymbolKind::Type, names);
        }
        Kind::Class => SymbolKind::TypeInfo,
        Kind::TypeAlias => SymbolKind::Type,
        Kind::Property | Kind::Field | Kind::Variable => SymbolKind::Variable,
        _ => SymbolKind::Unspecified,
    };
    (kind, path_names(b"", root.text().unwrap_or_default()))
}

/// The kind and names of the `kfun:` symbol `name` in `path`.
fn describe_function<'d>(path: &'d [u8], name: &'d [u8]) -> (SymbolKind, Names<'d>) {
    if name.starts_with(INIT_GLOBAL) {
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
    let bridged = name
        .strip_prefix(b"$<bridge-")
        .and_then(|rest| Some(&rest[rest.iter().position(|byte| *byte == b'>')? + 1..]));
    let name = bridged.unwrap_or(name);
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
