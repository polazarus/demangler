//! Pure-Rust rustc symbol demangling.
//!
//! Both rustc encodings are parsed into one inspectable tree:
//!
//! - **legacy** `_ZN...E` (also `ZN`, `__ZN`): length-prefixed path elements
//!   with `$`-escapes and a trailing hash;
//! - **v0** `_R...` (also `R`, `__R`): the RFC 2603 grammar, including
//!   backrefs.
//!
//! [`crate::rust::parse`] is strict: it returns a [`crate::ParseError`] for anything the in-tree
//! parser cannot represent, and checks the tree against the printer envelope
//! (expanded visits and depth).
//! Symbols are read as bytes through the crate's shared cursor, so lengths and
//! backrefs are byte offsets and an identifier may hold bytes that are not
//! UTF-8. Text that is not UTF-8 is escaped as `\xNN` by the printer instead of
//! rejecting the symbol; valid UTF-8 prints verbatim. Every input the reference
//! decoder `rustc_demangle` accepts still demangles to the same text.
//!
//! Reference: `refs/rust/` (vendored, pinned upstream commits), documented in
//! `refs/rust.md`. The printer follows `rustc-demangle` byte for byte, because
//! that crate — not the RFC — defines the demangled text.
//!
//! # Inspecting a tree
//!
//! [`crate::rust::Ast`] exposes the encoding, the mangling prefix, the vendor suffix and a
//! graph read through [`crate::rust::NodeRef`] handles. Backrefs share nodes, so the graph is
//! a DAG. A result returns its memory to the [`crate::Demangler`] that made it.
//!
//! # Budgets
//!
//! Untrusted input stays bounded by four parser dimensions — input bytes,
//! nesting depth, work units and allocated nodes — that a
//! [`crate::Budget`] may lower or raise within the scheme's hard ceiling. The
//! public [`crate::rust::parse`] keeps the compiled-in defaults
//! (`MAX_INPUT_LEN`, `MAX_DEPTH`, `MAX_WORK` and
//! `MAX_NODES`); a [`crate::Demangler`] resolves its configured budget
//! for [`crate::Scheme::RustLegacy`] or [`crate::Scheme::RustV0`] and passes the clamped
//! values to the parser. Exceeding a parse budget is an error, never a partial
//! tree.
//!
//! Two further dimensions are parse-time expansion gates. A v0 backref makes
//! the graph a DAG, so one node can be printed once per reference: the parser
//! charges every expanded visit and a conservative upper bound on the rendered
//! bytes once the graph is built, and rejects a tree that exceeds the
//! resolved `expansion_visits` or `expansion_bytes` gate. The defaults are
//! 4,000,000 visits and 1 MiB; a [`crate::Budget`] may lower or raise them
//! within the scheme's hard ceiling.
//!
//! Printing is not a budget. The printer has no depth, visit or output limit,
//! so a parser-built [`crate::rust::Ast`] always prints completely into a working sink; the
//! expansion gates and the caller's sink are the only output bounds. The one
//! fixed limit is the AST printability ceiling: `parse` rejects a tree whose
//! structural print depth exceeds 512, which is deeper than the recursive
//! printer can safely descend. That is a parser-side stack bound, not a
//! printer cap and not a [`crate::Budget`] dimension.
//!
//! # Splat marker
//!
//! The unstable `w` splat marker is accepted and printed as
//! `#[rustc_splat] `, the spelling of the pinned reference decoder. The
//! locked `rustc-demangle` 0.1.28 still prints `#[splat] `; the corpus gate
//! normalizes that one documented divergence rather than rewriting the
//! expectations.

mod arena;
mod legacy;
pub(crate) mod names;
mod node;
mod printer;
mod v0;

use crate::{BudgetKind, ParseError, ParseErrorKind};
use core::fmt;

use crate::arena::NodeId;
use crate::budget::{EffectiveBudget, Limit};
use arena::{Arena, Scratch, Tree};
use node::ParserLimits;

