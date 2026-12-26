//! Names for the backends whose symbols are a flat list of names.
//!
//! Their trees hold each name as symbol bytes, so one walk serves all of them:
//! a symbol's own name, the name directly around it, a list of scopes and an
//! outermost scope that may be a dotted path.

use core::fmt;

use crate::parse::{Escape, write_escaped};

/// Writes one name's bytes with the scheme's own escapes decoded.
pub type Write = fn(&mut fmt::Formatter<'_>, &[u8]) -> fmt::Result;

/// A scheme's own escapes inside a name.
#[derive(Debug, Clone, Copy)]
pub struct Escapes {
    /// The byte every escape starts with.
    pub(crate) marker: u8,
    pub(crate) write: Write,
}

/// A tree some of whose parts are scopes.
#[cfg(any(feature = "ada", feature = "delphi"))]
pub trait Scopes: fmt::Debug + Send + Sync + core::panic::RefUnwindSafe {
    /// The text of the part at `index`.
    fn scope(&self, index: usize) -> &[u8];
}

/// One name.
#[derive(Debug, Clone, Copy)]
pub struct Name<'d> {
    text: Text<'d>,
    args: bool,
}

/// How a name is spelled.
#[derive(Debug, Clone, Copy)]
enum Text<'d> {
    /// Symbol bytes, with their text when they are valid UTF-8.
    Plain(&'d [u8], Option<&'d str>),
    /// Symbol bytes with escapes to decode.
    Escaped(&'d [u8], Write),
    /// A compiler's word and a number, such as `func1`.
    #[cfg(feature = "go")]
    Numbered(&'static str, &'d [u8]),
}

impl<'d> Name<'d> {
    pub(crate) fn new(bytes: &'d [u8], args: bool, escapes: Option<Escapes>) -> Self {
        let text = match escapes {
            Some(escapes) if bytes.contains(&escapes.marker) => Text::Escaped(bytes, escapes.write),
            _ => Text::Plain(bytes, core::str::from_utf8(bytes).ok()),
        };
        Self { text, args }
    }

    #[cfg(feature = "go")]
    pub(crate) const fn numbered(word: &'static str, number: &'d [u8]) -> Self {
        Self {
            text: Text::Numbered(word, number),
            args: false,
        }
    }

    pub(crate) const fn as_str(&self) -> Option<&'d str> {
        if let Text::Plain(_, text) = self.text {
            text
        } else {
            None
        }
    }

    pub(crate) const fn has_args(&self) -> bool {
        self.args
    }
}

impl fmt::Display for Name<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.text {
            Text::Plain(bytes, _) => write_escaped(f, bytes, Escape::Identifier),
            Text::Escaped(bytes, write) => write(f, bytes),
            #[cfg(feature = "go")]
            Text::Numbered(word, number) => {
                f.write_str(word)?;
                write_escaped(f, number, Escape::Identifier)
            }
        }
    }
}

#[cfg(any(
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]
/// A symbol's names, innermost first. An empty name is no name.
#[derive(Debug, Clone, Default)]
pub struct Names<'d> {
    /// The symbol's own name.
    pub(crate) own: &'d [u8],
    /// The own name carries generic arguments.
    pub(crate) args: bool,
    /// The name directly around it.
    pub(crate) near: &'d [u8],
    /// Further scopes: a tree, and the range of its parts they are, outermost
    /// first.
    #[cfg(any(feature = "ada", feature = "delphi"))]
    pub(crate) scopes: Option<(&'d dyn Scopes, core::ops::Range<usize>)>,
    /// The outermost scope.
    pub(crate) outer: &'d [u8],
    /// The bytes that separate names in `outer`; none when it is one name. One
    /// that also starts an escape separates nothing before a digit.
    pub(crate) separators: &'static [u8],
    pub(crate) escapes: Option<Escapes>,
}

#[cfg(any(
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]
impl<'d> Names<'d> {
    /// The next name outwards.
    pub(crate) fn next(&mut self) -> Option<Name<'d>> {
        let args = core::mem::take(&mut self.args);
        let mut name = core::mem::take(&mut self.own);
        if name.is_empty() {
            name = core::mem::take(&mut self.near);
        }
        while name.is_empty() {
            #[cfg(any(feature = "ada", feature = "delphi"))]
            if let Some((tree, range)) = &mut self.scopes
                && let Some(index) = range.next_back()
            {
                name = tree.scope(index);
                continue;
            }
            if self.outer.is_empty() {
                return None;
            }
            name = self.last_segment();
        }
        Some(Name::new(name, args, self.escapes))
    }

    /// Take the last name off `outer`.
    fn last_segment(&mut self) -> &'d [u8] {
        let path = self.outer;
        let escape = self.escapes.map(|escapes| escapes.marker);
        let separator = (0..path.len()).rev().find(|&at| {
            self.separators.contains(&path[at])
                && (escape != Some(path[at]) || !path.get(at + 1).is_some_and(u8::is_ascii_digit))
        });
        let (rest, name) =
            separator.map_or((&path[..0], path), |at| (&path[..at], &path[at + 1..]));
        self.outer = rest;
        name
    }
}
