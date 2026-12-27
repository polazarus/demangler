//! The names of a Rust symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! The walk goes from the innermost name outwards, the direction v0 paths nest
//! in. It spells names as the printer's compact form (`{:#}`) does.

use core::fmt;

use super::arena::Children;
use super::node::{ImplKind, Kind, Namespace, NodeData, NodeRef};
use super::{Ast, printer};
use crate::SymbolKind;
use crate::parse::{Escape, write_escaped};

/// One Rust name.
#[derive(Debug, Clone, Copy)]
pub struct Name<'d> {
    text: Text<'d>,
    args: bool,
}

/// How a name is spelled.
#[derive(Debug, Clone, Copy)]
enum Text<'d> {
    /// An identifier, with its text when it is valid UTF-8.
    Ident(&'d [u8], Option<&'d str>),
    /// A closure, shim or other compiler-made item: `{closure:name#0}`.
    Special(Namespace, &'d [u8], u64),
    /// A `Self` type that is not a path, such as `[u8]`.
    Type(NodeRef<'d>),
}

impl<'d> Name<'d> {
    fn ident(bytes: &'d [u8], args: bool) -> Self {
        Self {
            text: Text::Ident(bytes, core::str::from_utf8(bytes).ok()),
            args,
        }
    }

    pub(crate) const fn as_str(&self) -> Option<&'d str> {
        match self.text {
            Text::Ident(_, text) => text,
            _ => None,
        }
    }

    pub(crate) const fn has_args(&self) -> bool {
        self.args
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.text {
            Text::Ident(bytes, _) => write_escaped(f, bytes, Escape::Identifier),
            Text::Special(namespace, name, index) => {
                match namespace {
                    Namespace::Closure => f.write_str("{closure")?,
                    Namespace::Shim => f.write_str("{shim")?,
                    Namespace::Other(_) | Namespace::Internal => {
                        write!(f, "{{{}", namespace.tag())?;
                    }
                }
                if !name.is_empty() {
                    f.write_str(":")?;
                    write_escaped(f, name, Escape::Identifier)?;
                }
                write!(f, "#{index}}}")
            }
            Text::Type(node) => printer::print_type(node, f),
        }
    }
}

/// A symbol's names, innermost first.
#[derive(Debug, Clone)]
pub enum Names<'d> {
    /// A v0 path to continue from; `None` past the crate.
    Path(Option<NodeRef<'d>>),
    /// The legacy path elements left, outermost first.
    Legacy(Children<'d>),
}

impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        let path = match self {
            Self::Legacy(elements) => {
                let (last, rest) = elements.split_last()?;
                *elements = rest;
                return Some(Name::ident(last.text().unwrap_or_default(), false));
            }
            Self::Path(path) => path,
        };
        let mut args = false;
        loop {
            let node = path.take()?;
            match node.kind() {
                Kind::CrateRoot => {
                    return Some(Name::ident(node.text().unwrap_or_default(), args));
                }
                Kind::Nested => {
                    *path = node.children().first();
                    let ident = node.children().get(1)?;
                    let name = ident.text().unwrap_or_default();
                    match node.namespace()? {
                        // A nameless item has no text of its own.
                        Namespace::Internal if name.is_empty() => {}
                        Namespace::Internal => return Some(Name::ident(name, args)),
                        namespace => {
                            let index = ident.disambiguator().unwrap_or(0);
                            return Some(Name {
                                text: Text::Special(namespace, name, index),
                                args,
                            });
                        }
                    }
                }
                Kind::GenericArgs => {
                    args = true;
                    *path = node.children().first();
                }
                Kind::Impl => *path = self_type(node),
                Kind::InstantiatingCrate => return None,
                _ => {
                    return Some(Name {
                        text: Text::Type(node),
                        args,
                    });
                }
            }
        }
    }
}

/// The `Self` type of an impl.
fn self_type(node: NodeRef<'_>) -> Option<NodeRef<'_>> {
    match node.data() {
        NodeData::Impl(ImplKind::TraitDef) => node.children().first(),
        _ => node.children().get(1),
    }
}

/// The node that gives the symbol its name: the last part of its path.
pub fn own(root: NodeRef<'_>) -> Option<NodeRef<'_>> {
    if root.kind() == Kind::LegacyPath {
        let mut elements = root.children().iter();
        return elements.rfind(|element| !matches!(element.data(), NodeData::Hash(true)));
    }
    let mut item = root;
    while item.kind() == Kind::GenericArgs {
        item = item.children().first()?;
    }
    Some(item)
}

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let root: NodeRef<'d> = ast.root();
    if root.kind() == Kind::LegacyPath {
        let mut elements = root.children();
        if let Some((last, rest)) = elements.split_last()
            && matches!(last.data(), NodeData::Hash(true))
        {
            elements = rest;
        }
        let kind = match elements.last().and_then(NodeRef::text) {
            Some(b"{{closure}}") => SymbolKind::Closure,
            _ => SymbolKind::Unspecified,
        };
        return (kind, Names::Legacy(elements));
    }
    let mut item = root;
    while item.kind() == Kind::GenericArgs
        && let Some(base) = item.children().first()
    {
        item = base;
    }
    let kind = match item.namespace() {
        Some(Namespace::Closure) => SymbolKind::Closure,
        Some(Namespace::Shim) => SymbolKind::Thunk,
        _ => SymbolKind::Unspecified,
    };
    (kind, Names::Path(Some(root)))
}