/// Memory kept from one Rust symbol to the next.
pub(crate) type Pool = crate::arena::Pool<arena::Rust>;

pub(crate) use arena::Rust as Storage;
pub use arena::{ChildIter, Children};
pub use node::{
    AdtConstKind, ConstValueKind, ImplKind, Kind, Namespace, NodeData, NodeRef, PatternKind, Span,
};
pub(crate) use node::{MAX_DEPTH, MAX_INPUT_LEN, MAX_NODES, MAX_WORK};
pub(crate) use printer::Form;

/// Which rustc mangling encoding a symbol uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Encoding {
    /// Legacy `_ZN...E`: length-prefixed path elements and a trailing hash.
    Legacy,
    /// v0 `_R...`: the RFC 2603 grammar.
    V0,
}

/// A parsed rustc symbol with a read-only node graph.
///
/// The tree is retained and can be printed more than once, but every
/// `Display` call re-renders it; cache the rendered text if it is printed
/// repeatedly. Dropping it gives its memory back to the [`crate::Demangler`] that
/// made it. Parsing rejects a
/// tree the recursive printer cannot safely descend into, so every `Ast`
/// prints completely; the printer itself has no depth, visit or output limit.
#[derive(Clone)]
pub struct Ast<'a> {
    encoding: Encoding,
    prefix: &'a str,
    suffix: &'a str,
    tree: Tree<'a>,
    root: NodeId,
    instantiating_crate: Option<NodeId>,
}

impl<'a> Ast<'a> {
    /// The Rust scheme the symbol used: [`crate::Scheme::RustLegacy`] or
    /// [`crate::Scheme::RustV0`].
    #[must_use]
    pub const fn scheme(&self) -> crate::Scheme {
        crate::scheme::scheme_for_rust_encoding(self.encoding())
    }

    /// The encoding behind [`Self::scheme`].
    #[must_use]
    pub(crate) const fn encoding(&self) -> Encoding {
        self.encoding
    }

    /// The mangling prefix, one of `_ZN`, `ZN`, `__ZN`, `_R`, `R`, `__R`.
    #[must_use]
    pub const fn prefix(&self) -> &'a str {
        self.prefix
    }

    /// The vendor suffix printed verbatim after the demangled text.
    ///
    /// Empty for most symbols. A ThinLTO `.llvm.<hex>` suffix is stripped
    /// before parsing and is therefore not reported here, matching
    /// `rustc-demangle`, which drops it from the output.
    #[must_use]
    pub const fn suffix(&self) -> &'a str {
        self.suffix
    }

    /// The root of the tree: the demangled path, or the legacy path.
    #[must_use]
    pub const fn root(&self) -> NodeRef<'_> {
        self.tree.node(self.root)
    }

    /// What printing the tree costs at most.
    #[cfg(test)]
    pub(super) fn envelope(&self) -> node::Envelope {
        self.tree.envelope(self.root, &mut Scratch::default())
    }

    /// The v0 instantiating crate, when the symbol carries one.
    ///
    /// It is parsed for validation and never printed, so it is exposed
    /// separately from [`Ast::root`].
    #[must_use]
    pub fn instantiating_crate(&self) -> Option<NodeRef<'_>> {
        self.instantiating_crate.map(|id| self.tree.node(id))
    }
}

impl fmt::Debug for Ast<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Ast")
            .field("encoding", &self.encoding)
            .field("prefix", &self.prefix)
            .field("suffix", &self.suffix)
            .field("root", &self.root())
            .field("instantiating_crate", &self.instantiating_crate())
            .finish()
    }
}

/// `{}` prints the full path; `{:#}` omits the crate hash, as
/// `rustc-demangle` does.
impl fmt::Display for Ast<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let form = if f.alternate() {
            Form::Compact
        } else {
            Form::Full
        };
        self.print_as(f, form)
    }
}

