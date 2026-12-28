//! OCaml node vocabulary and budgets.
//!
//! An OCaml native linker name carries no type information: it is the
//! compilation-unit path, an optional member name and a numeric stamp that
//! makes the name unique. This module mirrors exactly that structure, plus the
//! compiler's static-data labels and the runtime-helper forms the compiler and
//! the runtime share the `caml` prefix with.

use crate::flat::{Flat, flat_nodes};

flat_nodes!();

/// The nodes of one symbol: a root and at most two parts.
pub(super) type Tree<'a> = Flat<'a, Kind, NodeData, 2>;

/// What an OCaml node is.
///
/// Text is as the compiler mangled it, with its `$XX` escapes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// `caml<path>.<name>_<stamp>`, at the root: a value. Children: its
    /// [`Self::Unit`] and its [`Self::Name`].
    Value,
    /// `caml<path>.<marker>`, at the root: one of a unit's section markers.
    /// Children: the [`Self::Unit`] and the [`Self::Marker`].
    Section,
    /// `caml<path>.<label>`, at the root: static data without a name of its own.
    /// Children: the [`Self::Unit`] and the [`Self::Number`].
    Label,
    /// `caml_<unit>.<marker>`, at the root: a section marker of a runtime
    /// pseudo-unit, or the assembler's `caml_<unit>__<marker>`, told apart by
    /// [`NodeData::Join`]. Children: the [`Self::Unit`] and the [`Self::Marker`].
    RuntimeSection,
    /// `caml_<name>`, at the root: a runtime helper; the text is the whole name,
    /// `caml_` included. A suffix of the C compiler (`.cold`) is not part of it:
    /// see [`Ast::suffix`](super::Ast::suffix).
    Helper,

    /// The path of a compilation unit, separated by `.`. At the root, it is the
    /// record of the unit itself.
    Unit,
    /// The name of a value, without its stamp.
    Name,
    /// The name of a section: `entry`, `code_begin`, `frametable`...
    Marker,
    /// The decimal number of a [`Self::Label`].
    Number,
}

/// What an OCaml node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// How a [`Kind::RuntimeSection`] joins its parts.
    Join(MarkerJoin),
}

/// How a runtime pseudo-unit's name and its section marker are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkerJoin {
    /// `caml_<unit>.<marker>`: the compiler's spelling.
    Dot,
    /// `caml_<unit>__<marker>`: the assembler's doubled-underscore spelling.
    DoubleUnderscore,
}

impl MarkerJoin {
    /// The separator the linker name uses.
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Dot => ".",
            Self::DoubleUnderscore => "__",
        }
    }
}
