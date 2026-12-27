//! D node vocabulary and budgets.
//!
//! The nodes mirror the D ABI grammar: a mangled symbol is a qualified name
//! plus a type, and both names and non-basic types may be back references,
//! whose target is parsed again. Text borrows the symbol.

use crate::arena::{Vocabulary, plain_nodes};
use crate::budget::{EffectiveBudget, clamp};
use crate::parse::Limits;

/// Maximum accepted input length.
///
/// This is the default a [`crate::Budget`] starts from; a
/// [`crate::Demangler`] may raise it up to the hard input ceiling of 16 MiB.
pub const MAX_INPUT_LEN: usize = 64 * 1024;

/// Maximum nesting depth of types, qualified names and template arguments.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to the hard depth ceiling of 1024.
pub const MAX_DEPTH: usize = 64;

/// Maximum number of parser work units (bytes scanned).
///
/// Back references re-scan an earlier part of the symbol, so the work budget
/// is larger than the input. This is the default a [`crate::Budget`] starts
/// from; a [`crate::Demangler`] may raise it up to the hard work ceiling of 64M
/// units.
pub const MAX_WORK: usize = 16 * MAX_INPUT_LEN;

/// Maximum number of parsed nodes.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to the hard node ceiling of one million nodes.
pub const MAX_NODES: usize = 4 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// An input override is clamped to this value, so the bytes one parse may
/// retain and re-scan stay bounded whatever the caller asks for.
pub const HARD_INPUT_LEN: usize = 16 * 1024 * 1024;

/// Hard parser depth ceiling.
///
/// Bounds the recursion stack of the type, qualified-name, template and value
/// parsers.
pub const HARD_DEPTH: usize = 1024;

/// Hard parser work ceiling.
pub const HARD_WORK: usize = 64 * 1024 * 1024;

/// Hard node ceiling: bounds the nodes one parse may allocate.
pub const HARD_NODES: usize = 1024 * 1024;

/// The limits one parse enforces, resolved from a [`crate::Budget`].
///
/// Every value is already clamped to the hard ceiling of its dimension, so the
/// input a parse retains, its recursion stack, its work units and its
/// allocated nodes stay bounded whatever the caller asks for. The four
/// dimensions are independent: raising the input alone does not raise the work
/// allowance or the node allowance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum accepted input length in bytes.
    pub(crate) input: usize,
    /// Maximum parser nesting depth.
    pub(crate) depth: usize,
    /// Maximum parser work units.
    pub(crate) work: usize,
    /// Maximum nodes one parse may allocate.
    pub(crate) nodes: usize,
    /// Maximum nodes produced by back-reference expansion.
    pub(crate) expansion_visits: usize,
    /// Maximum source bytes re-read by back-reference expansion.
    pub(crate) expansion_bytes: usize,
}

impl ParseLimits {
    /// Resolve one scheme's budget for a parse of a D ABI symbol.
    ///
    /// An absent dimension keeps its compiled-in default, and every dimension
    /// is clamped to this module's hard ceiling.
    pub(crate) fn from_effective(budget: EffectiveBudget) -> Self {
        Self {
            input: clamp(budget.input_bytes, MAX_INPUT_LEN, HARD_INPUT_LEN),
            depth: clamp(budget.parse_depth, MAX_DEPTH, HARD_DEPTH),
            work: clamp(budget.work, MAX_WORK, HARD_WORK),
            nodes: clamp(budget.nodes, MAX_NODES, HARD_NODES),
            expansion_visits: clamp(budget.expansion_visits, 1 << 18, 1 << 20),
            expansion_bytes: clamp(budget.expansion_bytes, 1 << 18, 64 * 1024 * 1024),
        }
    }

    /// Limits handed to the shared byte cursor.
    ///
    /// The cursor enforces the input length and meters the depth and work the
    /// grammar consumes; the node allowance stays with the parser, which is
    /// the only place nodes are built. The clamped values fit the cursor's
    /// `u32` and `u16` fields.
    pub(crate) fn cursor(&self) -> Limits {
        Limits {
            input: u32::try_from(self.input).unwrap_or(u32::MAX),
            depth: u16::try_from(self.depth).unwrap_or(u16::MAX),
            work: u32::try_from(self.work).unwrap_or(u32::MAX),
        }
    }
}

/// The D backend's [`Vocabulary`].
#[derive(Debug, Clone, Copy, Default)]
pub struct D;

impl Vocabulary for D {
    type Kind = Kind;
    type Data = NodeData;
}

plain_nodes!(D);

