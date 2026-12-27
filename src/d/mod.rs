//! Pure-Rust D ABI symbol demangling.
//!
//! D mangles a symbol as `_D QualifiedName Type` (or `_D QualifiedName Z` for
//! internal symbols) so that functions, variables, classes and templates are
//! link-time type safe. This backend parses that grammar on bytes and prints
//! the same spelling as `c++filt -s dlang`.
//!
//! No external demangler is used and there is no runtime dependency.
//!
//! # Supported forms
//!
//! - qualified names and nested functions
//!   (`_D3app5outerFiZ5innerMFNaNbNiNfiZi` -> `app.outer(int).inner(int)`);
//! - primitives, `const`/`immutable`/`shared`/`inout`/`__vector`, pointers,
//!   dynamic, static and associative arrays, function and delegate types,
//!   class/struct/enum/typedef/identifier types, tuples and `typeof(*null)`;
//! - function parameters (`in`, `out`, `ref`, `lazy`, and the `scope`/`return`
//!   markers in either encoded order), function attributes and calling
//!   conventions;
//! - templates `__T`/`__U`, including nested instances, type, value, symbol
//!   and externally mangled arguments, specialized (`H`) arguments and
//!   template symbol parameters;
//! - identifier and type back references (`Q` + base-26), including the
//!   back-referenced `M Q<ref>` function type of a nested function;
//! - value literals: integers, characters, booleans, reals, complex numbers,
//!   strings, arrays, associative arrays, struct literals and function
//!   symbols;
//! - compiler specials: `_Dmain`, `__ctor`, `__dtor`, `__postblitMFZ`,
//!   `__initZ`, `__vtblZ`, `__ClassZ`, `__InterfaceZ`, `__ModuleInfoZ` and
//!   `__moduleRefZ`;
//! - `TypeInfo_*` names, which the ABI encodes as ordinary identifiers.
//!
//! A Mach-O leading underscore (`__D...`) is accepted as well as `_D...`. An
//! LDC this-adjusting thunk (`_DThn<offset>_` followed by the symbol it thunks
//! to) is accepted and prints the wrapped name; see `refs/d.md` for the
//! provenance of that non-ABI wrapper. So is GDC's `_DTi<offset>` before a whole
//! symbol. What GCC or LLVM adds after a name (`.123`, `.cold`, `.part.0`) is printed
//! in parentheses.
//!
//! # Canonical output
//!
//! The printed text matches `c++filt -s dlang` for the supported grammar. A
//! function's encoded return type is not printed at symbol level, because the
//! parameter list is the useful signature; a function *type* prints its return
//! type (`int(int) function`). Names are decoded as text: valid UTF-8 is
//! written verbatim, invalid bytes as `\xNN`, and a backslash in identifier
//! text as `\\`.
//!
//! # Detection
//!
//! `is_d` parses the whole symbol, so `_D` followed by malformed or
//! unsupported syntax is not claimed. This keeps plain C identifiers that
//! merely start with `_D` out of the D backend.
//!
//! # Budgets
//!
//! Untrusted input stays bounded by `MAX_INPUT_LEN`,
//! `MAX_DEPTH`, `MAX_WORK`,
//! `MAX_NODES` and
//! the parser limits. Back references re-scan
//! earlier input, so work is metered separately from input length. Exceeding a
//! budget is an error, never a partial result.
//!
//! The input, depth, work and node limits are runtime-configurable.
//! [`crate::d::parse`] keeps the compiled-in defaults, and a
//! [`crate::Demangler`] passes the configured budget, clamped to the hard
//! ceilings of 16 MiB input, 1024 nesting levels, 64M work units and 1M
//! nodes. The four dimensions are independent: raising the input limit alone
//! keeps the default work allowance and the default node allowance, so a caller
//! that raises the input for a long symbol must raise [`crate::Budget::work`]
//! and [`crate::Budget::nodes`] as well when the parse needs more than they
//! allow.
//!
//! Printing is not a budget. The printer walks each node once and has no
//! output cap. The spelling is not linear in the input — an `immutable`
//! modifier prints ten bytes and a back reference re-parses an earlier part of
//! the symbol — so the parse charges back-reference expansion to the
//! `expansion_visits` and `expansion_bytes` gates instead.
//!
//! # Gaps
//!
//! - `X` externally mangled template arguments are printed verbatim; their
//!   payload is not demangled.
//! - Anonymous symbols (`0` components) are skipped; a symbol made only of
//!   anonymous components is rejected.
//! - A compiler special that prepends a phrase (`initializer for `, …) is only
//!   accepted as the final qualified-name component.
//! - The D ABI has no canonical demangler; `c++filt` is the generation-time
//!   oracle and its echo/placeholder output is recorded as an oracle gap in
//!   `refs/d.md`, not as coverage. The pinned corpus has no remaining gaps.

pub(crate) mod names;
mod node;
mod parser;
mod printer;

use crate::role::Sink;
use core::fmt;

