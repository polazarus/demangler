//! A filter that replaces the mangled names in any text.

use std::io::{self, BufRead, Write};

use demangler::{Demangled, Scheme};

use crate::color::write_demangled;
use crate::options::Reader;

/// The most bytes without a space that are looked at together.
const LONGEST: usize = 1 << 16;

/// The prefixes of the names of Kotlin/Native.
const KOTLIN: [&[u8]; 4] = [b"kfun:", b"kclass:", b"ktype:", b"kproperty:"];

/// Copy `input` to `out` with its mangled names demangled.
pub fn run(
    input: &mut impl BufRead,
    out: &mut (impl Write + ?Sized),
    reader: &Reader,
    color: bool,
) -> io::Result<()> {
    let mut run = Vec::new();
    // True in a name that is too long: the rest of it is copied.
    let mut too_long = false;
    loop {
        let buffer = match input.fill_buf() {
            Ok(buffer) => buffer,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if buffer.is_empty() {
            break;
        }
        let read = buffer.len();
        let mut rest = buffer;
        while !rest.is_empty() {
            if too_long {
                let name = count(rest, is_name);
                let (name, after) = rest.split_at(name);
                out.write_all(name)?;
                too_long = after.is_empty();
                rest = after;
                continue;
            }
            let (text, after) = rest.split_at(count(rest, |byte| !byte.is_ascii_whitespace()));
            run.extend_from_slice(text);
            if run.len() > LONGEST {
                // Write what is before the last name, which may go on.
                let last = run.iter().rposition(|byte| !is_name(*byte));
                let done = last.map_or(0, |last| last + 1);
                let (before, name) = run.split_at(done);
                write_run(out, reader, color, before)?;
                if name.len() > LONGEST {
                    out.write_all(name)?;
                    too_long = true;
                    run.clear();
                } else {
                    let _ = run.drain(..done);
                }
            }
            if after.is_empty() {
                break;
            }
            write_run(out, reader, color, &run)?;
            run.clear();
            too_long = false;
            let (space, next) = after.split_at(count(after, |byte| byte.is_ascii_whitespace()));
            out.write_all(space)?;
            rest = next;
        }
        input.consume(read);
        // Whoever writes the input may wait for the answer.
        out.flush()?;
    }
    write_run(out, reader, color, &run)
}

/// Write one name, demangled if it is mangled.
pub fn write_symbol(
    out: &mut (impl Write + ?Sized),
    reader: &Reader,
    color: bool,
    symbol: &[u8],
) -> io::Result<()> {
    if write_found(out, color, symbol, |symbol| demangled(reader, symbol))? {
        return Ok(());
    }
    out.write_all(symbol)
}

/// Write `symbol` as `find` demangles it, and return false if it does not.
fn write_found<'a>(
    out: &mut (impl Write + ?Sized),
    color: bool,
    symbol: &'a [u8],
    find: impl Fn(&'a [u8]) -> Option<Demangled<'a>>,
) -> io::Result<bool> {
    if let Some(name) = find(symbol) {
        write_name(out, color, &name)?;
        return Ok(true);
    }
    // Some systems have a dot before the name of a function.
    if let Some(name) = symbol.strip_prefix(b".").and_then(find) {
        out.write_all(b".")?;
        write_name(out, color, &name)?;
        return Ok(true);
    }
    Ok(false)
}

/// The demangled form of `symbol`, unless it is a plain name.
fn demangled<'a>(reader: &Reader, symbol: &'a [u8]) -> Option<Demangled<'a>> {
    let name = reader.demangle(symbol)?.ok()?;
    let is_plain = matches!(name.scheme(), Scheme::C | Scheme::Unknown);
    (!is_plain).then_some(name)
}

/// The number of bytes at the start of `bytes` that are `wanted`.
fn count(bytes: &[u8], wanted: impl Fn(u8) -> bool) -> usize {
    bytes.iter().take_while(|byte| wanted(**byte)).count()
}

/// True for a byte that can be in a mangled name of most languages.
const fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'.' | b'@' | b'?' | 0x80..)
}

/// Write text without spaces, with its names demangled.
fn write_run(
    out: &mut (impl Write + ?Sized),
    reader: &Reader,
    color: bool,
    run: &[u8],
) -> io::Result<()> {
    let mut rest = run;
    // How much of `rest` was tried as one long name, and is not. Trying again inside
    // it would take the square of its length.
    let mut tried = 0_usize;
    while !rest.is_empty() {
        let other = count(rest, |byte| !is_name(byte));
        if other > 0 {
            let (text, next) = rest.split_at(other);
            out.write_all(text)?;
            rest = next;
            tried = tried.saturating_sub(other);
            continue;
        }
        if tried == 0 {
            let (long, is_worth) = long_name(reader, rest);
            let (name, after) = rest.split_at(long);
            if long > 0 {
                if is_worth && let Some(end) = write_word(out, reader, color, name)? {
                    out.write_all(end)?;
                    rest = after;
                    continue;
                }
                tried = long;
            }
        }
        let (word, next) = rest.split_at(count(rest, is_name));
        if let Some(end) = write_word(out, reader, color, word)? {
            out.write_all(end)?;
        } else {
            out.write_all(word)?;
        }
        rest = next;
        tried = tried.saturating_sub(word.len());
    }
    Ok(())
}

