//! A view of a demangled symbol by meaning: its name, scope and kind.
//!
//! The view borrows the parsed tree and adds nothing to it: every answer is a
//! walk over the existing nodes, from the innermost name outwards. Each backend
//! supplies the walk in its `names` module; this module only gives them one
//! shape.

use core::fmt;
use core::iter::FusedIterator;

#[cfg(any(
    feature = "go",
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]
pub mod flat;

/// What a symbol stands for, as far as its mangling says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum SymbolKind {
    /// The mangling does not say. Rust, Go, Ada, Fortran and OCaml do not always
    /// tell a function from a variable, for example.
    Unspecified,
    /// A function or member function.
    Function,
    /// A constructor.
    Constructor,
    /// A destructor.
    Destructor,
    /// A conversion operator, such as `operator int`.
    ConversionOperator,
    /// A closure body.
    Closure,
    /// A variable, static data member, property or subscript.
    Variable,
    /// A getter, setter or other accessor of the named property or subscript.
    Accessor,
    /// A type on its own, which some Swift and Kotlin/Native manglings stand for.
    Type,
    /// A virtual table, or another table of the same family (VTT, construction
    /// vtable, vbtable, Swift witness table, Go interface table).
    VTable,
    /// Run-time type information, such as Swift metadata, a Go type descriptor or
    /// an Objective-C class record.
    TypeInfo,
    /// The guard of a function-local static.
    GuardVariable,
    /// A thunk or compiler shim that forwards to the named symbol.
    Thunk,
    /// A string literal.
    StringLiteral,
    /// Another symbol the compiler made for the named one, such as a dynamic
    /// initializer.
    CompilerGenerated,
}

/// The name, scope and kind of a demangled symbol.
///
/// Returned by [`Demangled::symbol`](crate::Demangled::symbol). A symbol made
/// for another one (a vtable, type information, a guard, a thunk) reports the
/// name and scope of the type or symbol it is about, and says what it is
/// through [`kind`](Self::kind).
///
/// Nothing is cached: each method walks the parsed tree again.
///
/// ```
/// # #[cfg(feature = "cpp-itanium")] {
/// use demangler::{Demangler, SymbolKind};
///
/// let demangled = Demangler::new().demangle("_ZN3foo3BarIiE3bazEv").unwrap();
/// let symbol = demangled.symbol().unwrap();
///
/// assert_eq!(symbol.kind(), SymbolKind::Function);
/// assert_eq!(symbol.name().unwrap().as_str(), Some("baz"));
/// // Innermost first.
/// let scope: Vec<String> = symbol.scope().map(|name| name.to_string()).collect();
/// assert_eq!(scope, ["Bar", "foo"]);
/// assert!(symbol.scope().next().unwrap().has_generic_args());
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct SymbolInfo<'d> {
    kind: SymbolKind,
    names: Names<'d>,
}

impl<'d> SymbolInfo<'d> {
    /// Describe a C++ tree.
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    pub(crate) fn cpp(ast: &'d crate::cpp::Ast<'_>) -> Self {
        let (kind, names) = crate::cpp::names::describe(ast);
        Self {
            kind,
            names: Names::Cpp(names),
        }
    }

    /// Describe a Rust tree.
    #[cfg(feature = "rust")]
    pub(crate) fn rust(ast: &'d crate::rust::Ast<'_>) -> Self {
        let (kind, names) = crate::rust::names::describe(ast);
        Self {
            kind,
            names: Names::Rust(names),
        }
    }

    /// Describe a Swift tree.
    #[cfg(feature = "swift")]
    pub(crate) fn swift(ast: &'d crate::swift::Ast<'_>) -> Self {
        let (kind, names) = crate::swift::names::describe(ast);
        Self {
            kind,
            names: Names::Swift(names),
        }
    }

    /// Describe a D tree.
    #[cfg(feature = "d")]
    pub(crate) fn d(ast: &'d crate::d::Ast<'_>) -> Self {
        let (kind, names) = crate::d::names::describe(ast);
        Self {
            kind,
            names: Names::D(names),
        }
    }