use crate::arena::NodeId;
use crate::budget::{EffectiveBudget, Limit};
pub use node::{
    Attribute, CharWidth, ChildIter, Children, Convention, IntegerSuffix, Kind, Modifier, NodeData,
    NodeRef, ParameterKind, ParameterPrefix, Primitive, StringWidth, Variadic,
};
pub(crate) use node::{MAX_DEPTH, MAX_INPUT_LEN, MAX_NODES, MAX_WORK};
use node::{ParseLimits, Tree};
pub(crate) use node::{Pool, Storage};

/// A parsed D symbol.
///
/// Dropping it gives its memory back to the [`crate::Demangler`] that made it.
#[derive(Clone, Debug)]
pub struct Ast<'a> {
    tree: Tree<'a>,
    root: NodeId,
}

impl fmt::Display for Ast<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.print(f)
    }
}

impl Ast<'_> {
    /// Render the parsed symbol.
    pub(crate) fn print<W: Sink + ?Sized>(&self, out: &mut W) -> fmt::Result {
        printer::print(self.root(), out)
    }
}

impl Ast<'_> {
    /// The root node.
    #[must_use]
    pub const fn root(&self) -> NodeRef<'_> {
        NodeRef {
            tree: &self.tree,
            id: self.root,
        }
    }

    /// The scheme this tree was parsed from: always [`crate::Scheme::D`].
    #[must_use]
    pub const fn scheme(&self) -> crate::Scheme {
        crate::Scheme::D
    }
}

/// Parse a D symbol from UTF-8.
///
/// `budget` overrides the compiled-in limits per dimension, exactly as on a
/// [`Demangler`](crate::Demangler): [`Budget::default`](crate::Budget::default)
/// keeps them, and every value is clamped to
/// [`Scheme::hard_budget`](crate::Scheme::hard_budget).
///
/// # Errors
///
/// Returns [`ParseErrorKind::Invalid`](crate::ParseErrorKind::Invalid) when the symbol does not match the D ABI
/// grammar, a [`ParseErrorKind::Budget`](crate::ParseErrorKind::Budget) error of kind [`BudgetKind::ParseDepth`](crate::BudgetKind::ParseDepth) when nesting exceeds
/// `MAX_DEPTH`, and [`ParseErrorKind::Budget`](crate::ParseErrorKind::Budget) when an input, work or
/// node budget is exceeded.
pub fn parse(symbol: &[u8], budget: crate::Budget) -> Result<Ast<'_>, crate::ParseError> {
    parse_bytes_with_budget(symbol, budget.effective(crate::Scheme::D))
}

/// The budget the public entry point starts from.
///
/// [`parse`] uses it, so it keeps exactly the compiled-in limits; a
/// [`crate::Demangler`] resolves its configured [`crate::Budget`] for
/// [`Scheme::D`](crate::Scheme::D) instead.
pub(crate) const DEFAULT_BUDGET: EffectiveBudget = EffectiveBudget {
    input_bytes: Some(Limit::Bounded(MAX_INPUT_LEN)),
    parse_depth: Some(Limit::Bounded(MAX_DEPTH)),
    work: Some(Limit::Bounded(MAX_WORK)),
    nodes: Some(Limit::Bounded(MAX_NODES)),
    // The policy-table expansion gates; no parser reads them yet.
    expansion_visits: Some(Limit::Bounded(1 << 18)),
    expansion_bytes: Some(Limit::Bounded(1 << 18)),
};

/// Parse a D symbol with one scheme's resolved budget.
///
/// The public [`parse`] wraps this with [`DEFAULT_BUDGET`]; a
/// [`crate::Demangler`] passes
/// [`Demangler::effective_budget`](crate::Demangler::effective_budget) for
/// [`Scheme::D`](crate::Scheme::D), so a caller's overrides reach the parser.
/// Every dimension is clamped to this module's hard ceiling and the input,
/// depth, work and node limits are independent of each other.
pub(crate) fn parse_bytes_with_budget(
    symbol: &[u8],
    budget: EffectiveBudget,
) -> Result<Ast<'_>, crate::ParseError> {
    parse_pooled(symbol, budget, None)
}

/// [`parse_bytes_with_budget`] in memory from `pool`, to which the tree returns
/// it.
pub(crate) fn parse_pooled<'a>(
    symbol: &'a [u8],
    budget: EffectiveBudget,
    pool: Option<&Pool>,
) -> Result<Ast<'a>, crate::ParseError> {
    parser::parse_bytes(
        crate::scheme::strip_decorations_bytes(symbol),
        ParseLimits::from_effective(budget),
        pool,
    )
}

/// True when `symbol` starts like a D ABI symbol, after an optional Mach-O
/// underscore. No other symbol parses.
pub(crate) fn has_prefix(symbol: &[u8]) -> bool {
    symbol.starts_with(b"_D") || symbol.starts_with(b"__D")
}

/// True when `symbol` is a complete D ABI symbol.
///
/// This parses the whole symbol, so a bare `_D` prefix, a truncated name or a
/// grammar production this backend rejects is not claimed.
///
/// Detection classifies with the configured budget when it can; a
/// [`crate::Demangler`] re-parses the retained bytes with the configured
/// budget instead of reusing this tree.
#[must_use]
pub fn is_d(symbol: &[u8]) -> bool {
    parse_bytes_with_budget(symbol, DEFAULT_BUDGET).is_ok()
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod budget_tests;

#[cfg(test)]
mod tree_tests;