/// The length of the name at the start of `text`, if it can have bytes that end other
/// names, and whether to try it. The length is 0 if there is none to look at.
fn long_name(reader: &Reader, text: &[u8]) -> (usize, bool) {
    if KOTLIN.iter().any(|prefix| text.starts_with(prefix)) {
        // `+0x10` follows a name in a listing.
        let len = count(text, |byte| !matches!(byte, b'+' | b'"' | b'\'' | b'`'));
        return (len, true);
    }
    let word = count(text, is_name);
    match text.get(word) {
        // `<lambda_1234>` in a name of Microsoft's compiler.
        Some(b'<') if text.iter().take(word).any(|byte| *byte == b'?') => {
            let mut end = word;
            while let Some(inner) = text.get(end..).and_then(|rest| rest.strip_prefix(b"<")) {
                let len = count(inner, |byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
                });
                if inner.get(len) != Some(&b'>') {
                    break;
                }
                end += len + 2;
                end += text.get(end..).map_or(0, |rest| count(rest, is_name));
            }
            if end > word { (end, true) } else { (0, false) }
        }
        // `example.com/x/pkg%2ev1.Make` in Go.
        Some(b'/' | b'%' | b'-' | b'~') => {
            let end = count(text, |byte| {
                is_name(byte) || matches!(byte, b'/' | b'%' | b'-' | b'~')
            });
            let path = text.get(..end).unwrap_or_default();
            let has_dot = path.windows(3).any(|part| part == b"%2e");
            (end, has_dot || !reader.is_auto())
        }
        _ => (0, false),
    }
}

/// Write `word` demangled, and return what follows the name in it. `None`, and nothing
/// is written, if it is not a mangled name.
fn write_word<'a>(
    out: &mut (impl Write + ?Sized),
    reader: &Reader,
    color: bool,
    word: &'a [u8],
) -> io::Result<Option<&'a [u8]>> {
    // The end of a sentence or a parenthesis is not part of the name.
    let kept = word
        .iter()
        .rposition(|byte| !matches!(byte, b'.' | b'?' | b')' | b',' | b';' | b':' | b'>' | b']'))
        .map_or(0, |last| last + 1);
    let (name, end) = word.split_at(kept);
    if write_found(out, color, name, |name| mangled(reader, name))? {
        return Ok(Some(end));
    }
    if !end.is_empty()
        && let Some(name) = mangled(reader, word)
    {
        write_name(out, color, &name)?;
        return Ok(Some(b""));
    }
    Ok(None)
}

/// The demangled form of `word`, unless it is a plain name or an ordinary word.
fn mangled<'a>(reader: &Reader, word: &'a [u8]) -> Option<Demangled<'a>> {
    if reader.is_auto() && is_ordinary(reader.stripped(word)) {
        return None;
    }
    let result = demangled(reader, word)?;
    let is_text = match result.scheme() {
        // Most names are as in the source, like any `file.name` in a text.
        Scheme::Go => !word.windows(3).any(|part| part == b"%2e"),
        // Nothing marks these names, and `__2cx` or `_a__build` could be one.
        Scheme::CppGnuV2 | Scheme::CppArm | Scheme::CppEdg | Scheme::CppHp => true,
        _ => false,
    };
    (!is_text || !reader.is_auto()).then_some(result)
}

/// True for a word of ordinary text that a mangling happens to accept.
fn is_ordinary(word: &[u8]) -> bool {
    // A variable of a script, such as `$sys` or `$s.txt`, is not a Swift name: those
    // have the length of a name, or an operator in upper case. Neither is `$SSH`.
    let variable = word
        .strip_prefix(b"$s")
        .or_else(|| word.strip_prefix(b"$S"))
        .is_some_and(|rest| {
            rest.starts_with(b".")
                || !rest
                    .iter()
                    .any(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
        })
        || word.strip_prefix(b"$S").is_some_and(|rest| {
            rest.iter()
                .all(|byte| byte.is_ascii_uppercase() || *byte == b'_')
        });
    // The shortest mangled names, such as `_Z1fv`, have more than 3 bytes.
    variable || word.len() < 4
}

/// Write a demangled name, with what the linker put around it.
fn write_name(
    out: &mut (impl Write + ?Sized),
    color: bool,
    name: &Demangled<'_>,
) -> io::Result<()> {
    if name
        .coff_decoration()
        .is_some_and(demangler::coff::Decoration::import)
    {
        out.write_all(b"__imp_")?;
    }
    write_demangled(out, color, name)?;
    out.write_all(name.thin_lto_suffix().unwrap_or_default().as_bytes())?;
    out.write_all(name.version_suffix().unwrap_or_default())
}

#[cfg(test)]
mod tests;
