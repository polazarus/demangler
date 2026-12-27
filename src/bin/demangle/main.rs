//! # demangle CLI
//!
//! Basic command-line front end for the `demangler` library.
//!
//! Usage:
//!   demangle SYMBOL...     demangle the given symbols
//!   demangle -             read symbols from stdin, one per line
//!   demangle               same as `demangle -`
//!   demangle --help        print this usage
//!   demangle --version     print the version

// No name may stop the program. Tests may, so these are not in `Cargo.toml`.
#![cfg_attr(
    not(test),
    warn(
        clippy::expect_used,
        clippy::panic,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_used
    )
)]

use std::ffi::OsString;
use std::io::{self, BufRead, Write};

use demangler::Demangler;

const USAGE: &str = "\
Demangle symbol names.

Usage:
  demangle SYMBOL...     demangle the given symbols
  demangle [-]           read symbols from standard input, one per line

Options:
  -h, --help             print this usage
  -V, --version          print the version

A name that is not mangled, or cannot be demangled, is printed as it is.
";

fn main() {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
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
    args: &[OsString],
    input: &mut impl BufRead,
    out: &mut impl Write,
    demangler: &Demangler,
) -> io::Result<()> {
    let option = match args {
        [] => Some("-"),
        [only] => only.to_str(),
        _ => None,
    };
    if matches!(option, Some("-h" | "--help")) {
        out.write_all(USAGE.as_bytes())?;
    } else if matches!(option, Some("-V" | "--version")) {
        writeln!(out, "demangle {}", env!("CARGO_PKG_VERSION"))?;
    } else if option == Some("-") {
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let symbol = line.strip_suffix(b"\n").unwrap_or(&line);
            write_symbol(demangler, out, symbol.strip_suffix(b"\r").unwrap_or(symbol))?;
            line.clear();
        }
    } else {
        for arg in args {
            write_symbol(demangler, out, arg.as_encoded_bytes())?;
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
