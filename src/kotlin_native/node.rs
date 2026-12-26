//! Kotlin/Native symbol model and budgets.
//!
//! Kotlin/Native is an LLVM backend with its own linker-symbol mangling. The
//! compiler's `KonanMangler` builds a declaration spelling from a qualified
//! path, a `#` member separator, a value-parameter list, a type-parameter list
//! and a return type; the LLVM backend then wraps it in a `k*:` prefix.
//!
//! The model mirrors that structure. Text is a part of the symbol.

use crate::arena::{Vocabulary, plain_nodes};
use crate::budget::{EffectiveBudget, clamp};
use crate::parse::Limits;

/// Maximum accepted input length.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_INPUT_LEN`.
pub const MAX_INPUT_LEN: usize = 64 * 1024;

/// Maximum nesting depth of type arguments and flexible types.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_DEPTH`.
pub const MAX_DEPTH: usize = 32;

/// Maximum number of parser work units (bytes scanned).
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_WORK`.
pub const MAX_WORK: usize = 8 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// The parser only borrows the input, but the type lists and the printed text
/// grow with it, so a raise stays bounded whatever the caller asks for.
pub const HARD_INPUT_LEN: usize = 16 * 1024 * 1024;

/// Hard depth ceiling.
///
/// Types are parsed recursively, so this bounds the parser's stack use as well
/// as the tree depth.
pub const HARD_DEPTH: usize = 1024;

/// Hard work ceiling.
pub const HARD_WORK: usize = 64 * 1024 * 1024;

/// The input, depth and work limits one parse enforces.
///
/// Resolved from a [`crate::Budget`]: an absent dimension keeps its compiled-in
/// default and every value is clamped to this module's hard ceiling. The parser
/// builds one symbol with its own bounded lists, so there is no node dimension
/// to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum accepted input length in bytes.
    pub(crate) input: usize,
    /// Maximum type nesting depth.
    pub(crate) depth: usize,
    /// Maximum parser work units.
    pub(crate) work: usize,
}

impl ParseLimits {
    /// Resolve one scheme's budget for a parse of a Kotlin/Native symbol.
    pub(crate) fn from_effective(budget: EffectiveBudget) -> Self {
        Self {
            input: clamp(budget.input_bytes, MAX_INPUT_LEN, HARD_INPUT_LEN),
            depth: clamp(budget.parse_depth, MAX_DEPTH, HARD_DEPTH),
            work: clamp(budget.work, MAX_WORK, HARD_WORK),
        }
    }

    /// Limits handed to the shared byte cursor.
    ///
    /// The input and work values are clamped to the hard ceilings, so both fit
    /// the cursor's `u32` fields, and the depth fits its `u16` field.
    pub(crate) fn cursor(&self) -> Limits {
        Limits::saturating(self.input, self.depth, self.work)
    }
}

/// What Kotlin/Native nodes are made of.
#[derive(Debug, Clone, Copy, Default)]
pub struct KotlinNative;

impl Vocabulary for KotlinNative {
    type Kind = Kind;
    type Data = NodeData;
}

plain_nodes!(KotlinNative);

/// What a Kotlin/Native node is.
///
/// "Types" below are [`Self::ClassType`], [`Self::TypeParameterType`],
/// [`Self::Dynamic`], [`Self::Error`], [`Self::Flexible`] and [`Self::Vararg`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// `kfun:`, at the root: a function, constructor, accessor or local function,
    /// with its [`NodeData::Function`]. Children: the [`Self::Path`] of its
    /// container, its [`Self::Name`] and, each if there is one, its
    /// [`Self::Companion`], [`Self::ContextParameters`], [`Self::Receiver`],
    /// [`Self::Parameters`], [`Self::TypeParameters`], [`Self::Result`] and
    /// [`Self::Platform`]. A local function may have no parameter list, not even
    /// an empty one.
    Function,
    /// `ktype:`, at the root: a type symbol. Child: the type.
    TypeSymbol,
    /// `kclass:`, at the root: a class symbol. The text is its path, as for the
    /// next seven kinds.
    Class,
    /// `kproperty:`, at the root: a property.
    Property,
    /// `kobj:`, at the root: an object.
    Object,
    /// `kfield:`, at the root: a field.
    Field,
    /// `ktypealias:`, at the root: a type alias.
    TypeAlias,
    /// `kpackage:`, at the root: a package.
    Package,
    /// `knamespace:`, at the root: a namespace.
    Namespace,
    /// `kvar:`, at the root: the storage of a global variable.
    Variable,

    /// The qualified path of a function's container.
    Path,
    /// The name of a function or accessor.
    Name,
    /// The class of a `#companion` extension.
    Companion,
    /// The context parameters, which precede the extension receiver. Children:
    /// their types.
    ContextParameters,
    /// The extension receiver. Child: its type.
    Receiver,
    /// The value parameters. Children: their types.
    Parameters,
    /// The type parameters a function declares. Children: a
    /// [`Self::TypeParameter`] for each.
    TypeParameters,
    /// A type parameter, with its [`NodeData::Index`]. Children: its upper bounds,
    /// which are types.
    TypeParameter,
    /// The result, when it is not `Unit`. Child: its type.
    Result,
    /// The platform-specific suffix after `%`.
    Platform,

    /// A type: a class or type alias, whose path is the text;
    /// [`NodeData::Nullable`] if it is marked `?`. Children: its arguments, each a
    /// [`Self::Star`], a [`Self::Projection`] or a type.
    ClassType,
    /// A type: a reference to a type parameter, by its [`NodeData::Reference`].
    TypeParameterType,
    /// A type: `<dynamic>`.
    Dynamic,
    /// A type: the `<ERROR CLASS>` placeholder of an unresolved one.
    Error,
    /// A type: `[lower~upper]`. Children: the lower and the upper bound, which are
    /// types.
    Flexible,
    /// A type: a `...` parameter. Child: the type of its elements.
    Vararg,
    /// The type argument `*`.
    Star,
    /// A type argument with a [`NodeData::Variance`]. Child: its type.
    Projection,
}

/// What a Kotlin/Native node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// The markers of a [`Kind::Function`].
    Function(Modifiers),
    /// The [`Kind::ClassType`] is nullable.
    Nullable,
    /// The place of a [`Kind::TypeParameter`] in its function's list.
    Index(u32),
    /// What a [`Kind::TypeParameterType`] refers to.
    Reference {
        /// The index of the container of type parameters in the signature.
        container: u32,
        /// The index of the parameter within that container.
        index: u32,
        /// True when the type is marked `?`.
        nullable: bool,
    },
    /// The variance of a [`Kind::Projection`].
    Variance(Variance),
}

/// The markers of a function.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[non_exhaustive]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is one independent marker of the mangled function"
)]
pub struct Modifiers {
    /// `#static`: a static member.
    pub is_static: bool,
    /// `#suspend`: a suspending function.
    pub is_suspend: bool,
    /// `#internal`: internal linkage.
    pub is_internal: bool,
    /// `-impl`: a virtual trampoline.
    pub is_impl: bool,
}

/// Declaration-site variance on a type argument.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variance {
    /// `out|`: covariant.
    Out,
    /// `in|`: contravariant.
    In,
}

impl Variance {
    /// The Kotlin keyword for the variance.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Out => "out",
            Self::In => "in",
        }
    }
}

#[cfg(test)]
mod tests;
