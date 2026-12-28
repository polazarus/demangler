//! Colours of the parts of a name.

use std::borrow::Cow;
use std::fmt::{self, Write as _};
use std::io::{self, Write};

use demangler::{Demangled, Role};

/// What a piece of text is, which decides its colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Paint {
    /// Text without a colour.
    Plain,
    /// The symbol's own name.
    Name,
    /// A namespace, module or class.
    Scope,
    /// A type of the language.
    Type,
    /// A qualifier, a pointer, a calling convention.
    Qualifier,
    /// A reference to an earlier part of the name.
    Reference,
    /// What a compiler or linker added.
    Suffix,
    /// A prefix, an end mark, a length.
    Dim,
}

impl Paint {
    /// The terminal sequence that starts the colour.
    const fn start(self) -> &'static str {
        match self {
            Self::Plain => "",
            Self::Name => "\x1b[1;33m",
            Self::Scope => "\x1b[36m",
            Self::Type => "\x1b[32m",
            Self::Qualifier => "\x1b[35m",
            Self::Reference => "\x1b[4;34m",
            Self::Suffix => "\x1b[31m",
            Self::Dim => "\x1b[2m",
        }
    }
}

impl From<Role> for Paint {
    fn from(role: Role) -> Self {
        match role {
            Role::Name => Self::Name,
            Role::Scope => Self::Scope,
            Role::Type => Self::Type,
            Role::Qualifier => Self::Qualifier,
            Role::Suffix => Self::Suffix,
            _ => Self::Plain,
        }
    }
}

/// Write `text` in the colour of `paint`, if `color` is on.
pub fn write_painted(
    out: &mut (impl Write + ?Sized),
    color: bool,
    paint: Paint,
    text: &str,
) -> io::Result<()> {
    if !color || paint == Paint::Plain || text.is_empty() {
        return out.write_all(text.as_bytes());
    }
    write!(out, "{}{text}\x1b[0m", paint.start())
}

/// Write the demangled text, in colours if `color` is on.
///
/// Its bytes are those of the library, for another program to read.
pub fn write_demangled(
    out: &mut (impl Write + ?Sized),
    color: bool,
    demangled: &Demangled<'_>,
) -> io::Result<()> {
    if color {
        write_parts(out, color, demangled, |text| Cow::Borrowed(text))
    } else {
        write!(out, "{demangled}")
    }
}

/// Write the demangled text on one line that a terminal can show.
pub fn write_shown(
    out: &mut (impl Write + ?Sized),
    color: bool,
    demangled: &Demangled<'_>,
) -> io::Result<()> {
    write_parts(out, color, demangled, |text| {
        if text.contains(char::is_control) {
            Cow::Owned(escaped(text.as_bytes()))
        } else {
            Cow::Borrowed(text)
        }
    })
}

/// `bytes` as text on one line: what cannot be printed is escaped.
pub fn escaped(bytes: &[u8]) -> String {
    let mut text = String::with_capacity(bytes.len());
    for chunk in bytes.utf8_chunks() {
        for ch in chunk.valid().chars() {
            if ch.is_control() {
                text.extend(ch.escape_default());
            } else {
                text.push(ch);
            }
        }
        for byte in chunk.invalid() {
            let _ = write!(text, "\\x{byte:02x}");
        }
    }
    text
}

/// Write each part of the demangled text, as `show` gives it.
fn write_parts(
    out: &mut (impl Write + ?Sized),
    color: bool,
    demangled: &Demangled<'_>,
    show: impl Fn(&str) -> Cow<'_, str>,
) -> io::Result<()> {
    let mut current = Paint::Plain;
    let mut result = Ok(());
    let printed = demangled.write_parts(&mut |role, text| {
        let paint = if color {
            Paint::from(role)
        } else {
            Paint::Plain
        };
        if paint != current {
            if current != Paint::Plain {
                result = out.write_all(b"\x1b[0m");
            }
            if result.is_ok() {
                result = out.write_all(paint.start().as_bytes());
            }
            current = paint;
        }
        if result.is_ok() {
            result = out.write_all(show(text).as_bytes());
        }
        if result.is_ok() {
            Ok(())
        } else {
            Err(fmt::Error)
        }
    });
    result?;
    printed.map_err(|_| io::Error::other("the name cannot be printed"))?;
    if current != Paint::Plain {
        out.write_all(b"\x1b[0m")?;
    }
    Ok(())
}
