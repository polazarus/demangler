//! Ada/GNAT external-name model and budgets.
//!
//! GNAT does not encode a type grammar into a symbol. A symbol is the
//! fully-qualified Ada name with `.` replaced by `__`, optionally followed by a
//! compiler suffix: `N`/`P` on a protected operation, `_B<digits>s`/`_E<digits>s`
//! on an entry barrier or entry body, `TKB` on the body of a task object, or
//! `___elabb`/`___elabs` on a package elaboration procedure. The model mirrors
//! that structure: a list of identifier segments and one optional suffix.

use crate::budget::{EffectiveBudget, clamp};
use crate::flat::{Long, flat_nodes};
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
/// The parser only borrows the input, but the segment list and the printed text
/// both grow with it, so a raise stays bounded whatever the caller asks for.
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
    /// Resolve one scheme's budget for a parse of an Ada external name.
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

/// The nodes of one symbol. Most names have at most four identifiers.
pub(super) type Tree<'a> = Long<'a, Kind, NodeData, 4>;

/// What an Ada node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// The root: a qualified name, with its [`NodeData::Suffix`] if it has one.
    /// Children: one or more [`Self::Identifier`] or [`Self::Operator`], outermost
    /// first, then maybe an [`Self::Overload`] and a [`Self::Copy`].
    Name,
    /// One identifier of a qualified name, in lower case. One that the compiler
    /// declares starts with an underscore: `_finalizer`.
    Identifier,
    /// An operator, which can have names inside it like any function. The text is as in Ada, with its quotes:
    /// `"="`.
    Operator,
    /// The number of a homonym, or `2_1` if its scopes have some too. It is not
    /// printed.
    Overload,
    /// What GCC adds to a symbol: `.2` for a local one, which is not printed, or
    /// `.part.0` or `.cold` for a part of a subprogram. The text is all of it.
    Copy,
}

/// What an Ada node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// The compiler suffix of a [`Kind::Name`].
    Suffix(Suffix),
}

/// The compiler suffix appended to a GNAT external name.
///
/// At most one suffix applies to a name: the elaboration suffixes attach to a
/// package or subprogram, and the operation, entry and task suffixes attach to
/// the last identifier of a generated subprogram.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Suffix {
    /// `N` or `P`: a protected operation (or an enum initialization helper,
    /// which uses the same trailing `N`).
    ProtectedOp,
    /// `_B<digits>s`: the barrier procedure of an entry or entry family.
    EntryBarrier,
    /// `_E<digits>s`: the body procedure of an entry or entry family.
    EntryBody,
    /// `TKB`: the body procedure of a task object.
    TaskBody,
    /// `___elabb`: the package body or subprogram elaboration procedure.
    ElabBody,
    /// `___elabs`: the package spec elaboration procedure.
    ElabSpec,
    /// `_E`: the variable that tells whether a unit has been elaborated.
    Elaborated,
    /// `___size`: the function for the size of a type.
    Size,
    /// `___alignment`: the function for the alignment of a type.
    Alignment,
    /// Two capitals: a subprogram that the compiler makes for a type.
    TypeSupport(TypeSupport),
}

/// A subprogram that the compiler makes for a type, from `exp_tss.ads` in GNAT.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeSupport {
    /// `DA`: adjusts a value after an assignment.
    Adjust,
    /// `DF`: finalizes a value.
    Finalize,
    /// `DI`: initializes the controlled parts of a value.
    Initialize,
    /// `EQ`: compares two records or arrays.
    Equality,
    /// `FD`: finalizes the value at an address.
    FinalizeAddress,
    /// `IP`: sets the default values of a new object.
    InitProc,
    /// `IC`: sets the C++ dispatch tables of a new object.
    CppInitProc,
    /// `RP`: the position of an enumeration value.
    RepToPos,
    /// `SA`: assigns a slice of an array.
    SliceAssign,
    /// `SI`: the stream attribute `Input`.
    Input,
    /// `SO`: the stream attribute `Output`.
    Output,
    /// `SR`: the stream attribute `Read`.
    Read,
    /// `SW`: the stream attribute `Write`.
    Write,
    /// `PI`: the attribute `Put_Image`.
    PutImage,
}

impl TypeSupport {
    /// The kind for the two letters in a symbol.
    pub(super) const fn from_code(code: [u8; 2]) -> Option<Self> {
        Some(match &code {
            b"DA" => Self::Adjust,
            b"DF" => Self::Finalize,
            b"DI" => Self::Initialize,
            b"EQ" => Self::Equality,
            b"FD" => Self::FinalizeAddress,
            b"IP" => Self::InitProc,
            b"IC" => Self::CppInitProc,
            b"RP" => Self::RepToPos,
            b"SA" => Self::SliceAssign,
            b"SI" => Self::Input,
            b"SO" => Self::Output,
            b"SR" => Self::Read,
            b"SW" => Self::Write,
            b"PI" => Self::PutImage,
            _ => return None,
        })
    }

    /// How it is printed after the type: as the operation or attribute it is, or like
    /// an attribute with the name it has in GNAT.
    pub(super) const fn text(self) -> &'static str {
        match self {
            Self::Adjust => ".Adjust",
            Self::Finalize => ".Finalize",
            Self::Initialize => ".Initialize",
            Self::Equality => "'Composite_Equality",
            Self::FinalizeAddress => "'Finalize_Address",
            Self::InitProc => "'Init_Proc",
            Self::CppInitProc => "'CPP_Init_Proc",
            Self::RepToPos => "'Rep_To_Pos",
            Self::SliceAssign => "'Slice_Assign",
            Self::Input => "'Input",
            Self::Output => "'Output",
            Self::Read => "'Read",
            Self::Write => "'Write",
            Self::PutImage => "'Put_Image",
        }
    }
}
