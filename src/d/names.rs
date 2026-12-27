//! The names of a D symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! A qualified name is already a list of components, outermost first; the walk
//! takes them from the end.

use core::fmt;

use super::Ast;
use super::node::{ChildIter, Kind, NodeRef};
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
    fn of(component: NodeRef<'d>) -> Option<Self> {
        let (name, args) = plain(component)?;
        Some(match name.kind() {
            Kind::Identifier => {
                let bytes = name.text()?;
                Self {
                    bytes,
                    text: core::str::from_utf8(bytes).ok(),
                    args,
                }
            }
            Kind::Constructor => Self::fixed("this", args),
            Kind::Destructor => Self::fixed("~this", args),
            Kind::Postblit => Self::fixed("this(this)", args),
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

/// A component's name without its signature and template arguments, and whether
/// it had some of these.
fn plain(mut name: NodeRef<'_>) -> Option<(NodeRef<'_>, bool)> {
    let mut args = false;
    loop {
        match name.kind() {
            Kind::Function => {}
            Kind::Template => args = true,
            _ => return Some((name, args)),
        }
        name = name.child(0)?;
    }
}

/// A symbol's names, innermost first.
#[derive(Debug, Clone)]
pub enum Names<'d> {
    /// The program's entry point, which has no qualified name.
    Main,
    /// The components left, outermost first.
    Path(ChildIter<'d>),
    /// None is left.
    None,
}

impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        match self {
            Self::Main => {
                *self = Self::None;
                Some(Name::fixed("D main", false))
            }
            Self::Path(components) => Name::of(components.next_back()?),
            Self::None => None,
        }
    }
}

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let mut root = ast.root();
    if root.kind() == Kind::DotSuffix {
        root = root.child(0).unwrap_or(root);
    }
    let internal = root.kind() == Kind::Internal;
    let symbol = match root.kind() {
        Kind::Main => return (SymbolKind::Function, Names::Main),
        Kind::Internal => root.child(0),
        _ => Some(root),
    };
    let Some(mut components) = symbol.map(|symbol| symbol.children().iter()) else {
        return (SymbolKind::Unspecified, Names::None);
    };
    let all = Names::Path(components.clone());
    let Some(last) = components.next_back() else {
        return (SymbolKind::Unspecified, all);
    };
    let kind = match plain(last).map(|(name, _)| name.kind()) {
        Some(Kind::Vtable) => return (SymbolKind::VTable, Names::Path(components)),
        Some(Kind::ClassInfo | Kind::Interface) => {
            return (SymbolKind::TypeInfo, Names::Path(components));
        }
        Some(Kind::Initializer | Kind::ModuleInfo) => {
            return (SymbolKind::CompilerGenerated, Names::Path(components));
        }
        Some(Kind::Constructor) => SymbolKind::Constructor,
        Some(Kind::Destructor) => SymbolKind::Destructor,
        Some(Kind::Postblit) => SymbolKind::Function,
        Some(Kind::Identifier) if last.kind() == Kind::Function && is_literal(last) => {
            SymbolKind::Closure
        }
        _ if last.kind() == Kind::Function => SymbolKind::Function,
        _ if internal => SymbolKind::CompilerGenerated,
        _ => SymbolKind::Variable,
    };
    (kind, all)
}

/// True for the name that the compiler gives to a function literal.
fn is_literal(function: NodeRef<'_>) -> bool {
    const PREFIXES: [&[u8]; 3] = [b"__lambda", b"__funcliteral", b"__dgliteral"];

    let name = plain(function).and_then(|(name, _)| name.text());
    name.is_some_and(|name| {
        PREFIXES
            .iter()
            .filter_map(|prefix| name.strip_prefix(*prefix))
            .any(|number| !number.is_empty() && number.iter().all(u8::is_ascii_digit))
    })
}
