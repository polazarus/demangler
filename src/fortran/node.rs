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

use crate::flat::{Flat, flat_nodes};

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