/// Small nodes are the point of the arena.
const _: () = assert!(size_of::<<Storage as crate::arena::Storage>::Node>() <= 28);

/// What a D node is.
///
/// A *name* below is [`Self::Identifier`], [`Self::Template`] or a compiler
/// special: [`Self::Constructor`] to [`Self::ModuleInfo`]. A *type* is
/// [`Self::Primitive`] to [`Self::Tuple`], and a *value* is [`Self::Null`] to
/// [`Self::FunctionValue`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// The runtime entry point `_Dmain`, at the root.
    Main,
    /// A compiler-internal symbol, at the root: one [`Self::QualifiedName`].
    Internal,
    /// A symbol that GCC or LLVM has changed, at the root. Children: what it was made
    /// from, as if it were the root, and an [`Self::Identifier`] with the change:
    /// `.5`, `.cold`, `.part.0`.
    DotSuffix,
    /// A dotted name, outermost component first. Each child is a name or a
    /// [`Self::Function`].
    QualifiedName,
    /// A name with a function signature. Children: the name, each
    /// [`Self::Parameter`], each [`Self::Modifier`];
    /// [`NodeData::Function`] has the convention.
    Function,

    /// An identifier; the text is its spelling.
    Identifier,
    /// A template instance. Children: its name, then the arguments, each a type,
    /// a [`Self::TemplateValue`], a [`Self::QualifiedName`] or a
    /// [`Self::ExternalName`].
    Template,
    /// `__ctor`.
    Constructor,
    /// `__dtor`.
    Destructor,
    /// `__postblitMFZ`.
    Postblit,
    /// `__initZ`: the initializer of the name before it.
    Initializer,
    /// `__vtblZ`: the vtable of the name before it.
    Vtable,
    /// `__ClassZ`: the `ClassInfo` of the name before it.
    ClassInfo,
    /// `__InterfaceZ`: the interface information of the name before it.
    Interface,
    /// `__ModuleInfoZ`: the module information of the name before it.
    ModuleInfo,

    /// A template value argument. Children: the value, then its type.
    TemplateValue,
    /// An externally mangled template argument; the text is its mangling.
    ExternalName,

    /// A primitive type, named by [`NodeData::Primitive`].
    Primitive,
    /// `shared(T)`; the child is `T`, as for the next types.
    Shared,
    /// `const(T)`.
    Const,
    /// `immutable(T)`.
    Immutable,
    /// `inout(T)`.
    Inout,
    /// `__vector(T)`.
    Vector,
    /// `T*`.
    Pointer,
    /// `T[]`.
    DynamicArray,
    /// `T[N]`; the text is `N`.
    StaticArray,
    /// `V[K]`. Children: the key type, then the value type.
    AssocArray,
    /// `typeof(null)`.
    TypeofNull,
    /// `typeof(*null)`.
    TypeofStarNull,
    /// A function pointer or function type. Children: the return type, each
    /// [`Self::Parameter`], each [`Self::Attribute`]; [`NodeData::Function`] has
    /// the convention.
    FunctionType,
    /// A delegate: as [`Self::FunctionType`], followed by each
    /// [`Self::Modifier`].
    Delegate,
    /// A class, struct, enum or other named type. Children: as
    /// [`Self::QualifiedName`].
    NamedType,
    /// A tuple of types.
    Tuple,

    /// A parameter: one type. [`NodeData::Parameter`] has its storage class.
    Parameter,
    /// A function attribute, named by [`NodeData::Attribute`].
    Attribute,
    /// A type modifier printed as a suffix, named by [`NodeData::Modifier`].
    Modifier,

    /// `null`.
    Null,
    /// A number; the text is its digits and [`NodeData::Integer`] the rest.
    Integer,
    /// A character, in [`NodeData::Character`].
    Character,
    /// `true` or `false`, in [`NodeData::Boolean`].
    Boolean,
    /// A floating-point number; the text is its mangled hexadecimal spelling.
    Real,
    /// A complex number. Children: two [`Self::Real`].
    Complex,
    /// A string; the text is its bytes in hexadecimal and
    /// [`NodeData::StringWidth`] the width of its characters.
    StringValue,
    /// An array literal: its values.
    Array,
    /// An associative-array literal: each key followed by its value.
    AssocArrayValue,
    /// A struct literal: its fields.
    Struct,
    /// A function used as a value. Children: as [`Self::QualifiedName`].
    FunctionValue,
}

