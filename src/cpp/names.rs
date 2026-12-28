//! The names of a C++ symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! The walk goes from the innermost name outwards, the direction the qualified
//! name nodes nest in. It spells names as the dialect's printer does.

use alloc::vec::Vec;
use core::fmt;

use super::node::{Kind, NodeRef};
use super::{Ast, Dialect};
use crate::SymbolKind;
use crate::role::Role;

/// One C++ name.
#[derive(Debug, Clone, Copy)]
pub struct Name<'d> {
    text: Text<'d>,
    args: bool,
}

/// How a name is spelled.
#[derive(Debug, Clone, Copy)]
enum Text<'d> {
    /// One piece of text.
    Plain(&'d str),
    /// The destructor of the named class.
    Destructor(&'d str),
    /// An Itanium closure type, with its number after the first.
    Lambda(Option<usize>),
    /// An Itanium unnamed type.
    Unnamed(Option<usize>),
    /// A Microsoft unnamed type.
    Bracketed(&'d str),
    /// A structured binding: a node whose children are the bound names.
    Binding(NodeRef<'d>),
}

impl<'d> Name<'d> {
    pub(crate) const fn as_str(&self) -> Option<&'d str> {
        match self.text {
            Text::Plain(text) => Some(text),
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
            Text::Plain(text) => f.write_str(text),
            Text::Destructor(class) => write!(f, "~{class}"),
            Text::Lambda(None) => f.write_str("'lambda'"),
            Text::Lambda(Some(index)) => write!(f, "'lambda{index}'"),
            Text::Unnamed(None) => f.write_str("'unnamed'"),
            Text::Unnamed(Some(index)) => write!(f, "'unnamed{index}'"),
            Text::Bracketed(text) => write!(f, "<{text}>"),
            Text::Binding(node) => {
                f.write_str("[")?;
                for (index, bound) in node.children().iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    f.write_str(bound.text().unwrap_or_default())?;
                }
                f.write_str("]")
            }
        }
    }
}

/// A place the walk still has to visit.
#[derive(Debug, Clone, Copy)]
enum Place<'d> {
    Node(NodeRef<'d>),
    /// The scope part of a well-known substitution's text.
    Scope(&'d str),
}

/// A symbol's names, innermost first.
#[derive(Debug, Clone)]
pub struct Names<'d> {
    dialect: Dialect,
    current: Option<Place<'d>>,
    /// The scope to visit after `current`. Names nest to the left, so one place
    /// is enough for all but a local name inside another.
    outer: Option<Place<'d>>,
    /// The scopes after `outer`, outermost first.
    rest: Vec<Place<'d>>,
    /// True once a constructor or destructor was seen: a well-known
    /// substitution before it names the class template it abbreviates.
    in_class: bool,
}

impl<'d> Names<'d> {
    const fn new(dialect: Dialect, node: Option<NodeRef<'d>>) -> Self {
        Self {
            dialect,
            current: match node {
                Some(node) => Some(Place::Node(node)),
                None => None,
            },
            outer: None,
            rest: Vec::new(),
            in_class: false,
        }
    }

    /// Visit `place` once everything before it is done.
    fn defer(&mut self, place: Place<'d>) {
        if let Some(outer) = self.outer.replace(place) {
            self.rest.push(outer);
        }
    }

    /// The next place to visit.
    fn take(&mut self) -> Option<Place<'d>> {
        self.current.take().or_else(|| {
            let place = self.outer.take();
            self.outer = self.rest.pop();
            place
        })
    }

    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        let mut args = false;
        loop {
            let node = match self.take()? {
                Place::Scope(text) => return Some(self.scoped(text, args)),
                Place::Node(node) => node,
            };
            let first = node.children().first();
            let text = node.text().unwrap_or_default();
            let text = match node.kind() {
                Kind::NestedName | Kind::LocalName => {
                    // `[scope, name]`, or one of the two alone.
                    let mut children = node.children().iter();
                    self.current = children.next_back().map(Place::Node);
                    for child in children {
                        self.defer(Place::Node(child));
                    }
                    continue;
                }
                Kind::Name => {
                    args = true;
                    self.current = first.map(Place::Node);
                    continue;
                }
                Kind::Encoding
                | Kind::Function
                | Kind::MemberFunction
                | Kind::Data
                | Kind::Variable
                | Kind::UnqualifiedName
                | Kind::AbiTag
                | Kind::FriendName
                | Kind::VendorType => {
                    self.current = first.map(Place::Node);
                    continue;
                }
                // Decorates the next component; not a name by itself.
                Kind::VendorQualifier => continue,
                Kind::Substitution => return Some(self.substitution(text, args)),
                Kind::CtorDtorName => {
                    self.in_class = true;
                    let class = self.class_name();
                    if text.starts_with('D') {
                        Text::Destructor(class)
                    } else {
                        Text::Plain(class)
                    }
                }
                Kind::Lambda if text == "block-literal" => Text::Plain("'block-literal'"),
                // The text counts from one, and the first closure has no number.
                Kind::Lambda => Text::Lambda(
                    text.parse()
                        .ok()
                        .and_then(|index: usize| index.checked_sub(2)),
                ),
                Kind::UnnamedType if self.dialect == Dialect::Msvc => Text::Bracketed(text),
                Kind::UnnamedType => Text::Unnamed(
                    text.parse()
                        .ok()
                        .and_then(|index: usize| index.checked_sub(2)),
                ),
                Kind::StructuredBinding => Text::Binding(node),
                Kind::Decltype => Text::Plain("decltype(...)"),
                Kind::Identifier
                    if self.dialect == Dialect::Itanium && text.starts_with("_GLOBAL__N") =>
                {
                    Text::Plain("(anonymous namespace)")
                }
                // Identifiers, operators and template parameters carry their
                // spelling; nothing else names a scope.
                _ if text.is_empty() => Text::Plain("?"),
                _ => Text::Plain(text),
            };
            return Some(Name { text, args });
        }
    }

    /// The class a constructor or destructor belongs to: the nearest scope
    /// that is one identifier.
    fn class_name(&self) -> &'d str {
        let mut scope = self.clone();
        while let Some(name) = scope.next() {
            if let Some(text) = name.as_str() {
                return text;
            }
        }
        "?"
    }

    /// The name of a well-known substitution such as `std::string`.
    fn substitution(&mut self, text: &'d str, args: bool) -> Name<'d> {
        let (short, class) = match text {
            "std::string" => (text, "std::basic_string"),
            "std::ostream" => (text, "std::basic_ostream"),
            // The tree stores these two spelled out.
            "std::basic_istream<char, std::char_traits<char> >" => {
                ("std::istream", "std::basic_istream")
            }
            "std::basic_iostream<char, std::char_traits<char> >" => {
                ("std::iostream", "std::basic_iostream")
            }
            _ => (text, text),
        };
        if self.in_class && short != class {
            self.scoped(class, true)
        } else {
            self.scoped(short, args)
        }
    }

    /// The last name of `text`, leaving the names before it to visit next.
    fn scoped(&mut self, text: &'d str, args: bool) -> Name<'d> {
        let name = match text.rsplit_once("::") {
            Some((scope, name)) => {
                self.current = Some(Place::Scope(scope));
                name
            }
            None => text,
        };
        Name {
            text: Text::Plain(name),
            args,
        }
    }
}

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let dialect = ast.dialect();
    let mut shape: NodeRef<'d> = ast.root();
    // Decorations around the symbol say nothing about what it is.
    while matches!(
        shape.kind(),
        Kind::Encoding | Kind::DotSuffix | Kind::AllocToken
    ) && let Some(child) = shape.children().first()
    {
        shape = child;
    }
    let subject = shape.children().first();
    let (kind, node) = match shape.kind() {
        Kind::Function | Kind::MemberFunction => (
            subject.map_or(SymbolKind::Function, |name| {
                function_kind(name).unwrap_or_else(|| {
                    if is_closure(dialect, name) {
                        SymbolKind::Closure
                    } else {
                        SymbolKind::Function
                    }
                })
            }),
            subject,
        ),
        Kind::Data | Kind::Variable => (
            subject.map_or(SymbolKind::Variable, |name| {
                function_kind(name).unwrap_or(SymbolKind::Variable)
            }),
            subject,
        ),
        Kind::VTable | Kind::Vtt | Kind::CtorVtable | Kind::Vftable | Kind::Vbtable => {
            (SymbolKind::VTable, subject.and_then(named))
        }
        Kind::TypeInfo | Kind::TypeInfoName | Kind::Rtti => {
            (SymbolKind::TypeInfo, subject.and_then(named))
        }
        Kind::GuardVariable => (SymbolKind::GuardVariable, subject.and_then(named)),
        Kind::Thunk | Kind::VCallThunk => (SymbolKind::Thunk, subject.and_then(named)),
        Kind::StringLiteral => (SymbolKind::StringLiteral, None),
        Kind::Md5Name => (SymbolKind::Unspecified, None),
        _ => (SymbolKind::CompilerGenerated, subject.and_then(named)),
    };
    (kind, Names::new(dialect, node))
}

