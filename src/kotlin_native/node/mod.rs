//! Kotlin/Native symbol model and budgets.
//!
//! Kotlin/Native is an LLVM backend with its own linker-symbol mangling. The
//! compiler's `KonanMangler` builds a declaration spelling from a qualified
//! path, a `#` member separator, a value-parameter list, a type-parameter list
//! and a return type; the LLVM backend then wraps it in a `k*:` prefix.
//!
//! The model mirrors that structure. Text is a part of the symbol.

use crate::arena::{Vocabulary, plain_nodes};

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