    /// Describe a Go tree.
    #[cfg(feature = "go")]
    pub(crate) fn go(ast: &'d crate::go::Ast<'_>) -> Self {
        let (kind, names) = crate::go::names::describe(ast);
        Self {
            kind,
            names: Names::Go(names),
        }
    }

    /// A symbol of a backend whose names are a flat list.
    #[cfg(any(
        feature = "objc",
        feature = "kotlin-native",
        feature = "jni",
        feature = "ada",
        feature = "fortran",
        feature = "delphi",
        feature = "ocaml"
    ))]
    pub(crate) const fn flat((kind, names): (SymbolKind, flat::Names<'d>)) -> Self {
        Self {
            kind,
            names: Names::Flat(names),
        }
    }

    /// What the symbol stands for.
    #[must_use]
    pub const fn kind(&self) -> SymbolKind {
        self.kind
    }

    /// The symbol's own name, without its scope.
    ///
    /// `None` when it has none: type information for `int`, a string literal,
    /// a Go type such as `[]int`, or a Microsoft name replaced by its MD5 digest.
    #[must_use]
    pub fn name(&self) -> Option<Name<'d>> {
        self.names.clone().next()
    }

    /// The names enclosing the symbol, innermost first.
    ///
    /// These are namespaces, modules, crates, types and enclosing functions.
    /// The manglings do not say which of them is which: `foo` in `foo::bar` may
    /// be a C++ namespace or class. A Rust method's scope is the path of its
    /// `Self` type, a Swift extension member's that of the extended type. A Go
    /// package path (`net/http`) and a Delphi unit (`System.SysUtils`) are one
    /// name.
    #[must_use]
    pub fn scope(&self) -> Scope<'d> {
        let mut names = self.names.clone();
        let _ = names.next();
        Scope(names)
    }
}

/// One name: a symbol's own, or one of those enclosing it.
///
/// [`Display`](fmt::Display) writes the name as the demangled text spells it,
/// without generic arguments, a crate's hash, a conversion operator's target type,
/// a lambda's parameters, or the discriminator of a private or local Swift name.
#[derive(Clone, Copy)]
pub struct Name<'d>(Repr<'d>);

/// A name from one of the backends.
#[derive(Clone, Copy)]
enum Repr<'d> {
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    Cpp(crate::cpp::names::Name<'d>),
    #[cfg(feature = "rust")]
    Rust(crate::rust::names::Name<'d>),
    #[cfg(feature = "swift")]
    Swift(crate::swift::names::Name<'d>),
    #[cfg(feature = "d")]
    D(crate::d::names::Name<'d>),
    #[cfg(any(
        feature = "go",
        feature = "objc",
        feature = "kotlin-native",
        feature = "jni",
        feature = "ada",
        feature = "fortran",
        feature = "delphi",
        feature = "ocaml"
    ))]
    Flat(flat::Name<'d>),
}

impl<'d> Name<'d> {
    /// The name as one piece of text.
    ///
    /// `None` when it has to be assembled (`~Foo`, `{closure#0}`, `'lambda'`)
    /// or is not valid UTF-8; [`Display`](fmt::Display) writes every name.
    #[must_use]
    pub const fn as_str(&self) -> Option<&'d str> {
        match &self.0 {
            #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Repr::Cpp(name) => name.as_str(),
            #[cfg(feature = "rust")]
            Repr::Rust(name) => name.as_str(),
            #[cfg(feature = "swift")]
            Repr::Swift(name) => name.as_str(),
            #[cfg(feature = "d")]
            Repr::D(name) => name.as_str(),
            #[cfg(any(
                feature = "go",
                feature = "objc",
                feature = "kotlin-native",
                feature = "jni",
                feature = "ada",
                feature = "fortran",
                feature = "delphi",
                feature = "ocaml"
            ))]
            Repr::Flat(name) => name.as_str(),
        }
    }

    /// True when the name carries template or generic arguments.
    ///
    /// Legacy Rust symbols do not encode them, so it is always false there.
    #[must_use]
    pub const fn has_generic_args(&self) -> bool {
        match &self.0 {
            #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Repr::Cpp(name) => name.has_args(),
            #[cfg(feature = "rust")]
            Repr::Rust(name) => name.has_args(),
            #[cfg(feature = "swift")]
            Repr::Swift(name) => name.has_args(),
            #[cfg(feature = "d")]
            Repr::D(name) => name.has_args(),
            #[cfg(any(
                feature = "go",
                feature = "objc",
                feature = "kotlin-native",
                feature = "jni",
                feature = "ada",
                feature = "fortran",
                feature = "delphi",
                feature = "ocaml"
            ))]
            Repr::Flat(name) => name.has_args(),
        }
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Repr::Cpp(name) => fmt::Display::fmt(name, f),
            #[cfg(feature = "rust")]
            Repr::Rust(name) => fmt::Display::fmt(name, f),
            #[cfg(feature = "swift")]
            Repr::Swift(name) => fmt::Display::fmt(name, f),
            #[cfg(feature = "d")]
            Repr::D(name) => fmt::Display::fmt(name, f),
            #[cfg(any(
                feature = "go",
                feature = "objc",
                feature = "kotlin-native",
                feature = "jni",
                feature = "ada",
                feature = "fortran",
                feature = "delphi",
                feature = "ocaml"
            ))]
            Repr::Flat(name) => fmt::Display::fmt(name, f),
        }
    }
}

