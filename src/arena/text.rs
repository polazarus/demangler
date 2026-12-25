//! Node text of the backends whose text is UTF-8.

use alloc::string::String;
use core::fmt::{self, Write as _};

use super::{Range, Storage, Tree};

/// Where a node's text is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The node has none.
    None,
    /// In the symbol.
    Symbol,
    /// In the arena, where the parser wrote it.
    Generated,
}

impl<S: Storage<Text = String, Symbol = str>> Tree<'_, S> {
    /// Store `text`: where it is if that is in the symbol, else as a copy.
    pub(crate) fn store_str(&mut self, text: &str) -> (Source, Range) {
        let symbol = self.symbol();
        let start = text.as_ptr().addr().wrapping_sub(symbol.as_ptr().addr());
        if start <= symbol.len() && text.len() <= symbol.len() - start {
            return (Source::Symbol, Range::new(start, text.len()));
        }
        let out = self.arena_mut().text_mut();
        let start = out.len();
        out.push_str(text);
        (Source::Generated, Range::new(start, text.len()))
    }

    /// Store what `text` writes.
    pub(crate) fn store_formatted(&mut self, text: fmt::Arguments<'_>) -> (Source, Range) {
        let out = self.arena_mut().text_mut();
        let start = out.len();
        // A `String` never fails to grow.
        let _ = out.write_fmt(text);
        (Source::Generated, Range::new(start, out.len() - start))
    }

    /// The text stored at `range` of `source`.
    pub(crate) fn text_at(&self, source: Source, range: Range) -> Option<&str> {
        match source {
            Source::None => None,
            Source::Symbol => self.symbol().get(range.bounds()),
            Source::Generated => self.arena().text().get(range.bounds()),
        }
    }
}
