//! The names of a Go symbol, for [`SymbolInfo`](crate::SymbolInfo).
//!
//! A Go name is a package, an optional receiver, a function and the components
//! the compiler appended to it, so the walk takes them from the end.

use core::fmt;

use super::Ast;
use super::node::{Abi, Kind, NodeData, Stored, TypeKind};
use super::text::{decoded, gccgo_decoded};
use crate::SymbolKind;
use crate::symbol::flat::{Escapes, Name};

/// `%XX`, in a package path or a type string.
const ESCAPES: Option<Escapes> = Some(Escapes {
    marker: b'%',
    write: write_decoded,
});

/// `_1`, in any name of GCC's compiler.
const GCCGO_ESCAPES: Option<Escapes> = Some(Escapes {
    marker: b'_',
    write: write_gccgo_decoded,
});

fn write_gccgo_decoded(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    f.write_str(&gccgo_decoded(bytes))
}

fn write_decoded(f: &mut fmt::Formatter<'_>, bytes: &[u8]) -> fmt::Result {
    f.write_str(&decoded(bytes))
}

/// A symbol's names, innermost first. An empty name is no name.
#[derive(Debug, Clone, Default)]
pub struct Names<'d> {
    /// The receiver of an inlined method whose name was just given.
    pending: &'d [u8],
    /// The components left, outermost first.
    suffixes: &'d [Stored<'d>],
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
            let text = last.text.unwrap_or_default();
            return Some(match last.kind {
                Kind::Closure => Name::numbered("func", text),
                Kind::GoWrap => Name::numbered("gowrap", text),
                Kind::DeferWrap => Name::numbered("deferwrap", text),
                Kind::Range => Name::numbered("range", text),
                Kind::Package | Kind::Name => Name::new(text, false, GCCGO_ESCAPES),
                Kind::Nested if is_literal(rest) => Name::new(text, false, None),
                Kind::Inlined => {
                    let (receiver, method) = method(text);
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
fn is_literal(suffixes: &[Stored<'_>]) -> bool {
    suffixes.last().is_some_and(|last| {
        matches!(
            last.kind,
            Kind::Closure | Kind::GoWrap | Kind::DeferWrap | Kind::Range | Kind::Nested
        )
    })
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
    let root = &ast.tree.root;
    if root.kind.is_gccgo() {
        return describe_gccgo(root.kind, ast.tree.parts());
    }
    let mut parts: &'d [Stored<'d>] = ast.tree.parts();
    // Take the first part if it is of `kind`.
    let mut take = |kind| -> &'d [u8] {
        match parts.split_first() {
            Some((first, rest)) if first.kind == kind => {
                parts = rest;
                first.text.unwrap_or_default()
            }
            _ => b"",
        }
    };
    match (root.kind, root.data) {
        (Kind::Function, data) => {
            let names = Names {
                package: take(Kind::Package),
                receiver: take(Kind::Receiver),
                name: take(Kind::Name),
                ..Names::default()
            };
            let suffixes = match parts.split_last() {
                Some((last, rest)) if last.kind == Kind::Version => rest,
                _ => parts,
            };
            let names = Names { suffixes, ..names };
            (function_kind(&names, data), names)
        }
        (Kind::GlobalClosure, _) => (
            SymbolKind::Closure,
            Names {
                package: take(Kind::Package),
                name: take(Kind::Name),
                ..Names::default()
            },
        ),
        (Kind::Dictionary, _) => (
            SymbolKind::CompilerGenerated,
            Names {
                package: take(Kind::Package),
                name: take(Kind::Type),
                ..Names::default()
            },
        ),
        (Kind::TypeDescriptor, NodeData::Type(kind)) => {
            let payload: &'d [u8] = root.text.unwrap_or_default();
            match kind {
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
            }
        }
        (Kind::InterfaceTable, _) => {
            let concrete = take(Kind::Type);
            let ty = concrete.strip_prefix(b"*").unwrap_or(concrete);
            (SymbolKind::VTable, type_names(ty))
        }
        (Kind::String, _) => (SymbolKind::StringLiteral, Names::default()),
        // A shape type, or a method of one: the tree keeps the whole text.
        (Kind::Shape, _) => (SymbolKind::Unspecified, Names::default()),
        // Numbered data has no name but its package's.
        _ => (
            SymbolKind::CompilerGenerated,
            Names {
                package: take(Kind::Package),
                ..Names::default()
            },
        ),
    }
}

/// The kind and names of a symbol of GCC's compiler.
fn describe_gccgo<'d>(root: Kind, parts: &'d [Stored<'d>]) -> (SymbolKind, Names<'d>) {
    let kind = match root {
        Kind::GccgoSymbol => gccgo_kind(parts),
        Kind::GccgoType if parts.len() == 1 => SymbolKind::TypeInfo,
        Kind::GccgoInterfaceTable => SymbolKind::VTable,
        _ => SymbolKind::CompilerGenerated,
    };
    // The parts are the names, and what describes them.
    let suffixes = if root == Kind::GccgoSymbol {
        parts
    } else {
        &[]
    };
    (
        kind,
        Names {
            suffixes,
            ..Names::default()
        },
    )
}

/// What the last suffix makes of a name of GCC's compiler.
fn gccgo_kind(parts: &[Stored<'_>]) -> SymbolKind {
    let Some(last) = parts.iter().rfind(|part| part.kind != Kind::Internal) else {
        return SymbolKind::Unspecified;
    };
    match (last.kind, last.text.unwrap_or_default()) {
        (Kind::Closure, _) => SymbolKind::Closure,
        (_, b"d" | b"p") => SymbolKind::TypeInfo,
        (_, b"r" | b"stub") => SymbolKind::Thunk,
        (_, text) if text.starts_with(b"thunk") => SymbolKind::Thunk,
        (_, text) if text.starts_with(b"init") => SymbolKind::Function,
        _ => SymbolKind::CompilerGenerated,
    }
}

/// What the last component makes of a function.
fn function_kind(function: &Names<'_>, data: NodeData) -> SymbolKind {
    if data == NodeData::Abi(Abi::Wrap) {
        return SymbolKind::Thunk;
    }
    let Some((last, rest)) = function.suffixes.split_last() else {
        // `pkg.name` may be a variable; a method, an instance or a symbol with
        // an ABI is a function.
        let variable = function.receiver.is_empty()
            && data == NodeData::None
            && !without_arguments(function.name).1;
        return if variable {
            SymbolKind::Unspecified
        } else {
            SymbolKind::Function
        };
    };
    match last.kind {
        Kind::Inlined => SymbolKind::Function,
        Kind::Nested if !is_literal(rest) => SymbolKind::Function,
        Kind::Closure | Kind::Range | Kind::Nested => SymbolKind::Closure,
        Kind::GoWrap | Kind::DeferWrap | Kind::MethodValue => SymbolKind::Thunk,
        _ => SymbolKind::CompilerGenerated,
    }
}
