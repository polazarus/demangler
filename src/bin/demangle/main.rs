//! # demangle CLI
//!
//! Basic command-line front end for the `demangler` library.
//!
//! Usage:
//!   demangle SYMBOL...     demangle the given symbols
//!   demangle -             read symbols from stdin, one per line
//!   demangle               same as `demangle -`

use std::io::{self, BufRead, Write};

use demangler::Demangler;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demangler = Demangler::new();
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = io::BufWriter::new(stdout.lock());
    if run(&args, &mut stdin.lock(), &mut out, &demangler).is_err() || out.flush().is_err() {
        std::process::exit(1);
    }
}

/// Run the CLI over arguments or standard input.
fn run(
    args: &[String],
    input: &mut impl BufRead,
    out: &mut impl Write,
    demangler: &Demangler,
) -> io::Result<()> {
    if args.is_empty() || (args.len() == 1 && args[0] == "-") {
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let symbol = line.strip_suffix(b"\n").unwrap_or(&line);
            write_symbol(demangler, out, symbol.strip_suffix(b"\r").unwrap_or(symbol))?;
            line.clear();
        }
    } else {
        for arg in args {
            write_symbol(demangler, out, arg.as_bytes())?;
        }
    }
    Ok(())
}

/// Demangle one symbol, falling back to its own bytes on failure.
///
/// Symbol names need not be UTF-8: the library escapes the bytes that are not.
fn write_symbol(demangler: &Demangler, out: &mut impl Write, symbol: &[u8]) -> io::Result<()> {
    if let Ok(demangled) = demangler.demangle_bytes(symbol) {
        write!(out, "{demangled}")?;
    } else {
        out.write_all(symbol)?;
    }
    out.write_all(b"\n")
}

#[cfg(test)]
mod tests;