impl Ast<'_> {
    /// Write the full path into any sink.
    pub(crate) fn print<W: crate::role::Sink + ?Sized>(&self, out: &mut W) -> fmt::Result {
        self.print_as(out, Form::Full)
    }

    /// Write the path in one form into any sink.
    pub(crate) fn print_as<W: crate::role::Sink + ?Sized>(
        &self,
        out: &mut W,
        form: Form,
    ) -> fmt::Result {
        printer::print(self, out, form)
    }
}

/// The budget both rustc schemes start from.
///
/// The public [`parse`] entry points use it, so they keep exactly the
/// compiled-in limits; a [`crate::Demangler`] resolves its configured
/// [`crate::Budget`] per scheme instead.
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "the unit tests parse with the default budget")
)]
pub(crate) const DEFAULT_BUDGET: EffectiveBudget = EffectiveBudget {
    input_bytes: Some(Limit::Bounded(MAX_INPUT_LEN)),
    parse_depth: Some(Limit::Bounded(MAX_DEPTH as usize)),
    work: Some(Limit::Bounded(MAX_WORK)),
    nodes: Some(Limit::Bounded(MAX_NODES)),
    expansion_visits: Some(Limit::Bounded(node::DEFAULT_EXPANSION_VISITS)),
    expansion_bytes: Some(Limit::Bounded(node::DEFAULT_EXPANSION_BYTES)),
};

/// Parse `symbol` into a reusable tree with the compiled-in budget.
///
/// `budget` overrides the compiled-in limits per dimension, exactly as on a
/// [`Demangler`](crate::Demangler): [`Budget::default`](crate::Budget::default)
/// keeps them, and every value is clamped to
/// [`Scheme::hard_budget`](crate::Scheme::hard_budget).
///
/// # Errors
///
/// Returns [`ParseErrorKind::Invalid`] when the symbol matches neither encoding,
/// a [`ParseErrorKind::Budget`] error of kind [`BudgetKind::ParseDepth`] when it nests deeper than `MAX_DEPTH` and
/// [`ParseErrorKind::Budget`] when it exceeds the node, work, input,
/// expansion visit or expansion byte budget, or the fixed AST printability
/// limit. A tree the recursive printer cannot safely descend into is rejected
/// here, so every [`Ast`] prints completely.
pub fn parse(symbol: &[u8], budget: crate::Budget) -> Result<Ast<'_>, ParseError> {
    let scheme = if v0::prefix(symbol).is_some() {
        crate::Scheme::RustV0
    } else {
        crate::Scheme::RustLegacy
    };
    let symbol = crate::scheme::strip_linker_suffixes(symbol, scheme);
    parse_bytes_with_budget(symbol, budget.effective(scheme))
}

/// True when `symbol` is a Rust mangling this backend claims: a v0 `_R`
/// prefix, or a legacy `_ZN` path ending in the `17h<16 hex>` crate hash.
///
/// A legacy path without the hash is Itanium C++ as far as detection is
/// concerned, so it is not claimed here.
#[must_use]
pub fn is_rust(symbol: &[u8]) -> bool {
    is_v0_prefix_bytes(symbol) || is_legacy_hash_bytes(symbol)
}

/// True for the start of a rustc v0 symbol: `_R` and the start of a path.
///
/// C libraries also have names with `_R`, such as `__RML_close_factory`, so the tags
/// of the path are checked up to the first name.
#[must_use]
pub(crate) fn is_v0_prefix_bytes(symbol: &[u8]) -> bool {
    let Some(mut rest) = symbol
        .strip_prefix(b"_R")
        .or_else(|| symbol.strip_prefix(b"__R"))
    else {
        return false;
    };
    if rest.is_empty() {
        return false;
    }
    // The path in an implementation can have a disambiguator before its tag.
    while let [tag @ (b'M' | b'X' | b'I'), path @ ..] = rest {
        rest = path;
        if *tag != b'I' && rest.first() == Some(&b's') {
            return true;
        }
    }
    // An encoding version, or a path that ends early, is for the parser to reject.
    matches!(rest, [] | [b'0'..=b'9' | b'C' | b'N' | b'Y' | b'B', ..])
}

