//! The names of a JNI symbol, for [`SymbolInfo`](crate::SymbolInfo).

use core::fmt;

use super::Ast;
use super::node::{NodeRef, decoded};
use crate::SymbolKind;
use crate::parse::{Escape, write_escaped};
use crate::symbol::flat::{Escapes, Names};

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root = ast.root();
    let text = |index| root.child(index).and_then(NodeRef::text);
    let names = Names {
        own: text(1).unwrap_or_default(),
        outer: text(0).unwrap_or_default(),
        separators: b"_",
        escapes: Some(Escapes {
            marker: b'_',
            write: write_name,
        }),
        ..Names::default()
    };
    (SymbolKind::Function, names)
}

/// Write a decoded name, with control characters escaped as in every other name.
fn write_name(f: &mut fmt::Formatter<'_>, name: &[u8]) -> fmt::Result {
    decoded(name, '.').try_for_each(|character| {
        let mut bytes = [0; 4];
        let character = character.encode_utf8(&mut bytes).as_bytes();
        write_escaped(f, character, Escape::Identifier)
    })
}
