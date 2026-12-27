//! OCaml node vocabulary and budgets.
//!
//! An OCaml native linker name carries no type information: it is the
//! compilation-unit path, an optional member name and a numeric stamp that
//! makes the name unique. This module mirrors exactly that structure, plus the
//! compiler's static-data labels and the runtime-helper forms the compiler and
//! the runtime share the `caml` prefix with.

use crate::budget::{EffectiveBudget, clamp};
use crate::flat::{Flat, flat_nodes};
use crate::parse::Limits;

/// Maximum accepted input length.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to a fixed 16 MiB hard ceiling.
pub const MAX_INPUT_LEN: usize = 64 * 1024;

/// Maximum number of parser work units (bytes scanned).
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to a fixed 64M-unit hard ceiling.
pub const MAX_WORK: usize = 8 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// The parser only borrows the input, but the one-pass scan and the printed
/// text grow with it, so a raise stays bounded whatever the caller asks for.
pub const HARD_INPUT_LEN: usize = 16 * 1024 * 1024;

/// Hard work ceiling.
pub const HARD_WORK: usize = 64 * 1024 * 1024;

/// The input and work limits one parse enforces.
///
/// Resolved from a [`crate::Budget`]: an absent dimension keeps its compiled-in
/// default and every value is clamped to this module's hard ceiling. The
/// grammar is flat, so there is no depth or node dimension to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum accepted input length in bytes.
    pub(crate) input: usize,
    /// Maximum parser work units.
    pub(crate) work: usize,
}

impl ParseLimits {
    /// Resolve one scheme's budget for a parse of an OCaml linker name.
    pub(crate) fn from_effective(budget: EffectiveBudget) -> Self {
        Self {
            input: clamp(budget.input_bytes, MAX_INPUT_LEN, HARD_INPUT_LEN),
            work: clamp(budget.work, MAX_WORK, HARD_WORK),
        }
    }

    /// Limits handed to the shared byte cursor.
    ///
    /// The input and work values are clamped to the hard ceilings, so both fit
    /// the cursor's `u32` fields.
    pub(crate) fn cursor(&self) -> Limits {
        // The grammar is flat and the parser never enters a level, so the
        // cursor gets no depth allowance at all.
        Limits::saturating(self.input, 0, self.work)
    }
}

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