/// What a D node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// A primitive type.
    Primitive(Primitive),
    /// The call of a function name or type.
    Function {
        /// The calling convention.
        convention: Convention,
        /// The trailing variadic marker.
        variadic: Variadic,
    },
    /// The markers of a parameter.
    Parameter {
        /// The `scope` and `return` markers.
        prefix: ParameterPrefix,
        /// The storage class.
        kind: ParameterKind,
    },
    /// A function attribute.
    Attribute(Attribute),
    /// A type modifier.
    Modifier(Modifier),
    /// The sign and type suffix of a number.
    Integer {
        /// The number has a minus sign.
        negative: bool,
        /// The type suffix.
        suffix: IntegerSuffix,
    },
    /// A character.
    Character {
        /// The mangled number has a minus sign.
        negative: bool,
        /// The width of the character type.
        width: CharWidth,
        /// The code unit.
        value: u32,
    },
    /// A boolean.
    Boolean {
        /// The mangled number has a minus sign.
        negative: bool,
        /// The value.
        value: bool,
    },
    /// The width of a string's characters.
    StringWidth(StringWidth),
}

/// The `scope`/`return` markers in front of a parameter.
///
/// The mangler emits both markers in either order: `NkM` for a `return scope`
/// parameter and `MNk` for a `scope return` one. The order is preserved so the
/// printed text follows the encoded order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterPrefix {
    /// No marker.
    Plain,
    /// `M`.
    Scope,
    /// `Nk`.
    Return,
    /// `MNk`.
    ScopeReturn,
    /// `NkM`.
    ReturnScope,
}

/// The storage class of a parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterKind {
    /// No storage class.
    Plain,
    /// `in`.
    In,
    /// `in ref`.
    InRef,
    /// `out`.
    Out,
    /// `ref`.
    Ref,
    /// `lazy`.
    Lazy,
}

/// The calling convention of a function type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Convention {
    /// `F`, the D convention.
    D,
    /// `U`, the C convention.
    C,
    /// `W`, the Windows convention.
    Windows,
    /// `V`, the Pascal convention.
    Pascal,
    /// `R`, the C++ convention.
    Cpp,
    /// `Y`, the Objective-C convention.
    ObjectiveC,
}

/// A function attribute.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Attribute {
    /// `Na`.
    Pure,
    /// `Nb`.
    Nothrow,
    /// `Nc`.
    Ref,
    /// `Nd`.
    Property,
    /// `Ne`.
    Trusted,
    /// `Nf`.
    Safe,
    /// `Ni`.
    Nogc,
    /// `Nj`.
    Return,
    /// `Nl`.
    Scope,
    /// `Nm`.
    Live,
}

/// The trailing variadic marker of a parameter list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Variadic {
    /// `Z`.
    None,
    /// `X`, `T t...`.
    Typesafe,
    /// `Y`, `T t, ...`.
    DStyle,
}

/// A type modifier printed as a suffix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modifier {
    /// `x`.
    Const,
    /// `y`.
    Immutable,
    /// `O`.
    Shared,
    /// `Ng`.
    Inout,
}

/// A primitive D type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Primitive {
    /// `void`.
    Void,
    /// `byte`.
    Byte,
    /// `ubyte`.
    Ubyte,
    /// `short`.
    Short,
    /// `ushort`.
    Ushort,
    /// `int`.
    Int,
    /// `uint`.
    Uint,
    /// `long`.
    Long,
    /// `ulong`.
    Ulong,
    /// `cent`.
    Cent,
    /// `ucent`.
    Ucent,
    /// `float`.
    Float,
    /// `double`.
    Double,
    /// `real`.
    Real,
    /// `ifloat`.
    Ifloat,
    /// `idouble`.
    Idouble,
    /// `ireal`.
    Ireal,
    /// `cfloat`.
    Cfloat,
    /// `cdouble`.
    Cdouble,
    /// `creal`.
    Creal,
    /// `bool`.
    Bool,
    /// `char`.
    Char,
    /// `wchar`.
    Wchar,
    /// `dchar`.
    Dchar,
}

/// The width of a character literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharWidth {
    /// `a`, UTF-8.
    Utf8,
    /// `u`, UTF-16.
    Utf16,
    /// `w`, UTF-32.
    Utf32,
}

/// The width of a string literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StringWidth {
    /// `a`, UTF-8.
    Utf8,
    /// `w`, UTF-16.
    Utf16,
    /// `d`, UTF-32.
    Utf32,
}

/// The suffix of a numeric literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegerSuffix {
    /// No suffix.
    None,
    /// `u`.
    U,
    /// `L`.
    L,
    /// `uL`.
    UL,
}
