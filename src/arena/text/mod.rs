//! Where the text of a node is.

#[cfg(any(feature = "_cpp", feature = "swift"))]
use alloc::string::String;
#[cfg(any(feature = "_cpp", feature = "swift"))]
use core::fmt::{self, Write as _};

use super::position;
#[cfg(any(feature = "_cpp", feature = "swift"))]
use super::{Storage, Tree};

/// Where a node's text is: in the symbol, or in the arena if the parser wrote it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    /// [`Self::NONE`] has the largest; else [`Self::GENERATED`] is set for text
    /// in the arena.
    start: u32,
    len: u32,
}

impl Place {
    /// The node has none.
    pub(crate) const NONE: Self = Self {
        start: u32::MAX,
        len: 0,
    };

    /// Far above any position: an input is at most 16 MiB, and the budgets keep
    /// the text a parser writes near it.
    const GENERATED: u32 = 1 << 31;

    /// Text of the symbol.
    pub(crate) fn symbol(start: usize, len: usize) -> Self {
        Self {
            start: position(start),
            len: position(len),
        }
    }

    /// Text the parser wrote into the arena.
    #[cfg(any(test, feature = "_cpp", feature = "rust", feature = "swift"))]
    pub(crate) fn generated(start: usize, len: usize) -> Self {
        Self {
            start: position(start) | Self::GENERATED,
            len: position(len),
        }
    }

    /// The length of the text, zero when there is none.
    #[cfg(any(feature = "_cpp", feature = "swift"))]
    pub(crate) const fn len(self) -> usize {
        self.len as usize
    }

    /// Two numbers, kept in the room of a text by a node that has none.
    #[cfg(feature = "swift")]
    pub(crate) const fn from_numbers([start, len]: [u32; 2]) -> Self {
        Self { start, len }
    }

    /// The numbers given to [`Self::from_numbers`].
    #[cfg(feature = "swift")]
    pub(crate) const fn numbers(self) -> [u32; 2] {
        [self.start, self.len]
    }

    /// The one of the two texts it is in, its start there and its length.
    #[inline]
    pub(crate) const fn find<'t, T: ?Sized>(
        self,
        symbol: &'t T,
        generated: &'t T,
    ) -> Option<(&'t T, usize, usize)> {
        if self.start == Self::NONE.start {
            return None;
        }
        let (text, start) = if self.start & Self::GENERATED == 0 {
            (symbol, self.start)
        } else {
            (generated, self.start & !Self::GENERATED)
        };
        Some((text, start as usize, self.len as usize))
    }
}

#[cfg(any(feature = "_cpp", feature = "swift"))]
impl<S: Storage<Text = String, Symbol = str>> Tree<'_, S> {
    /// Store `text`: where it is if that is in the symbol, else as a copy.
    pub(crate) fn store_str(&mut self, text: &str) -> Place {
        let symbol = self.symbol();
        let start = text.as_ptr().addr().wrapping_sub(symbol.as_ptr().addr());
        if start <= symbol.len() && text.len() <= symbol.len() - start {
            return Place::symbol(start, text.len());
        }
        let out = self.arena_mut().text_mut();
        let start = out.len();
        out.push_str(text);
        Place::generated(start, text.len())
    }

    /// Store what `text` writes.
    pub(crate) fn store_formatted(&mut self, text: fmt::Arguments<'_>) -> Place {
        let out = self.arena_mut().text_mut();
        let start = out.len();
        // A `String` never fails to grow.
        let _ = out.write_fmt(text);
        Place::generated(start, out.len() - start)
    }

    /// The text at `place`.
    pub(crate) fn text_at(&self, place: Place) -> Option<&str> {
        let (text, start, len) = place.find(self.symbol(), self.arena().text().as_str())?;
        text.get(start..start + len)
    }
}

#[cfg(test)]
mod tests;
