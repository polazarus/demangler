//! Pure-Rust Go symbol name demangling.
//!
//! Go does not mangle names in the C++ sense: the compiler emits
//! `package.Local` names and decorates them with compiler-generated
//! components. This module classifies those names, decodes the `%XX` package
//! path escapes that `cmd/internal/objabi.PathToPrefix` introduces, normalises
//! the `·` separator to `.`, and strips ABI markers (`.abi0`, `.abiinternal`,
//! `.abiwrap`), which are linker plumbing rather than part of the name.
//!
//! No external demangler is used and there is no runtime dependency.
//!
//! # Supported forms
//!
//! - package/function/method names: `fmt.Println`, `fmt.(*pp).doPrintln`,
//!   including methods promoted from another package
//!   (`(*Template).text/template/parse.action`);
//! - closures and wrappers: `.funcN`, `-rangeN`, `.gowrapN`, `.deferwrapN`,
//!   `-fm`, `·f`, nested closure indices, inlined function names and inlined
//!   methods such as `(*mheap).freeSpan`;
//! - generic instantiations and compiler shape types: `Sum[go.shape.int]`,
//!   `go.shape.struct { … }`, `..dict.T[int]`;
//! - runtime type descriptors: `type:`, `type:*`, `type:.eq.`, `type:.eqfunc`,
//!   `type:.hash.`, `type:.hashfunc`, `type:.gcprog.`, `type:.namedata.`,
//!   `type:.importpath.`, `type:noalg.`;
//! - linker specials: `go:itab.<T>,<I>`, `go:string.<payload>`, `go:info.<T>`,
//!   `go:buildid`, `go:func.*` and the other `go:` group symbols;
//! - compiler-generated data symbols: `..inittask`, `..interfaceSwitch.N`,
//!   `..typeAssert.N`, `..gobytes.N`, `..stmp_N`, `glob..funcN`,
//!   `gcbits.<hex>`, `gclocals.<base64>`;
//! - compiler-generated function suffixes: `.jumpN` jump tables, `.arginfoN`,
//!   `.stkobj` and the other internal suffixes;
//! - names from before Go 1.20: `type.`, `go.itab.`, `go.string.` and the like,
//!   printed as today, with a colon;
//! - `type:<hash>`, which the linker writes for long type names in shared and
//!   cgo-capable programs: the type is lost;
//! - GCC's Go compiler: names with two dots, such as `archive_1tar.Header..d`,
//!   `type.._2_2int` and `imt..io_0Reader..os_0File`, with the `_1` escapes decoded;
//! - compiler constants: `$f32.`, `$f64.`, `$i32.`, `$i64.`, `$i128.`.
//!
//! Object files and export archives also carry a `<N>` symbol version that
//! `go tool nm` appends to static symbols; it is kept in the printed name and
//! exposed as [`crate::go::Ast::version`].
//!
//! # Normalisation
//!
//! The printed form is the name as a Go programmer writes it: the package
//! path is unescaped and `·` becomes `.`. Unescaping is lossy for one corner:
//! `%2e` inside the last package path segment becomes `.`, which is
//! indistinguishable from the package/local separator, so the printed text is
//! meant for humans rather than for re-parsing. The text of a [`crate::go::Kind::Package`] is the
//! original spelling.
//!
//! `reflect.name` blobs (`type:.namedata.`) and `go:string.` payloads are
//! opaque: struct tags and string data may contain `%` and arbitrary bytes, so
//! they are printed verbatim.
//!
//! # Raw bytes
//!
//! A symbol name is a byte string, so the parser matches the grammar on bytes
//! and never requires the whole name to be UTF-8. Text that is valid UTF-8
//! prints verbatim (so `·` and Unicode type strings survive); bytes that are
//! not valid UTF-8 print escaped as `\xNN`, including bytes produced by a
//! `%XX` escape. A backslash in identifier text prints as `\\` so the
//! spelling stays reversible.
//!
//! # Budgets
//!
//! Untrusted input stays bounded by `MAX_INPUT_LEN`, `MAX_DEPTH` and
//! `MAX_WORK`. Exceeding a budget is an error, never a
//! partial result. Printed text is never longer than four times the input,
//! because every byte that is not valid UTF-8 costs four bytes as `\xNN`, so
//! the input budget also bounds printing.
//!
//! The input, depth and work limits are runtime-configurable. [`crate::go::parse`]
//! keeps the compiled-in defaults, and a [`crate::Demangler`] passes the
//! configured budget, clamped to the hard ceilings of 16 MiB input, 1024
//! nesting levels and 64M work units. The three dimensions are independent:
//! raising the input limit alone keeps the default work allowance, so a caller
//! that raises the input for a long symbol must raise
//! [`crate::Budget::work`] as well when the scan exceeds it. A Go name is one
//! classified symbol, so there is no node dimension to configure; every
//! closure or wrapper suffix consumes input, so the input budget bounds the
//! suffix list.
//!
//! Printing is not a budget: the printer walks each node once, so the output is
//! linear in the parsed name and needs no cap of its own. The four-times-input
//! bound above is a property of the escaping, not a configurable limit.
//!
//! # Gaps
//!
//! - `.llvm.` suffixes are not Go and are left to the other backends.
//! - `%XX` escapes that do not decode to valid UTF-8 print as `\xNN` escapes.
//! - ABI markers are reported by [`crate::go::Ast::abi`] but not printed.
//! - A name of GCC's Go compiler without two dots (`archive_1tar.Open`) could be one of
//!   the Go toolchain, with an underscore in the package path. It is printed as it is.
//! - Bare assembly and cgo names (`aeshashbody`, `_cgo_init`) carry no package
//!   and are indistinguishable from C, so detection leaves them out of Go.
//!
mod gccgo;
pub(crate) mod names;
mod node;
mod parser;
mod printer;
mod text;

