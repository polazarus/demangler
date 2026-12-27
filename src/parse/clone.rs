//! The suffixes that GCC and LLVM add to the name of a copy or part of a function.

use crate::role::{Role, Sink};
use core::fmt;

/// Suffixes that have no number, or may have one.
const BARE: [&[u8]; 3] = [b".cold", b".warm", b".localalias"];

/// Suffixes that always have a number.
const NUMBERED: [&[u8]; 4] = [b".part", b".isra", b".constprop", b".lto_priv"];

/// Split `symbol` into a name and the clone suffixes after it, such as `.cold`,
/// `.part.0` or `.constprop.0.isra.0`. The suffix is empty when there is none.
///
/// Only the suffixes known above are split off: a dot has other meanings in most
/// schemes. The name is never empty.
pub fn split_clone_suffix(symbol: &[u8]) -> (&[u8], &str) {
    let mut name = symbol;
    while let Some(rest) = strip_one(name)
        && !rest.is_empty()
    {
        name = rest;
    }
    let suffix = symbol.get(name.len()..).unwrap_or_default();
    // Every suffix is ASCII.
    core::str::from_utf8(suffix).map_or((symbol, ""), |suffix| (name, suffix))
}

/// `name` without its last clone suffix.
fn strip_one(name: &[u8]) -> Option<&[u8]> {
    let strip = |name: &'_ [u8], words: &[&[u8]]| {
        let word = words.iter().find(|word| name.ends_with(word))?;
        Some(name.len() - word.len())
    };
    let digits = name.iter().rev().take_while(|b| b.is_ascii_digit()).count();
    let end = if digits == 0 {
        strip(name, &BARE)?
    } else {
        let word = name.get(..name.len() - digits)?.strip_suffix(b".")?;
        strip(word, &NUMBERED).or_else(|| strip(word, &BARE))?
    };
    name.get(..end)
}

/// Write a clone suffix after a name as ` (.cold)`, or nothing when it is empty.
pub fn write_clone_suffix<W: Sink + ?Sized>(out: &mut W, suffix: &str) -> fmt::Result {
    if suffix.is_empty() {
        return Ok(());
    }
    out.with_role(Role::Suffix, |out| {
        out.write_str(" (")?;
        out.write_str(suffix)?;
        out.write_str(")")
    })
}
