//! A filter that replaces the mangled names in any text.

use std::io::{self, BufRead, Write};

use demangler::{Demangled, Demangler, Scheme};

use crate::color::write_demangled;

/// The longest run of name bytes that is looked at. A longer one is copied.
const LONGEST: usize = 1 << 16;

/// Copy `input` to `out` with its mangled names demangled.
pub fn run(
    input: &mut impl BufRead,
    out: &mut impl Write,
    demangler: &Demangler,
    color: bool,
) -> io::Result<()> {
    let mut word = Vec::new();
    // True in a run that is too long: the rest of it is copied.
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
            let in_name = rest.iter().take_while(|byte| is_name(**byte)).count();
            let (name, after) = rest.split_at(in_name);
            if too_long {
                out.write_all(name)?;
            } else if word.len() + name.len() > LONGEST {
                too_long = true;
                out.write_all(&word)?;
                out.write_all(name)?;
                word.clear();
            } else {
                word.extend_from_slice(name);
            }
            if after.is_empty() {
                break;
            }
            write_word(out, demangler, color, &word)?;
            word.clear();
            too_long = false;
            let other = after.iter().take_while(|byte| !is_name(**byte)).count();
            let (other, next) = after.split_at(other);
            out.write_all(other)?;
            rest = next;
        }
        input.consume(read);
        // Whoever writes the input may wait for the answer.
        out.flush()?;
    }
    write_word(out, demangler, color, &word)
}

/// True for a byte that can be in a mangled name.
const fn is_name(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$' | b'.' | b'@' | b'?' | 0x80..)
}

/// Write a run of name bytes, demangled if it is a mangled name.
fn write_word(
    out: &mut impl Write,
    demangler: &Demangler,
    color: bool,
    word: &[u8],
) -> io::Result<()> {
    // The end of a sentence is not part of the name.
    let kept = word
        .iter()
        .rposition(|byte| !matches!(byte, b'.' | b'?'))
        .map_or(0, |last| last + 1);
    let (name, end) = word.split_at(kept);
    if let Some(demangled) = mangled(demangler, name) {
        write_name(out, color, &demangled)?;
        return out.write_all(end);
    }
    out.write_all(word)
}

/// The demangled form of `word`, unless it is a plain name or an ordinary word.
fn mangled<'a>(demangler: &Demangler, word: &'a [u8]) -> Option<Demangled<'a>> {
    // The shortest mangled names, such as `_Z1fv`, have more bytes than this.
    if word.len() < 4 || is_ordinary(word) {
        return None;
    }
    let result = demangler.demangle_bytes(word).ok()?;
    // Go writes names as they are in the source, like any `file.name` in a text.
    let is_plain = matches!(result.scheme(), Scheme::C | Scheme::Unknown | Scheme::Go);
    (!is_plain).then_some(result)
}

/// True for a word of ordinary text that a mangling happens to accept.
fn is_ordinary(word: &[u8]) -> bool {
    // A variable of a script, such as `$sys` or `$s.txt`, is not a Swift name: those
    // have the length of a name, or an operator in upper case.
    let variable = word
        .strip_prefix(b"$s")
        .or_else(|| word.strip_prefix(b"$S"))
        .is_some_and(|rest| {
            rest.starts_with(b".")
                || !rest
                    .iter()
                    .any(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
        });
    // `0__1p` has the form of an old C++ name, but no name starts with a digit.
    variable || word.first().is_some_and(u8::is_ascii_digit)
}

/// Write a demangled name, with what the linker put around it.
fn write_name(out: &mut impl Write, color: bool, name: &Demangled<'_>) -> io::Result<()> {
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
