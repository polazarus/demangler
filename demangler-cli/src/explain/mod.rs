//! What each piece of a mangled name means.

mod cpp;
mod pieces;
mod rust;
mod tree;

use std::io::{self, Write};

use demangler::{AstRef, Demangled, Error, Scheme, SymbolKind};

use crate::color::{Paint, escaped, write_painted, write_shown};
use crate::options::Reader;
use pieces::Piece;

/// The longest name that is explained.
const LONGEST: usize = 1 << 14;

/// The deepest nesting that the table shows.
const DEEPEST: usize = 24;

/// The widest piece that the meanings in the table are aligned with.
const WIDEST: usize = 40;

/// How to print an explanation.
#[derive(Debug, Clone, Copy)]
pub struct Style {
    /// True to use colours.
    pub color: bool,
    /// The number of columns.
    pub width: usize,
}

/// Explain `symbol`.
pub fn run(
    out: &mut (impl Write + ?Sized),
    reader: &Reader,
    style: Style,
    symbol: &[u8],
) -> io::Result<()> {
    let whole = symbol;
    // The underscore to ignore is not in the pieces.
    let symbol = reader.stripped(symbol);
    let result = match reader.demangle(whole) {
        None => return writeln!(out, "  {}\n  not demangled", escaped(whole)),
        Some(Ok(result)) => result,
        Some(Err(error)) => return write_error(out, style, symbol, &error),
    };
    out.write_all(b"  ")?;
    write_shown(out, style.color, &result)?;
    write!(out, "\n  ")?;
    if matches!(result.scheme(), Scheme::C | Scheme::Unknown) {
        out.write_all(b"not a mangled name")?;
    } else {
        write!(out, "{}", result.scheme())?;
        if let Some(info) = result.symbol()
            && info.kind() != SymbolKind::Unspecified
        {
            write!(out, ", {}", words(&format!("{:?}", info.kind())))?;
        }
    }
    out.write_all(b"\n")?;
    if result.ast().is_none() {
        return Ok(());
    }
    out.write_all(b"\n")?;
    if symbol.len() > LONGEST {
        return writeln!(out, "  This name is too long to explain.");
    }
    match pieces(symbol, &result) {
        Some(pieces) => write_pieces(out, style, symbol, &pieces),
        None => tree::write(out, style, symbol, &result),
    }
}

/// The pieces of the name, if its tree tells where they are.
fn pieces(symbol: &[u8], demangled: &Demangled<'_>) -> Option<Vec<Piece>> {
    // The tree has positions in the name without what the linker added.
    let decorated = demangled
        .coff_decoration()
        .and_then(|decoration| offset_in(symbol, decoration.symbol()));
    let start = decorated.map_or(0, |range| range.0);
    let mut end = decorated.map_or(symbol.len(), |range| range.1);
    let version = demangled.version_suffix().unwrap_or_default().len();
    let lto = demangled.thin_lto_suffix().unwrap_or_default().len();
    end = end.checked_sub(version + lto).filter(|end| *end >= start)?;
    let name = symbol.get(start..end)?;

    let mut pieces = Vec::new();
    let mut add = |start: usize, end: usize, meaning: &str| {
        if start < end {
            pieces.push(Piece::new(start, end, meaning, Paint::Suffix));
        }
    };
    let imported = demangled
        .coff_decoration()
        .is_some_and(demangler::coff::Decoration::import);
    let before = if imported {
        "import from a DLL"
    } else {
        "added by the linker"
    };
    add(0, start, before);
    add(end, end + lto, "added by ThinLTO");
    add(end + lto, end + lto + version, "symbol version");
    add(end + lto + version, symbol.len(), "added by the linker");

    let found = match demangled.ast()? {
        AstRef::Cpp(ast) => cpp::pieces(name, ast, demangled.scheme())?,
        AstRef::Rust(ast) => rust::pieces(name, ast)?,
        _ => return None,
    };
    pieces.extend(found.into_iter().map(|piece| piece.moved(start)));
    pieces.sort_by_key(|piece| piece.start);
    Some(pieces)
}

/// Where `part`, a part of `whole`, is in it.
fn offset_in(whole: &[u8], part: &[u8]) -> Option<(usize, usize)> {
    let start = part.as_ptr().addr().checked_sub(whole.as_ptr().addr())?;
    let end = start.checked_add(part.len())?;
    (end <= whole.len()).then_some((start, end))
}

