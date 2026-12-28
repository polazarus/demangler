//! Ada/GNAT external-name model and budgets.
//!
//! GNAT does not encode a type grammar into a symbol. A symbol is the
//! fully-qualified Ada name with `.` replaced by `__`, optionally followed by a
//! compiler suffix: `N`/`P` on a protected operation, `_B<digits>s`/`_E<digits>s`
//! on an entry barrier or entry body, `TKB` on the body of a task object, or
//! `___elabb`/`___elabs` on a package elaboration procedure. The model mirrors
//! that structure: a list of identifier segments and one optional suffix.

use crate::flat::{Long, flat_nodes};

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
