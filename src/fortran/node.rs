//! gfortran external-name model and budgets.
//!
//! gfortran encodes no type grammar into a symbol. A module procedure or
//! module variable is `__<module>_MOD_<member>`; an external procedure or
//! named common block is the lowercased Fortran name plus the underscore that
//! `-funderscoring` appends; the main program is the fixed name `MAIN__`. A
//! derived type in a module additionally gets four generated helpers whose
//! member is `__<helper>_<module>_<Type>`. The model mirrors exactly those
//! forms, so printing needs no further parsing and cannot disagree with
//! validation.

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
/// The parser makes one bounded left-to-right pass over the symbol, so this
/// budget is not reachable at the default input cap; the shared cursor enforces
/// it like every other backend. This is the default a [`crate::Budget`] starts
/// from; a [`crate::Demangler`] may raise it up to a fixed 64M-unit hard
/// ceiling.
pub const MAX_WORK: usize = 8 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// The AST borrows the input, but the one-pass scan and the printed text grow
/// with it, so a raise stays bounded whatever the caller asks for.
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
    /// Resolve one scheme's budget for a parse of a gfortran external name.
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

/// The nodes of one symbol: a root and at most three parts.
pub(super) type Tree<'a> = Flat<'a, Kind, NodeData, 3>;

/// What a Fortran node is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// `__<module>_MOD_<member>`, at the root: a module procedure, module
    /// variable or module-level `entry`. Children: its [`Self::Module`] and its
    /// [`Self::Name`].
    Member,
    /// `<name>_`, at the root: an external procedure, block-data unit or named
    /// common block. The text is its name, without the appended underscore.
    External,
    /// `MAIN__`, at the root: the main program.
    Main,
    /// `__<module>_MOD___<helper>_<module>_<Type>`, at the root: a generated
    /// helper of a module-level derived type, which [`NodeData::Helper`] names.
    /// Children: the [`Self::Module`], the intrinsic [`Self::Module`] that declares
    /// the type, if one does, and the [`Self::Type`].
    TypeHelper,

    /// The name of a module, or `outer.inner` for a submodule.
    Module,
    /// The name of an entity in a module.
    Name,
    /// The name of a type as gfortran spells it in a helper: the first letter is
    /// upper case and the rest is lower case.
    Type,
}

/// What a Fortran node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// Which helper a [`Kind::TypeHelper`] is.
    Helper(HelperTag),
}

/// The generated helpers gfortran emits for a module-level derived type.
///
/// The member of the symbol is `__<tag>_<module>_<Type>`, where `<Type>` is the
/// type name with its first letter upper-cased. A derived type always gets
/// `vtab`, `def_init` and `copy`; it gets `final` only when it has a `final`
/// procedure binding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperTag {
    /// `__vtab_`: the type's vtable.
    Vtab,
    /// `__def_init_`: the default-initialization procedure.
    DefInit,
    /// `__copy_`: the copy procedure.
    Copy,
    /// `__final_`: the finalization wrapper.
    Final,
}

impl HelperTag {
    /// The marker text gfortran inserts between `__` and the type name.
    pub(crate) const fn marker(self) -> &'static [u8] {
        match self {
            Self::Vtab => b"vtab_",
            Self::DefInit => b"def_init_",
            Self::Copy => b"copy_",
            Self::Final => b"final_",
        }
    }

    /// The spelling this backend appends to the type name.
    pub(crate) const fn suffix(self) -> &'static str {
        match self {
            Self::Vtab => "'vtab",
            Self::DefInit => "'def_init",
            Self::Copy => "'copy",
            Self::Final => "'final",
        }
    }
}