use crate::role::Sink;
use core::fmt;

use crate::budget::{EffectiveBudget, Limit};
use node::{ParseLimits, Tree};

pub use node::{Abi, ChildIter, Children, ConstantClass, Kind, NodeData, NodeRef, TypeKind};
pub(crate) use node::{MAX_DEPTH, MAX_INPUT_LEN, MAX_WORK};

/// A parsed Go symbol name.
#[derive(Clone, Debug)]
pub struct Ast<'a> {
    tree: Tree<'a>,
}

impl fmt::Display for Ast<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.print(f)
    }
}

impl Ast<'_> {
    /// Render the parsed name into `out`.
    pub(crate) fn print<W: Sink + ?Sized>(&self, out: &mut W) -> fmt::Result {
        printer::print(self.root(), out)
    }
}

impl Ast<'_> {
    /// The root node.
    #[must_use]
    pub fn root(&self) -> NodeRef<'_> {
        NodeRef::root(&self.tree.root, self.tree.parts())
    }

    /// The ABI marker removed from the symbol, if it had one.
    ///
    /// ABI markers (`.abi0`, `.abiinternal`, `.abiwrap`) are linker plumbing
    /// and are not part of the printed name.
    #[must_use]
    pub const fn abi(&self) -> Option<Abi> {
        match self.tree.root.data {
            NodeData::Abi(abi) => Some(abi),
            _ => None,
        }
    }

    /// The object-file symbol version (`N` of `<N>`), if the name carried one.
    ///
    /// `go tool nm` appends `<1>` to static symbols read from a compiler
    /// object file or export archive (see `goobjName` in
    /// `cmd/internal/objfile`). The marker is kept in the printed name, as it
    /// distinguishes static symbols from their text counterparts.
    #[must_use]
    pub fn version(&self) -> Option<&str> {
        let last = self.root().children().last()?;
        let version = last.text().filter(|_| last.kind() == Kind::Version)?;
        core::str::from_utf8(version).ok()
    }

    /// The scheme this tree was parsed from: always [`crate::Scheme::Go`].
    #[must_use]
    pub const fn scheme(&self) -> crate::Scheme {
        crate::Scheme::Go
    }
}

/// Parse a Go symbol name into a reusable [`Ast`].
///
/// `budget` overrides the compiled-in limits per dimension, exactly as on a
/// [`Demangler`](crate::Demangler): [`Budget::default`](crate::Budget::default)
/// keeps them, and every value is clamped to
/// [`Scheme::hard_budget`](crate::Scheme::hard_budget).
///
/// # Errors
///
/// Returns [`ParseErrorKind::Invalid`](crate::ParseErrorKind::Invalid) when the symbol matches no known Go name
/// form, a [`ParseErrorKind::Budget`](crate::ParseErrorKind::Budget) error of kind [`BudgetKind::ParseDepth`](crate::BudgetKind::ParseDepth) when a receiver or generic argument
/// list nests too deeply, and [`ParseErrorKind::Budget`](crate::ParseErrorKind::Budget) when the input,
/// work or suffix budget is exceeded.
pub fn parse(symbol: &[u8], budget: crate::Budget) -> Result<Ast<'_>, crate::ParseError> {
    parse_bytes_with_budget(symbol, budget.effective(crate::Scheme::Go))
}

/// The budget the public entry point starts from.
///
/// [`parse`] uses it, so it keeps exactly the compiled-in limits; a
/// [`crate::Demangler`] resolves its configured [`crate::Budget`] for
/// [`Scheme::Go`](crate::Scheme::Go) instead.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests parse with the default budget")
)]
pub(crate) const DEFAULT_BUDGET: EffectiveBudget = EffectiveBudget {
    input_bytes: Some(Limit::Bounded(MAX_INPUT_LEN)),
    parse_depth: Some(Limit::Bounded(MAX_DEPTH)),
    work: Some(Limit::Bounded(MAX_WORK)),
    nodes: Some(Limit::Unbounded),
    expansion_visits: None,
    expansion_bytes: None,
};