/// The node that gives a symbol its name: the innermost part of it.
pub fn own<'d>(ast: &'d Ast<'_>) -> Option<NodeRef<'d>> {
    let Some(Place::Node(mut node)) = describe(ast).1.current else {
        return None;
    };
    loop {
        node = match node.kind() {
            Kind::NestedName | Kind::LocalName => node.children().last()?,
            Kind::Encoding
            | Kind::Function
            | Kind::MemberFunction
            | Kind::Data
            | Kind::Variable
            | Kind::Name
            | Kind::UnqualifiedName
            | Kind::AbiTag
            | Kind::FriendName
            | Kind::VendorType => node.children().first()?,
            _ => return Some(node),
        };
    }
}

/// The function that the symbol is, under its suffix.
pub fn function(root: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut node = root;
    while matches!(node.kind(), Kind::Encoding | Kind::DotSuffix) {
        node = node.children().first()?;
    }
    matches!(node.kind(), Kind::Function | Kind::MemberFunction).then_some(node)
}

/// The role of what the printers write for `node` itself. `own` names the symbol.
pub fn role(node: NodeRef<'_>, own: Option<NodeRef<'_>>) -> Role {
    if own == Some(node) {
        return Role::Name;
    }
    match node.kind() {
        Kind::Identifier
        | Kind::CtorDtorName
        | Kind::OperatorName
        | Kind::Lambda
        | Kind::UnnamedType
        | Kind::StructuredBinding => Role::Scope,
        Kind::Substitution if node.text() == Some("std") => Role::Scope,
        Kind::Substitution | Kind::BuiltinType => Role::Type,
        Kind::PointerType
        | Kind::ReferenceType
        | Kind::RvalueReferenceType
        | Kind::QualifiedType
        | Kind::MemberPointerType
        | Kind::PostfixQualifiedType
        | Kind::VendorExtQualifier
        | Kind::ElaboratedType
        | Kind::TaggedType
        | Kind::ExceptionSpec
        | Kind::ComplexType => Role::Qualifier,
        Kind::DotSuffix | Kind::AllocToken => Role::Suffix,
        _ => Role::Text,
    }
}

