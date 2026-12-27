//! Go symbol name model, budgets and escape decoding.
//!
//! A Go linker name is not an encoding: it is the package path, a `.`
//! separator and the local name, with compiler-generated decorations appended.
//! The model therefore mirrors the name's own structure instead of inventing a
//! source-level syntax.
//!
//! The list of parts is proportional to the input: each suffix consumes input, so
//! the input budget (`MAX_INPUT_LEN` by default) bounds it.

use crate::budget::{EffectiveBudget, clamp};
use crate::flat::{Long, flat_nodes};
use crate::parse::Limits;

/// Maximum accepted input length.
///
/// Go symbol names embed type strings, so they are longer than C or Rust
/// names, but real ones stay far below this cap. Bounding the input bounds
/// every parser allocation and the printed output, which is at most four times
/// the input (a byte that is not valid UTF-8 prints as `\xNN`).
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_INPUT_LEN`.
pub const MAX_INPUT_LEN: usize = 64 * 1024;

/// Maximum nesting depth of `()`, `[]` and `{}` inside a receiver or generic
/// argument list.
///
/// This is the default a [`crate::Budget`] starts from; a [`crate::Demangler`]
/// may raise it up to `HARD_DEPTH`.
pub const MAX_DEPTH: usize = 32;

/// Maximum number of parser work units (bytes scanned).
///
/// A well-formed name costs a small constant number of scans per byte; the
/// budget rejects inputs that force repeated rescans. This is the default a
/// [`crate::Budget`] starts from; a [`crate::Demangler`] may raise it up to
/// `HARD_WORK`.
pub const MAX_WORK: usize = 8 * MAX_INPUT_LEN;

/// Hard input ceiling.
///
/// The parser only borrows the input, but the printed text grows with it (a
/// byte that is not valid UTF-8 prints as `\xNN`), so a raise stays bounded
/// whatever the caller asks for.
pub const HARD_INPUT_LEN: usize = 16 * 1024 * 1024;

/// Hard depth ceiling.
///
/// A balanced group is scanned iteratively, so the ceiling bounds the closer
/// stack rather than the machine stack.
pub const HARD_DEPTH: usize = 1024;

/// Hard work ceiling.
pub const HARD_WORK: usize = 64 * 1024 * 1024;

/// The input, depth and work limits one parse enforces.
///
/// Resolved from a [`crate::Budget`]: an absent dimension keeps its compiled-in
/// default and every value is clamped to this module's hard ceiling. A Go name
/// is one classified symbol with a bounded suffix list, so there is no node
/// dimension to resolve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    /// Maximum accepted input length in bytes.
    pub(crate) input: usize,
    /// Maximum nesting depth of a balanced group.
    pub(crate) depth: usize,
    /// Maximum parser work units.
    pub(crate) work: usize,
}

impl ParseLimits {
    /// Resolve one scheme's budget for a parse of a Go symbol name.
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

flat_nodes!();

/// The nodes of one symbol. Few functions have more than three suffixes.
pub(super) type Tree<'a> = Long<'a, Kind, NodeData, 5>;

/// What a Go node is.
///
/// Text is as the linker spells it: `%XX` escapes in package paths and type
/// strings are not decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Kind {
    /// A function, method, closure or compiler-generated wrapper, at the root.
    /// Children: the [`Self::Package`], the [`Self::Receiver`], the
    /// [`Self::Name`], the components the compiler appended (from
    /// [`Self::Closure`] to [`Self::Internal`]) and the [`Self::Version`]. Only the
    /// name is always there. It may have a [`NodeData::Abi`], as may the next
    /// seven kinds.
    Function,
    /// `glob..<name>`, at the root: a package-scope closure. Children, as for the
    /// next seven kinds: the [`Self::Package`] if there is one, what is said here
    /// and the [`Self::Version`] if there is one. Here, the [`Self::Name`].
    GlobalClosure,
    /// `..inittask`, at the root: the package initialisation task.
    InitTask,
    /// `..dict.<type>`, at the root: a generic dictionary, for its [`Self::Type`].
    Dictionary,
    /// `..interfaceSwitch.<n>`, at the root: an interface switch table, with its
    /// [`Self::Index`].
    InterfaceSwitch,
    /// `..typeAssert.<n>`, at the root: a type assertion descriptor, with its
    /// [`Self::Index`].
    TypeAssert,
    /// `..gobytes.<n>`, at the root: read-only bytes backing a constant, with
    /// their [`Self::Index`].
    GoBytes,
    /// `..stmp_<n>`, at the root: a static temporary variable, with its
    /// [`Self::Index`].
    StaticTemp,
    /// `gcbits.0100` or `gclocals.<base64>`, at the root: compiler data, with its
    /// [`Self::Name`] and its [`Self::Payload`].
    Data,
    /// `type:<tag><type>`, at the root: a runtime type descriptor. The text is the
    /// type string or name after the tag, which [`NodeData::Type`] tells.
    TypeDescriptor,
    /// `go:itab.<concrete>,<interface>`, at the root: an interface table.
    /// Children: the concrete and the interface [`Self::Type`].
    InterfaceTable,
    /// `go:string.<payload>`, at the root: string data. The text is its quoted or
    /// `.gostring.` contents.
    String,
    /// Any other `go:<kind>.<payload>`, at the root: `go:buildid`, `go:info.<type>`,
    /// `go:func.*`... Children: the [`Self::Name`] of its kind and, unless empty, the
    /// [`Self::Payload`].
    Special,
    /// `go.shape.<type>`, at the root: a generic shape type. The text is the type.
    Shape,
    /// `$f64.<bits>`, at the root: a compiler constant, of a
    /// [`NodeData::Constant`] class. The text is the hexadecimal bits, plus any
    /// architecture suffix.
    Constant,

    /// A name of GCC's Go compiler with a suffix, at the root:
    /// `archive_1tar.Header..d`. Children: the [`Self::Package`], unless the
    /// language defines the type, each [`Self::Name`] from the outside in, and each
    /// [`Self::Closure`] or [`Self::GccgoSuffix`]. Text of this compiler is as it
    /// spells it: `_1` for `/`, `__` for `_`.
    GccgoSymbol,
    /// `type..<type>`, at the root: the descriptor that GCC's compiler makes for a
    /// type without a name. Children: the [`Self::Type`] and, for its garbage
    /// collection data, a [`Self::GccgoSuffix`].
    GccgoType,
    /// `imt..<interface>..<type>`, at the root: an interface table of GCC's
    /// compiler; with [`NodeData::Pointer`], `pimt..`, for a pointer to the type.
    /// Children: the interface and the concrete [`Self::Type`].
    GccgoInterfaceTable,
    /// `go..<name>` or `gcbits..<bits>`, at the root: data of GCC's compiler, with
    /// its [`Self::Name`] and its [`Self::Payload`].
    GccgoData,

    /// The path of a package.
    Package,
    /// The type of a method's receiver; with [`NodeData::Pointer`], a pointer to
    /// it, written `(*T)`.
    Receiver,
    /// A name. A function's includes its generic arguments.
    Name,
    /// A type string.
    Type,
    /// The decimal number of something without a name.
    Index,
    /// What the compiler wrote after a name.
    Payload,
    /// The object-file symbol version `<N>` that `go tool nm` appends to static
    /// symbols; see [`Ast::version`](super::Ast::version).
    Version,

    /// `.funcN`: a function literal. The text is the number, as for the next
    /// three.
    Closure,
    /// `.gowrapN`: a `go` statement wrapper.
    GoWrap,
    /// `.deferwrapN`: a `defer` statement wrapper.
    DeferWrap,
    /// `-rangeN`: a range-over-func wrapper.
    Range,
    /// `-fm`: a method value wrapper. It has no text.
    MethodValue,
    /// `·f`: a function value symbol. It has no text.
    FuncValue,
    /// `.N`: a nested closure. The text is the number.
    Nested,
    /// `.name`: an inlined function. The text is its name.
    Inlined,
    /// `.jumpN`: a jump table for the `N`th SSA block (`makeJumpTableSym`). The
    /// text is the number.
    JumpTable,
    /// `.arginfo1<1>`, `.stkobj` and other compiler-internal suffixes. The text is
    /// the suffix.
    Internal,
    /// `..f` (function descriptor), `..d` and `..p` (type descriptors), `..eq`,
    /// `..init0` and other suffixes of GCC's compiler. The text is the suffix.
    GccgoSuffix,
}

impl Kind {
    /// True for a root made from a name of GCC's compiler.
    pub(super) const fn is_gccgo(self) -> bool {
        matches!(
            self,
            Self::GccgoSymbol | Self::GccgoType | Self::GccgoInterfaceTable | Self::GccgoData
        )
    }

    /// What a local symbol of this kind starts with, after its package and dot.
    pub(super) const fn local_prefix(self) -> &'static str {
        match self {
            Self::GlobalClosure => "glob..",
            Self::InitTask => ".inittask",
            Self::Dictionary => ".dict.",
            Self::InterfaceSwitch => ".interfaceSwitch.",
            Self::TypeAssert => ".typeAssert.",
            Self::GoBytes => ".gobytes.",
            Self::StaticTemp => ".stmp_",
            _ => "",
        }
    }
}

/// What a Go node carries besides text and children.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum NodeData {
    /// Nothing.
    None,
    /// The ABI marker removed from the symbol; see
    /// [`Ast::abi`](super::Ast::abi).
    Abi(Abi),
    /// The tag of a [`Kind::TypeDescriptor`].
    Type(TypeKind),
    /// The class of a [`Kind::Constant`].
    Constant(ConstantClass),
    /// The [`Kind::Receiver`] is a pointer.
    Pointer,
}

/// The ABI marker a symbol carried.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Abi {
    /// `.abi0`: the stack-based ABI used by assembly.
    Abi0,
    /// `.abiinternal`: the linker-internal ABI wrapper.
    Internal,
    /// `.abiwrap`: the ABI wrapper symbol.
    Wrap,
}

impl Abi {
    /// The suffix as it appears in the symbol name.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Abi0 => ".abi0",
            Self::Internal => ".abiinternal",
            Self::Wrap => ".abiwrap",
        }
    }
}

/// The kind of a `type:` descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeKind {
    /// No tag: a plain type descriptor such as `type:int`.
    Plain,
    /// `*`: a pointer type descriptor, or the `type:*` group symbol.
    Pointer,
    /// `.eq.`: an equality function.
    Equal,
    /// `.eqfunc`: an equality closure (`type:.eqfunc<N>` or
    /// `type:.eqfunc.<type>`).
    EqualFunc,
    /// `.hash.`: a hash function.
    Hash,
    /// `.hashfunc`: a hash closure (`type:.hashfunc<N>` or
    /// `type:.hashfunc.<type>`).
    HashFunc,
    /// `.gcprog.`: a GC program.
    GcProg,
    /// `.namedata.`: a `reflect.name` blob.
    NameData,
    /// `.importpath.`: a package path blob.
    ImportPath,
    /// `noalg.`: a type without an algorithm.
    NoAlg,
}

impl TypeKind {
    /// The tag as it appears after `type:`.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Pointer => "*",
            Self::Equal => ".eq.",
            Self::EqualFunc => ".eqfunc",
            Self::Hash => ".hash.",
            Self::HashFunc => ".hashfunc",
            Self::GcProg => ".gcprog.",
            Self::NameData => ".namedata.",
            Self::ImportPath => ".importpath.",
            Self::NoAlg => "noalg.",
        }
    }

    /// True when the payload is opaque and must not be unescaped.
    ///
    /// `reflect.name` blobs carry a struct tag, which may contain `%` and
    /// arbitrary bytes; decoding them would corrupt the tag.
    #[must_use]
    pub const fn is_opaque(self) -> bool {
        matches!(self, Self::NameData)
    }
}

/// The class of a compiler constant.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConstantClass {
    /// `$f32.`: a 32-bit float.
    F32,
    /// `$f64.`: a 64-bit float.
    F64,
    /// `$i32.`: a 32-bit integer.
    I32,
    /// `$i64.`: a 64-bit integer.
    I64,
    /// `$i128.`: a 128-bit integer.
    I128,
}

impl ConstantClass {
    /// The prefix as it appears after `$`.
    #[must_use]
    pub const fn prefix(self) -> &'static str {
        match self {
            Self::F32 => "f32.",
            Self::F64 => "f64.",
            Self::I32 => "i32.",
            Self::I64 => "i64.",
            Self::I128 => "i128.",
        }
    }
}

#[cfg(test)]
mod tests;