impl fmt::Debug for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Name({self})")
    }
}

/// The enclosing names of a symbol, innermost first.
///
/// Returned by [`SymbolInfo::scope`].
#[derive(Debug, Clone)]
pub struct Scope<'d>(Names<'d>);

impl<'d> Iterator for Scope<'d> {
    type Item = Name<'d>;

    fn next(&mut self) -> Option<Self::Item> {
        self.0.next()
    }
}

impl FusedIterator for Scope<'_> {}

/// A symbol's names from one of the backends, innermost first.
#[derive(Debug, Clone)]
enum Names<'d> {
    #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
    Cpp(crate::cpp::names::Names<'d>),
    #[cfg(feature = "rust")]
    Rust(crate::rust::names::Names<'d>),
    #[cfg(feature = "swift")]
    Swift(crate::swift::names::Names<'d>),
    #[cfg(feature = "d")]
    D(crate::d::names::Names<'d>),
    #[cfg(feature = "go")]
    Go(crate::go::names::Names<'d>),
    #[cfg(any(
        feature = "objc",
        feature = "kotlin-native",
        feature = "jni",
        feature = "ada",
        feature = "fortran",
        feature = "delphi",
        feature = "ocaml"
    ))]
    Flat(flat::Names<'d>),
}

impl<'d> Names<'d> {
    fn next(&mut self) -> Option<Name<'d>> {
        match self {
            #[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "cpp-gnu-v2"))]
            Self::Cpp(names) => names.next().map(|name| Name(Repr::Cpp(name))),
            #[cfg(feature = "rust")]
            Self::Rust(names) => names.next().map(|name| Name(Repr::Rust(name))),
            #[cfg(feature = "swift")]
            Self::Swift(names) => names.next().map(|name| Name(Repr::Swift(name))),
            #[cfg(feature = "d")]
            Self::D(names) => names.next().map(|name| Name(Repr::D(name))),
            #[cfg(feature = "go")]
            Self::Go(names) => names.next().map(|name| Name(Repr::Flat(name))),
            #[cfg(any(
                feature = "objc",
                feature = "kotlin-native",
                feature = "jni",
                feature = "ada",
                feature = "fortran",
                feature = "delphi",
                feature = "ocaml"
            ))]
            Self::Flat(names) => names.next().map(|name| Name(Repr::Flat(name))),
        }
    }
}
