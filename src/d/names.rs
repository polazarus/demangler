//! The names of a D symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! A qualified name is already a list of components, outermost first; the walk
//! takes them from the end.

use core::fmt;

use super::Ast;
use super::node::{Component, NameExpr, Root, Symbol};
use crate::SymbolKind;
use crate::parse::{Escape, write_escaped};

/// One D name.
#[derive(Debug, Clone, Copy)]
pub struct Name<'d> {
    bytes: &'d [u8],
    /// The name when it is valid UTF-8.
    text: Option<&'d str>,
    args: bool,
}

impl<'d> Name<'d> {
    const fn fixed(text: &'static str, args: bool) -> Self {
        Self {
            bytes: text.as_bytes(),
            text: Some(text),
            args,
        }
    }

    /// The name of one component; `None` for a compiler special, which names
    /// its parent instead.
    fn of(component: &'d Component<'_>) -> Option<Self> {
        let (name, args) = plain(&component.name);
        Some(match name {
            NameExpr::Plain(bytes) => Self {
                bytes,
                text: core::str::from_utf8(bytes).ok(),
                args,
            },
            NameExpr::This => Self::fixed("this", args),
            NameExpr::Destructor => Self::fixed("~this", args),
            NameExpr::Postblit => Self::fixed("this(this)", args),
            _ => return None,
        })
    }

    pub(crate) const fn as_str(&self) -> Option<&'d str> {
        self.text
    }

    pub(crate) const fn has_args(&self) -> bool {
        self.args
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write_escaped(f, self.bytes, Escape::Identifier)
    }
}

/// A name without its template arguments, and whether it had some.
fn plain<'d, 'a>(mut name: &'d NameExpr<'a>) -> (&'d NameExpr<'a>, bool) {
    let mut args = false;
    while let NameExpr::Template { name: inner, .. } = name {
        args = true;
        name = inner;
    }
    (name, args)
}

/// A symbol's names, innermost first.
#[derive(Debug, Clone)]
pub enum Names<'d> {
    /// The program's entry point, which has no qualified name.
    Main,
    /// The components left, outermost first.
    Path(&'d [Component<'d>]),
}

impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        match self {
            Self::Main => {
                *self = Self::Path(&[]);
                Some(Name::fixed("D main", false))
            }
            Self::Path(components) => {
                let (last, rest) = components.split_last()?;
                *components = rest;
                Name::of(last)
            }
        }
    }
}

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let (symbol, internal): (&'d Symbol<'d>, bool) = match &ast.root {
        Root::Main => return (SymbolKind::Function, Names::Main),
        Root::Symbol(symbol) => (symbol, false),
        Root::Internal(symbol) => (symbol, true),
    };
    let components = symbol.components.as_slice();
    let Some((last, parents)) = components.split_last() else {
        return (SymbolKind::Unspecified, Names::Path(components));
    };
    let kind = match plain(&last.name).0 {
        NameExpr::Vtable => return (SymbolKind::VTable, Names::Path(parents)),
        NameExpr::ClassInfo | NameExpr::Interface => {
            return (SymbolKind::TypeInfo, Names::Path(parents));
        }
        NameExpr::Initializer | NameExpr::ModuleInfo => {
            return (SymbolKind::CompilerGenerated, Names::Path(parents));
        }
        NameExpr::This => SymbolKind::Constructor,
        NameExpr::Destructor => SymbolKind::Destructor,
        NameExpr::Postblit => SymbolKind::Function,
        _ if last.function.is_some() => SymbolKind::Function,
        _ if internal => SymbolKind::CompilerGenerated,
        _ => SymbolKind::Variable,
    };
    (kind, Names::Path(components))
}
