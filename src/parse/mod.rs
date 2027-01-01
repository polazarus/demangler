//! Shared raw-byte cursor, budget, search and escape layer.
//!
//! Every byte-native backend parses through these primitives:
//!
//! - [`Cursor`] reads a bounded byte slice, tracks offsets and spans, and
//!   restores position and depth through [`Checkpoint`];
//! - [`Limits`] and [`State`] charge the input, depth and work budgets that
//!   keep untrusted symbol names bounded (AST node budgets stay with the
//!   building backend);
//! - [`find`] and [`rfind`] locate a marker inside a byte slice;
//! - [`split_clone_suffix`] splits off what GCC and LLVM add to the name of a copy or
//!   part of a function, the same way for every scheme;
//! - [`Children`] stores one or two AST children without allocating;
//! - [`text`] and [`owned`] turn identifier or payload bytes into the node
//!   text a printer writes, escaping them under an explicit [`Escape`] policy;
//! - [`write_escaped`] renders those bytes reversibly (`\\` for a literal
//!   backslash, `\xNN` for an invalid byte);
//! - [`LimitedWriter`] is a test-only sink for asserting output bounds;
//! - [`Fail`] says with its [`FailMode`] whether another production may still match
//!   (`Backtrack`) or not (`Cut`).
//!
//! Backends keep their own grammar, public error enum, error mapping and
//! printer; only the cursor, budgets, search, text, escaping and output cap are
//! shared.
//!
//! `write_escaped` is compiled even when every backend feature is disabled
//! because [`crate::Demangled`] renders raw identifier bytes through it. The
//! core-only and single-backend builds therefore keep this module and allow
//! its unused items instead of gating the module away; the all-features build
//! enforces the real inventory.

#![cfg_attr(
    not(all(
        feature = "cpp-itanium",
        feature = "cpp-msvc",
        feature = "cpp-gnu-v2",
        feature = "rust",
        feature = "swift",
        feature = "go",
        feature = "objc",
        feature = "kotlin-native",
        feature = "d",
        feature = "jni",
        feature = "ada",
        feature = "fortran",
        feature = "delphi",
        feature = "ocaml"
    )),
    allow(dead_code, unused_imports, reason = "each backend uses a part of it")
)]

mod clone;
mod cursor;
mod error;
mod escape;
#[cfg(test)]
mod output_tests;
#[cfg(any(feature = "rust", feature = "swift"))]
mod punycode;
mod search;
mod span;
// The text helpers need `alloc`, which the core-only build does not link; only
// the node-building backends below ask for them.
#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native"
))]
mod text;

pub use clone::{split_clone_suffix, write_clone_suffix};
pub use cursor::{Checkpoint, Cursor, Limits, State};
pub use error::{Fail, FailMode, PResult};
pub use escape::{Escape, write_escaped};
#[cfg(test)]
pub use output_tests::LimitedWriter;
#[cfg(any(feature = "rust", feature = "swift"))]
pub use punycode::decode_punycode;
pub use search::{find, has_byte, rfind};
pub use span::Span;
#[cfg(any(
    feature = "_cpp",
    feature = "swift",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native"
))]
pub use text::{owned, text};

#[cfg(test)]
mod tests;
