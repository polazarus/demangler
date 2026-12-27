//! Delphi/Object Pascal linker-name model and budgets.
//!
//! Free Pascal does not encode a type grammar. It builds a linker name from the
//! symbol's owning scope chain, the symbol name and, for a routine, one token
//! per parameter type, and this module mirrors exactly that structure: a unit, a
//! list of class/record scopes, a member name and a signature. Parameter types
//! are kept as the tokens Free Pascal emitted; only the open-array form is
//! decoded, because `array_of_` is a structural prefix rather than a type name.
//!
//! Compiler-generated data symbols reuse the same chain behind a fixed prefix
//! (`U_$`, `VMT_$`, `RTTI_$`, `INIT_$`, `INIT$_$`, `FINALIZE$_$`), so they are
//! modelled by [`Kind`] rather than by a second grammar.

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
/// The parser only borrows the input, but the scope and parameter lists and
/// the printed text grow with it, so a raise stays bounded whatever the caller
/// asks for.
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
    /// Resolve one scheme's budget for a parse of a Free Pascal linker name.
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

/// The nodes of one symbol. Few routines have more than four parameters.
pub(super) type Tree<'a> = Long<'a, Kind, NodeData, 5>;

/// What a Delphi node is.
///
/// At the root, it is the class of the symbol: Free Pascal puts a fixed marker in
/// front of the `<unit>[$_$scope]_$$_<name>` chain for compiler-generated data
/// symbols. The children of each are, in order: its [`Self::Unit`] or
/// [`Self::Program`], a [`Self::Scope`] for each enclosing class or record,
/// outermost first, and its [`Self::Name`]. A routine then has its parameters and
/// result.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// A routine: `<unit>[$_$scope]_$$_<name>` plus its signature. More children:
    /// a [`Self::Parameter`] for each, then a [`Self::Result`] unless it is a
    /// procedure.
    Routine,
    /// `U_$<chain>`: a unit, class or thread variable.
    UnitVariable,
    /// `VMT_$<chain>`: a class's virtual method table.
    VirtualMethodTable,
    /// `RTTI_$<chain>`: the runtime type information of a type.
    RuntimeTypeInfo,
    /// `INIT_$<chain>`: a type's initialization table.
    TypeInit,
    /// `TC_$<chain>`: a typed constant or an initialized variable.
    TypedConstant,
    /// `RESSTR_$<chain>`: a resource string, or the start or end of a unit's.
    ResourceString,
    /// `IID_$<chain>`: the identifier of an interface.
    InterfaceId,
    /// `IIDSTR_$<chain>`: the identifier of an interface as text.
    InterfaceIdText,
    /// `DBG_$<chain>`: the debug information of a type.
    DebugType,
    /// `DBGREF_$<chain>`: the debug information of a reference to a type.
    DebugReference,
    /// `_$<unit>$_Ld<n>`: data without a name, such as the text of a string literal.
    /// The name is `Ld<n>`.
    LocalData,
    /// `DEBUGSTART_$<unit>`: the start of a unit's debug information. Like the next
    /// four, it has no name.
    DebugStart,
    /// `DEBUGEND_$<unit>`: the end of a unit's debug information.
    DebugEnd,
    /// `THREADVARLIST_$<unit>`: the thread variables of a unit.
    ThreadVariables,
    /// `INIT$_$<unit>`: a unit's initialization entry. It has no name.
    UnitInit,
    /// `FINALIZE$_$<unit>`: a unit's finalization entry. It has no name.
    UnitFinalize,

    /// The name of a unit, with any namespace dots.
    Unit,
    /// The name of a program, which Free Pascal marks with `P$`.
    Program,
    /// The name of an enclosing class or record.
    Scope,
    /// The name of the routine, variable or type, with the leading `$` of an
    /// operator.
    Name,
    /// The type of a parameter; see [`NodeData`] for open arrays.
    Parameter,
    /// The type of the result, as for [`Self::Parameter`].
    Result,
    /// `crc<hex>`: the checksum that replaces a long signature, or its end.
    Checksum,
}

impl Kind {
    /// What Free Pascal puts in front of a symbol of this kind, which is printed.
    pub(super) const fn prefix(self) -> &'static str {
        match self {
            Self::UnitVariable => "U_$",
            Self::VirtualMethodTable => "VMT_$",
            Self::RuntimeTypeInfo => "RTTI_$",
            Self::TypeInit => "INIT_$",
            Self::TypedConstant => "TC_$",
            Self::ResourceString => "RESSTR_$",
            Self::InterfaceId => "IID_$",
            Self::InterfaceIdText => "IIDSTR_$",
            Self::DebugType => "DBG_$",
            Self::DebugReference => "DBGREF_$",
            Self::LocalData => "_$",
            Self::DebugStart => "DEBUGSTART_$",
            Self::DebugEnd => "DEBUGEND_$",
            Self::ThreadVariables => "THREADVARLIST_$",
            Self::UnitInit => "INIT$_$",
            Self::UnitFinalize => "FINALIZE$_$",
            _ => "",
        }
    }

    /// True for data of a whole unit, which has no name.
    pub(super) const fn is_unit_data(self) -> bool {
        matches!(
            self,
            Self::DebugStart
                | Self::DebugEnd
                | Self::ThreadVariables
                | Self::UnitInit
                | Self::UnitFinalize
        )
    }

    /// True for the symbols Free Pascal emits in a `$indirect` variant next to the
    /// plain one.
    pub(super) const fn may_be_indirect(self) -> bool {
        matches!(
            self,
            Self::VirtualMethodTable
                | Self::RuntimeTypeInfo
                | Self::TypeInit
                | Self::InterfaceId
                | Self::InterfaceIdText
                | Self::ThreadVariables
                | Self::ResourceString
        )
    }
}

/// What a Delphi node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing: a type is the one its text names.
    None,
    /// The root is the `$indirect` variant of a table.
    Indirect,
    /// The type is an open array (`array_of_X`) of the type its text names.
    ArrayOf,
    /// The type is an open array of `const` (`array_of_const`). It has no text.
    ArrayOfConst,
}