/// The kind a function's own name gives away, if it does.
fn function_kind(name: NodeRef<'_>) -> Option<SymbolKind> {
    let mut node = name;
    loop {
        node = match node.kind() {
            Kind::NestedName | Kind::LocalName => node.children().last()?,
            Kind::Name | Kind::UnqualifiedName | Kind::AbiTag | Kind::FriendName => {
                node.children().first()?
            }
            Kind::CtorDtorName => {
                return Some(if node.text()?.starts_with('D') {
                    SymbolKind::Destructor
                } else {
                    SymbolKind::Constructor
                });
            }
            Kind::OperatorName if node.text() == Some("operator") => {
                return Some(SymbolKind::ConversionOperator);
            }
            _ => return None,
        };
    }
}

/// True for the body of a lambda, the call operator of its class, or of a block.
fn is_closure(dialect: Dialect, name: NodeRef<'_>) -> bool {
    let mut names = Names::new(dialect, Some(name));
    match names.next().and_then(|name| name.as_str()) {
        Some("'block-literal'") => true,
        Some("operator()") => names.next().is_some_and(|class| match class.text {
            Text::Lambda(_) => true,
            Text::Plain(text) | Text::Bracketed(text) => {
                dialect == Dialect::Msvc
                    && text.trim_start_matches(['<', '`']).starts_with("lambda_")
            }
            _ => false,
        }),
        _ => false,
    }
}

/// The part of a compiler-made symbol's subject that has a name, if any.
///
/// The Microsoft parser names such a symbol after its class plus a component
/// like `` `vftable' ``, which is what [`SymbolKind`] already says.
fn named(subject: NodeRef<'_>) -> Option<NodeRef<'_>> {
    let mut node = subject;
    loop {
        node = match node.kind() {
            Kind::NestedName if node.children().last().is_some_and(is_marker) => {
                node.children().first()?
            }
            Kind::TaggedType | Kind::ElaboratedType => node.children().first()?,
            Kind::Encoding
            | Kind::Function
            | Kind::MemberFunction
            | Kind::Data
            | Kind::Variable
            | Kind::Name
            | Kind::NestedName
            | Kind::LocalName
            | Kind::UnqualifiedName
            | Kind::AbiTag
            | Kind::Identifier
            | Kind::Substitution
            | Kind::Lambda
            | Kind::UnnamedType => return Some(node),
            _ => return None,
        };
    }
}

/// True for a component that says what a Microsoft symbol is.
fn is_marker(leaf: NodeRef<'_>) -> bool {
    leaf.children()
        .first()
        .and_then(NodeRef::text)
        .is_some_and(|text| text.starts_with('`') && text != "`anonymous namespace'")
}
