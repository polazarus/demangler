//! The names of a Go symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! A Go name is a package, an optional receiver, a function and the components
//! the compiler appended to it, so the walk takes them from the end.

use core::fmt;

use super::Ast;
use super::node::{Abi, Function, Local, Name as Symbol, Special, Suffix, TypeKind};
use super::text::decoded;
use crate::SymbolKind;
use crate::symbol::flat::{Escapes, Name};

/// `%XX`, in a package path or a type string.
const ESCAPES: Option<Escapes> = Some(Escapes {
    marker: b'%',
    write: write_decoded,
});

fn write_decoded(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    f.write_str(&decoded(bytes))
}

/// A symbol's names, innermost first. An empty name is no name.
#[derive(Debug, Clone, Default)]
pub struct Names<'d> {
    /// The receiver of an inlined method whose name was just given.
    pending: &'d [u8],
    /// The components left, outermost first.
    suffixes: &'d [Suffix<'d>],
    /// The function or type.
    name: &'d [u8],
    receiver: &'d [u8],
    package: &'d [u8],
}

impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        if !self.pending.is_empty() {
            return Some(named(core::mem::take(&mut self.pending)));
        }
        while let Some((last, rest)) = self.suffixes.split_last() {
            self.suffixes = rest;
            return Some(match *last {
                Suffix::Closure(index) => Name::numbered("func", index),
                Suffix::GoWrap(index) => Name::numbered("gowrap", index),
                Suffix::DeferWrap(index) => Name::numbered("deferwrap", index),
                Suffix::Range(index) => Name::numbered("range", index),
                Suffix::Nested(index) if is_literal(rest) => Name::new(index, false, None),
                Suffix::Inlined(name) => {
                    let (receiver, method) = method(name);
                    self.pending = receiver;
                    named(method)
                }
                // The rest describe the function they follow.
                _ => continue,
            });
        }
        for name in [&mut self.name, &mut self.receiver] {
            if !name.is_empty() {
                return Some(named(core::mem::take(name)));
            }
        }
        let package = core::mem::take(&mut self.package);
        (!package.is_empty()).then(|| Name::new(package, false, ESCAPES))
    }
}

/// True when the last component is a function literal, so that a number after
/// it is a literal inside. After a name it only numbers it: `init.0`.
const fn is_literal(suffixes: &[Suffix<'_>]) -> bool {
    matches!(
        suffixes.last(),
        Some(
            Suffix::Closure(_)
                | Suffix::GoWrap(_)
                | Suffix::DeferWrap(_)
                | Suffix::Range(_)
                | Suffix::Nested(_)
        )
    )
}

/// A name without its type arguments.
fn named(bytes: &[u8]) -> Name<'_> {
    let (base, args) = without_arguments(bytes);
    // A receiver may be a whole type, such as `struct { sync.Mutex }`.
    if base.iter().any(|byte| b" (){}".contains(byte)) {
        return Name::new(bytes, false, ESCAPES);
    }
    Name::new(base, args, ESCAPES)
}

/// `bytes` up to the type arguments, and whether there are some.
fn without_arguments(bytes: &[u8]) -> (&[u8], bool) {
    match bytes.iter().position(|byte| *byte == b'[') {
        Some(at) if at > 0 => (&bytes[..at], true),
        _ => (bytes, false),
    }
}

/// Split an inlined `(*T).method` into its receiver and method.
fn method(name: &[u8]) -> (&[u8], &[u8]) {
    let split = name.strip_prefix(b"(").and_then(|rest| {
        let end = rest.windows(2).rposition(|pair| pair == b").")?;
        Some((&rest[..end], &rest[end + 2..]))
    });
    split.map_or((b"", name), |(ty, method)| {
        (ty.strip_prefix(b"*").unwrap_or(ty), method)
    })
}