/// Write the pieces under the name, or in a table if there is no room.
fn write_pieces(
    out: &mut (impl Write + ?Sized),
    style: Style,
    symbol: &[u8],
    pieces: &[Piece],
) -> io::Result<()> {
    let meanings = pieces.iter().map(|piece| piece.meaning.chars().count());
    let width = symbol.len() + meanings.max().unwrap_or(0) + 4;
    let fits = width <= style.width && symbol.iter().all(u8::is_ascii_graphic);
    if fits {
        out.write_all(b"  ")?;
        for piece in pieces {
            write_piece(out, style, symbol, piece)?;
        }
        out.write_all(b"\n")?;
        for piece in pieces {
            write!(out, "  {:1$}", "", piece.start)?;
            write_piece(out, style, symbol, piece)?;
            write!(out, "{:1$}  ", "", symbol.len().saturating_sub(piece.end))?;
            write_painted(out, style.color, piece.paint, &piece.meaning)?;
            out.write_all(b"\n")?;
        }
        return Ok(());
    }
    let indent = |piece: &Piece| 2 * piece.level.min(DEEPEST);
    let width = pieces
        .iter()
        .map(|piece| indent(piece) + shown(symbol, piece).chars().count())
        .max()
        .unwrap_or(0)
        .min(WIDEST);
    for piece in pieces {
        write!(out, "{:>5}  {:2$}", piece.start, "", indent(piece))?;
        write_piece(out, style, symbol, piece)?;
        let used = indent(piece) + shown(symbol, piece).chars().count();
        write!(out, "{:1$}  ", "", width.saturating_sub(used))?;
        write_painted(out, style.color, piece.paint, &piece.meaning)?;
        out.write_all(b"\n")?;
    }
    Ok(())
}

/// The bytes of a piece, as text.
fn shown(symbol: &[u8], piece: &Piece) -> String {
    escaped(symbol.get(piece.start..piece.end).unwrap_or_default())
}

/// Write the bytes of a piece, with the length before a name dim.
fn write_piece(
    out: &mut (impl Write + ?Sized),
    style: Style,
    symbol: &[u8],
    piece: &Piece,
) -> io::Result<()> {
    let text = shown(symbol, piece);
    let digits = if matches!(piece.paint, Paint::Name | Paint::Scope) {
        text.bytes().take_while(u8::is_ascii_digit).count()
    } else {
        0
    };
    let (length, name) = text.split_at_checked(digits).unwrap_or(("", &text));
    write_painted(out, style.color, Paint::Dim, length)?;
    write_painted(out, style.color, piece.paint, name)
}

/// Point at the byte where the parser stopped.
fn write_error(
    out: &mut (impl Write + ?Sized),
    style: Style,
    symbol: &[u8],
    error: &Error,
) -> io::Result<()> {
    writeln!(out, "  {}", escaped(symbol))?;
    let at = if let Error::Parse { error, .. } = error {
        let start = demangler::coff::parse(symbol)
            .and_then(|decoration| offset_in(symbol, decoration.symbol()))
            .map_or(0, |range| range.0);
        error
            .offset()
            .map(|offset| start + offset)
            .filter(|at| *at <= symbol.len())
    } else {
        None
    };
    let column = at.map(|at| {
        escaped(symbol.get(..at).unwrap_or_default())
            .chars()
            .count()
    });
    match column {
        Some(column) => write!(out, "  {:column$}^ ", "")?,
        None => out.write_all(b"  ")?,
    }
    write_painted(out, style.color, Paint::Suffix, &error.to_string())?;
    out.write_all(b"\n")
}

/// `TemplateArgs` as `template args`.
fn words(name: &str) -> String {
    let mut words = String::with_capacity(name.len() + 4);
    for ch in name.chars() {
        if ch.is_ascii_uppercase() && !words.is_empty() {
            words.push(' ');
        }
        words.push(ch.to_ascii_lowercase());
    }
    words
}

/// `1st`, `2nd`, `3rd`, `4th`.
fn ordinal(number: usize) -> String {
    let end = match (number % 10, number % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{number}{end}")
}

#[cfg(test)]
mod tests;