/// True when `symbol` has a prefix of `scheme`, a Rust one.
pub(crate) fn may_be(symbol: &[u8], scheme: crate::Scheme) -> bool {
    if scheme == crate::Scheme::RustV0 {
        v0::prefix(symbol).is_some()
    } else {
        legacy::prefix(symbol).is_some()
    }
}

/// True for a legacy rustc byte symbol with a trailing crate hash, which a clone
/// suffix such as `.cold` may follow.
#[must_use]
pub(crate) fn is_legacy_hash_bytes(symbol: &[u8]) -> bool {
    let (symbol, _) = crate::parse::split_clone_suffix(symbol);
    let inner = symbol
        .strip_prefix(b"__ZN")
        .or_else(|| symbol.strip_prefix(b"_ZN"))
        .or_else(|| symbol.strip_prefix(b"ZN"));
    let Some(inner) = inner else {
        return false;
    };
    let Some(path) = inner.strip_suffix(b"E") else {
        return false;
    };
    let Some(hash) = path.get(path.len().saturating_sub(19)..) else {
        return false;
    };
    hash.strip_prefix(b"17h")
        .is_some_and(|digits| digits.len() == 16 && digits.iter().all(u8::is_ascii_hexdigit))
}

/// Parse a raw symbol byte string with one scheme's resolved budget.
///
/// The public [`parse`] wraps this with [`DEFAULT_BUDGET`]; a
/// [`crate::Demangler`] passes [`crate::Demangler::effective_budget`] for the
/// scheme it dispatches, so a caller's overrides reach both encodings.
/// Lengths and backrefs are byte offsets, and text that is not UTF-8 is
/// escaped by the printer, never rejected or replaced.
///
/// The budget's parser dimensions are clamped to this module's hard ceilings:
/// raising them never unbound an allocation or a recursive descent. Printing is
/// not part of the budget, so the printer has no limit; the two expansion gates
/// and the fixed AST printability ceiling are checked here, after the tree is
/// built, so an accepted tree always prints completely.
pub(crate) fn parse_bytes_with_budget(
    symbol: &[u8],
    budget: EffectiveBudget,
) -> Result<Ast<'_>, ParseError> {
    parse_with_scratch(symbol, budget, None, &mut Scratch::default())
}

/// [`parse_bytes_with_budget`] in memory from `pool`, to which the tree returns
/// it.
pub(crate) fn parse_pooled<'a>(
    symbol: &'a [u8],
    budget: EffectiveBudget,
    pool: Option<&Pool>,
) -> Result<Ast<'a>, ParseError> {
    let mut loan = crate::arena::Loan::new(pool);
    parse_with_scratch(symbol, budget, pool, &mut loan.scratch)
}