/// The names in a type string when it is one named type, `net/http.Request`.
///
/// Anything else, such as `[]int` or `func()`, has no name.
fn type_names(ty: &[u8]) -> Names<'_> {
    let (base, _) = without_arguments(ty);
    let is_name = !base.iter().any(|byte| b" (){}[]*,;\"".contains(byte));
    let element = base
        .iter()
        .rposition(|byte| *byte == b'/')
        .map_or(0, |at| at + 1);
    let mut dots = (element..base.len()).filter(|&at| base[at] == b'.');
    match (dots.next(), dots.next()) {
        (Some(dot), None) if is_name && dot > element => Names {
            name: &ty[dot + 1..],
            package: &ty[..dot],
            ..Names::default()
        },
        _ => Names::default(),
    }
}

/// The kind of a parsed symbol, and its names.
pub fn describe<'d>(ast: &'d Ast<'_>) -> (SymbolKind, Names<'d>) {
    let symbol = match ast.name() {
        Symbol::Symbol(symbol) => symbol,
        Symbol::TypeDescriptor(descriptor) => {
            let payload: &'d [u8] = descriptor.payload;
            return match descriptor.kind() {
                TypeKind::Plain | TypeKind::Pointer | TypeKind::NoAlg => {
                    (SymbolKind::TypeInfo, type_names(payload))
                }
                TypeKind::Equal
                | TypeKind::EqualFunc
                | TypeKind::Hash
                | TypeKind::HashFunc
                | TypeKind::GcProg => {
                    let ty = payload.strip_prefix(b".").unwrap_or(payload);
                    (SymbolKind::CompilerGenerated, type_names(ty))
                }
                TypeKind::NameData | TypeKind::ImportPath => {
                    (SymbolKind::CompilerGenerated, Names::default())
                }
            };
        }
        Symbol::Special(Special::Itab { concrete, .. }) => {
            let ty: &'d [u8] = concrete.strip_prefix(b"*").unwrap_or(concrete);
            return (SymbolKind::VTable, type_names(ty));
        }
        Symbol::Special(Special::String { .. }) => {
            return (SymbolKind::StringLiteral, Names::default());
        }
        Symbol::Special(Special::Other { .. }) | Symbol::Constant(_) => {
            return (SymbolKind::CompilerGenerated, Names::default());
        }
        // A shape type, or a method of one: the tree keeps the whole text.
        Symbol::Shape(_) => return (SymbolKind::Unspecified, Names::default()),
    };
    let package: &'d [u8] = symbol.package().map_or(b"", |package| package.bytes());
    let package = Names {
        package,
        ..Names::default()
    };
    match symbol.local() {
        Local::Function(function) => {
            let names = Names {
                suffixes: &function.suffixes,
                name: function.name,
                receiver: function.receiver().map_or(b"", |receiver| receiver.ty),
                ..package
            };
            (function_kind(function, ast.abi()), names)
        }
        Local::GlobalClosure { suffix } => (
            SymbolKind::Closure,
            Names {
                name: suffix,
                ..package
            },
        ),
        Local::Dictionary { ty } => (
            SymbolKind::CompilerGenerated,
            Names {
                name: ty,
                ..package
            },
        ),
        // Numbered data has no name but its package's.
        _ => (SymbolKind::CompilerGenerated, package),
    }
}

/// What the last component makes of a function.
fn function_kind(function: &Function<'_>, abi: Option<Abi>) -> SymbolKind {
    if abi == Some(Abi::Wrap) {
        return SymbolKind::Thunk;
    }
    match function.suffixes().split_last() {
        // `pkg.name` may be a variable; a method, an instance or a symbol with
        // an ABI is a function.
        None if function.receiver().is_none()
            && abi.is_none()
            && !without_arguments(function.name).1 =>
        {
            SymbolKind::Unspecified
        }
        None | Some((Suffix::Inlined(_), _)) => SymbolKind::Function,
        Some((Suffix::Nested(_), rest)) if !is_literal(rest) => SymbolKind::Function,
        Some((Suffix::Closure(_) | Suffix::Range(_) | Suffix::Nested(_), _)) => SymbolKind::Closure,
        Some((Suffix::GoWrap(_) | Suffix::DeferWrap(_) | Suffix::MethodValue, _)) => {
            SymbolKind::Thunk
        }
        Some((Suffix::FuncValue | Suffix::JumpTable(_) | Suffix::Internal(_), _)) => {
            SymbolKind::CompilerGenerated
        }
    }
}
