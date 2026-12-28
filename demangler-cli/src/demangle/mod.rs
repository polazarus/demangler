//! `demangle`: each argument, or each line, is a symbol name.

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use clap::Parser;
use demangler::{Demangled, Scheme};

use crate::options::{Options, Reader, SCHEMES};
use crate::{color, explain, options};

/// The columns of a terminal that does not tell.
const WIDTH: usize = 80;

/// Demangle symbol names
///
/// A name that is not mangled, or cannot be demangled, is printed as it is.
/// To demangle the names in any text, use `dfilt`.
#[derive(Debug, Parser)]
#[command(
    name = "demangle",
    version,
    disable_version_flag = true,
    infer_long_args = true,
    args_override_self = true,
    after_help = SCHEMES
)]
struct Command {
    /// Show what each piece of a name means
    #[arg(short, long)]
    explain: bool,

    #[command(flatten)]
    options: Options,

    /// Names to demangle; without any, or with `-`, one per line of standard input
    #[arg(value_name = "SYMBOL")]
    symbols: Vec<OsString>,
}

/// Run the command with the arguments of the process.
pub fn main() -> ExitCode {
    options::main(
        |command: &Command| &command.options,
        |command, reader, out, color| {
            let width = std::env::var("COLUMNS")
                .ok()
                .and_then(|columns| columns.parse().ok())
                .unwrap_or(WIDTH);
            let style = explain::Style { color, width };
            run(command, reader, &mut io::stdin().lock(), out, style)
        },
    )
}

fn run(
    command: &Command,
    reader: &Reader,
    input: &mut impl BufRead,
    out: &mut (impl Write + ?Sized),
    style: explain::Style,
) -> io::Result<()> {
    let mut is_first = true;
    let mut write = |symbol: &[u8]| {
        if !command.explain {
            return write_symbol(reader, out, style.color, symbol);
        }
        // An empty line separates explanations.
        if !is_first {
            out.write_all(b"\n")?;
        }
        is_first = false;
        explain::run(out, reader, style, symbol)
    };
    if !matches!(command.symbols.as_slice(), [] | [_])
        || command.symbols.first().is_some_and(|only| only != "-")
    {
        return command
            .symbols
            .iter()
            .try_for_each(|symbol| write(symbol.as_encoded_bytes()));
    }
    let mut line = Vec::new();
    while input.read_until(b'\n', &mut line)? > 0 {
        let symbol = line.strip_suffix(b"\n").unwrap_or(&line);
        write(symbol.strip_suffix(b"\r").unwrap_or(symbol))?;
        line.clear();
    }
    Ok(())
}

/// Demangle one symbol, falling back to its own bytes on failure.
///
/// Symbol names need not be UTF-8: the library escapes the bytes that are not.
fn write_symbol(
    reader: &Reader,
    out: &mut (impl Write + ?Sized),
    color: bool,
    symbol: &[u8],
) -> io::Result<()> {
    // Without its underscore, a plain name is another name.
    let is_kept = |result: &Demangled<'_>| {
        reader.stripped(symbol) == symbol || !matches!(result.scheme(), Scheme::C | Scheme::Unknown)
    };
    if let Some(Ok(result)) = reader.demangle(symbol)
        && is_kept(&result)
    {
        color::write_demangled(out, color, &result)?;
    } else {
        out.write_all(symbol)?;
    }
    out.write_all(b"\n")
}

#[cfg(test)]
mod tests;