/// The parse behind both entry points.
fn parse_with_scratch<'a>(
    symbol: &'a [u8],
    budget: EffectiveBudget,
    pool: Option<&Pool>,
    scratch: &mut Scratch,
) -> Result<Ast<'a>, ParseError> {
    let limits = ParserLimits::from_effective(budget, v0::prefix(symbol).is_some());
    if symbol.len() > limits.input {
        return Err(ParseError::budget(BudgetKind::Input));
    }

    // ThinLTO renames internal symbols; the shared decoration stripper removes
    // those endings before parsing and never prints them back.
    let stripped = crate::scheme::strip_thin_lto_bytes(symbol);
    let mut tree = Tree::new(stripped, pool);
    let parsed = parse_symbol(stripped, limits, tree.arena_mut(), scratch)?;
    let suffix_bytes = stripped.get(parsed.end()..).unwrap_or(&[]);
    if !suffix_bytes.is_empty()
        && (!suffix_bytes.starts_with(b".") || !is_symbol_like(suffix_bytes))
    {
        return Err(ParseError::invalid_at(parsed.end()));
    }
    // `is_symbol_like` only accepts ASCII, so the suffix is valid UTF-8.
    let suffix =
        core::str::from_utf8(suffix_bytes).map_err(|_| ParseError::invalid_at(parsed.end()))?;

    let (encoding, prefix, root, instantiating_crate) = match parsed {
        Parsed::Legacy { prefix, root, .. } => (Encoding::Legacy, prefix, root, None),
        Parsed::V0 {
            prefix,
            root,
            instantiating_crate,
            ..
        } => (Encoding::V0, prefix, root, instantiating_crate),
    };
    // The printer has no caps, so the parser is the only place that can reject
    // a tree it could not render: the two expansion gates bound a DAG's
    // expanded output and the fixed ceiling bounds the printer's recursion.
    let envelope = tree.envelope(root, scratch);
    if envelope.visits > limits.expansion_visits {
        return Err(ParseError::budget(BudgetKind::ExpansionVisits));
    }
    if envelope.bytes > limits.expansion_bytes {
        return Err(ParseError::budget(BudgetKind::ExpansionBytes));
    }
    if envelope.depth > node::MAX_PRINT_DEPTH {
        return Err(ParseError::budget(BudgetKind::ParseDepth));
    }
    Ok(Ast {
        encoding,
        prefix,
        suffix,
        tree,
        root,
        instantiating_crate,
    })
}

/// A successful parse of one encoding, before the suffix rule is applied.
enum Parsed {
    Legacy {
        prefix: &'static str,
        root: NodeId,
        end: usize,
    },
    V0 {
        prefix: &'static str,
        root: NodeId,
        instantiating_crate: Option<NodeId>,
        end: usize,
    },
}

impl Parsed {
    /// Byte offset just past the mangled path.
    const fn end(&self) -> usize {
        match self {
            Self::Legacy { end, .. } | Self::V0 { end, .. } => *end,
        }
    }
}

/// Try the legacy front-end, then the v0 one, like `rustc-demangle` does.
fn parse_symbol(
    symbol: &[u8],
    limits: ParserLimits,
    arena: &mut Arena,
    scratch: &mut Scratch,
) -> Result<Parsed, ParseError> {
    let mut budget_error = None;
    let mut legacy_error = None;
    if let Some((prefix_len, prefix)) = legacy::prefix(symbol) {
        match legacy::parse(symbol, prefix_len, limits, arena, scratch) {
            Ok((root, end)) => {
                return Ok(Parsed::Legacy { prefix, root, end });
            }
            // Legacy is iterative, so the only recoverable failure is a budget
            // one: report it instead of retrying the v0 grammar.
            Err(error) if error.budget_kind().is_none() => legacy_error = Some(error),
            Err(error) => budget_error = Some(error),
        }
    }

    let Some((prefix_len, prefix)) = v0::prefix(symbol) else {
        return Err(budget_error
            .or(legacy_error)
            .unwrap_or(ParseError::new(ParseErrorKind::NotThisScheme)));
    };
    match v0::parse(symbol, prefix_len, limits, arena, scratch) {
        Ok(parsed) => Ok(Parsed::V0 {
            prefix,
            root: parsed.root,
            instantiating_crate: parsed.instantiating_crate,
            end: parsed.end,
        }),
        Err(error) => Err(budget_error.unwrap_or(error)),
    }
}

/// True when every byte is ASCII alphanumeric or ASCII punctuation.
fn is_symbol_like(text: &[u8]) -> bool {
    text.iter()
        .all(|&byte| byte.is_ascii_alphanumeric() || byte.is_ascii_punctuation())
}

#[cfg(test)]
mod tests;