/// Parse a Go symbol name with one scheme's resolved budget.
///
/// [`parse`] wraps this with [`DEFAULT_BUDGET`]; a [`crate::Demangler`]
/// passes [`Demangler::effective_budget`](crate::Demangler::effective_budget)
/// for [`Scheme::Go`](crate::Scheme::Go), so a caller's overrides reach the
/// parser. The input, depth and work values are clamped to this module's hard
/// ceilings, and the grammar has no node dimension to resolve.
pub(crate) fn parse_bytes_with_budget(
    symbol: &[u8],
    budget: EffectiveBudget,
) -> Result<Ast<'_>, crate::ParseError> {
    parser::parse_bytes(symbol, ParseLimits::from_effective(budget))
}

/// Constants and static initializers that LLVM names, as macOS spells them:
/// `l_.str.4`, `l___const.main.table`, `__GLOBAL__sub_I_main.cc`.
fn is_llvm_private(name: &[u8]) -> bool {
    let name = name.strip_prefix(b"l").unwrap_or(name);
    let Some(name) = name.strip_prefix(b"_") else {
        return false;
    };
    name.starts_with(b".")
        || name.starts_with(b"__const.")
        || name.starts_with(b"switch.table.")
        || name.starts_with(b"GLOBAL__")
        || name.starts_with(b"_GLOBAL__")
}

/// True when `name` has the shape of a Go linker symbol name, as raw bytes.
///
/// Detection is a byte test: only ASCII whitespace and control bytes are
/// rejected directly, so a valid Unicode identifier is never refused merely
/// because a byte is `>= 0x80`.
pub fn is_go(name: &[u8]) -> bool {
    /// The UTF-8 encoding of `·`, Go's identifier separator.
    const MIDDLE_DOT: &[u8] = "·".as_bytes();

    if name.is_empty() || name.len() > MAX_INPUT_LEN {
        return false;
    }
    if name.starts_with(b"type:")
        || name.starts_with(b"go:")
        || name.starts_with(b"go.shape.")
        || parser::old_special(name).is_some()
        || parser::is_old_type_hash(name)
    {
        return true;
    }
    if name.starts_with(b"$f32.")
        || name.starts_with(b"$f64.")
        || name.starts_with(b"$i32.")
        || name.starts_with(b"$i64.")
        || name.starts_with(b"$i128.")
    {
        return true;
    }
    if name.starts_with(b"?")
        || name.starts_with(b"$")
        || name.starts_with(b"_Z")
        || name.starts_with(b"_RN")
        || contains(name, b".llvm.")
        // Free Pascal puts these between a unit and what it declares.
        || contains(name, b"_$$_")
        || contains(name, b"$_$")
        // gfortran's submodules have a dot.
        || (name.starts_with(b"__") && contains(name, b"_MOD_"))
        || is_llvm_private(name)
    {
        return false;
    }
    if name.iter().any(u8::is_ascii_control) {
        return false;
    }

    // A Go name is either explicitly prefixed (handled above) or carries a
    // package separator: `.` for dotted paths or `·` for assembly names.
    // Rejecting everything else here is the cheap prefilter for the common
    // plain-C symbol (`memcpy`, `_start`, ...).
    if !name.contains(&b'.') && !contains(name, MIDDLE_DOT) {
        return false;
    }

    // `·` is Go's identifier separator, used by assembly and by the compiler
    // for `gclocals·<hash>` and `pkg.func·f`.
    if contains(name, MIDDLE_DOT) && name.iter().any(u8::is_ascii_alphanumeric) {
        return true;
    }

    // GCC and LLVM name a part or a copy of a C function `main.cold` or
    // `main.isra.0`. A Go function `cold` of a package `main` would look the same.
    let (base, suffix) = crate::parse::split_clone_suffix(name);
    if !suffix.is_empty() && !base.contains(&b'.') {
        return false;
    }

    let (package, local) = parser::split_package(name);
    if package.is_empty() || local.is_empty() {
        return false;
    }

    // Type strings inside generic arguments and dictionaries can contain
    // spaces (`interface {}`, `struct { x int }`); nothing else can. Only ASCII
    // whitespace is a separator here, so Unicode identifiers pass through.
    if name.iter().any(u8::is_ascii_whitespace)
        && !(name.starts_with(b"type.")
            || contains(name, b"go.shape.")
            || contains(name, b"..dict.")
            || local.contains(&b'['))
    {
        return false;
    }
    let old_pointer_type = package == b"type" && local.starts_with(b"*");
    if !old_pointer_type
        && !matches!(
            local.first(),
            Some(b'A'..=b'Z' | b'a'..=b'z' | b'_' | b'(' | b'[' | b'.' | 0x80..)
        )
    {
        return false;
    }

    // A `(` is either the receiver opener at the start of the local part or
    // part of a bracketed type string such as `F[go.shape.func()]`. Anything
    // else (`foo.bar(baz)`) is not a Go name.
    let mut depth = 0_usize;
    for (index, byte) in local.iter().enumerate() {
        match byte {
            b'(' if depth == 0 && index != 0 && local[index - 1] != b'.' => {
                return false;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    true
}

/// True when `haystack` contains `needle`.
fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    crate::parse::find(haystack, needle).is_some()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod budget_tests;
