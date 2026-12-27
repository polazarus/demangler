//! # demangle
//!
//! Demangles symbol names of any language: those given, those in any text with
//! `--stream`, or one piece at a time with `--explain`.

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

mod color;
mod explain;
mod stream;

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;

use demangler::Demangler;

const USAGE: &str = "\
Demangle symbol names.

Usage:
  demangle [OPTIONS] SYMBOL...   demangle the given symbols
  demangle [OPTIONS] [-]         read symbols from standard input, one per line
  demangle --stream              replace the names in any text on standard input

Options:
  -s, --stream                   copy standard input, with its names demangled
  -e, --explain                  show what each piece of a name means
      --color[=WHEN]             use colors: auto (in a terminal), always, never
  -h, --help                     print this usage
  -V, --version                  print the version
      --                         what follows is a symbol, not an option

A name that is not mangled, or cannot be demangled, is printed as it is.
";

/// The columns of a terminal that does not tell.
const WIDTH: usize = 80;

/// What to do with the names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// Demangle each.
    Names,
    /// Demangle those in a text.
    Stream,
    /// Explain each.
    Explain,
}

/// When to use colours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum When {
    Auto,
    Always,
    Never,
}

/// The command line.
#[derive(Debug, PartialEq, Eq)]
enum Command<'a> {
    Help,
    Version,
    Run {
        mode: Mode,
        when: When,
        /// The symbols. None: read them.
        symbols: &'a [OsString],
    },
}

fn main() -> ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let command = match parse(&args) {
        Ok(command) => command,
        Err(message) => {
            // Nothing is left to do if this fails.
            let _ = writeln!(io::stderr(), "demangle: {message}\nTry `demangle --help`.");
            return ExitCode::from(2);
        }
    };
    let stdout = io::stdout();
    let has_no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let auto = stdout.is_terminal() && !has_no_color;
    let width = std::env::var("COLUMNS")
        .ok()
        .and_then(|columns| columns.parse().ok())
        .unwrap_or(WIDTH);
    let mut out = io::BufWriter::new(stdout.lock());
    let mut input = io::stdin().lock();
    let result = run(&command, &mut input, &mut out, auto, width).and_then(|()| out.flush());
    drop(input);
    if result.is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Read the options, which come before the symbols.
///
/// Only these exact words are options: `-[Foo bar]` is a symbol.
fn parse(args: &[OsString]) -> Result<Command<'_>, String> {
    let mut mode = Mode::Names;
    let mut when = When::Auto;
    let mut symbols = args;
    while let [first, rest @ ..] = symbols {
        let chosen = match first.to_str() {
            Some("-h" | "--help") => return Ok(Command::Help),
            Some("-V" | "--version") => return Ok(Command::Version),
            Some("-s" | "--stream") => Mode::Stream,
            Some("-e" | "--explain") => Mode::Explain,
            Some("--color" | "--color=always") => {
                when = When::Always;
                symbols = rest;
                continue;
            }
            Some("--color=auto") => {
                when = When::Auto;
                symbols = rest;
                continue;
            }
            Some("--color=never") => {
                when = When::Never;
                symbols = rest;
                continue;
            }
            Some("--") => {
                symbols = rest;
                break;
            }
            Some(other) if other.starts_with("--") => {
                return Err(format!("unknown option {other:?}"));
            }
            _ => break,
        };
        if mode != Mode::Names && mode != chosen {
            return Err("--stream and --explain cannot be used together".to_string());
        }
        mode = chosen;
        symbols = rest;
    }
    if symbols.len() == 1 && symbols.first().is_some_and(|only| only == "-") {
        symbols = &[];
    }
    if mode == Mode::Stream && !symbols.is_empty() {
        return Err("--stream reads standard input and takes no symbols".to_string());
    }
    Ok(Command::Run {
        mode,
        when,
        symbols,
    })
}

/// Run `command`. `auto` tells whether `--color=auto` uses colours, and `width` how
/// many columns there are.
fn run(
    command: &Command<'_>,
    input: &mut impl BufRead,
    out: &mut impl Write,
    auto: bool,
    width: usize,
) -> io::Result<()> {
    let (mode, when, symbols) = match *command {
        Command::Help => return out.write_all(USAGE.as_bytes()),
        Command::Version => return writeln!(out, "demangle {}", env!("CARGO_PKG_VERSION")),
        Command::Run {
            mode,
            when,
            symbols,
        } => (mode, when, symbols),
    };
    let color = match when {
        When::Auto => auto,
        When::Always => true,
        When::Never => false,
    };
    let demangler = Demangler::new();
    if mode == Mode::Stream {
        return stream::run(input, out, &demangler, color);
    }
    let style = explain::Style { color, width };
    let mut is_first = true;
    for symbol in symbols {
        write_one(
            out,
            &demangler,
            mode,
            style,
            symbol.as_encoded_bytes(),
            is_first,
        )?;
        is_first = false;
    }
    if symbols.is_empty() {
        let mut line = Vec::new();
        while input.read_until(b'\n', &mut line)? > 0 {
            let symbol = line.strip_suffix(b"\n").unwrap_or(&line);
            let symbol = symbol.strip_suffix(b"\r").unwrap_or(symbol);
            write_one(out, &demangler, mode, style, symbol, is_first)?;
            is_first = false;
            line.clear();
        }
    }
    Ok(())
}

/// Demangle or explain one symbol. An empty line separates explanations.
fn write_one(
    out: &mut impl Write,
    demangler: &Demangler,
    mode: Mode,
    style: explain::Style,
    symbol: &[u8],
    is_first: bool,
) -> io::Result<()> {
    if mode == Mode::Names {
        return write_symbol(demangler, out, style.color, symbol);
    }
    if !is_first {
        out.write_all(b"\n")?;
    }
    explain::run(out, demangler, style, symbol)
}

/// Demangle one symbol, falling back to its own bytes on failure.
///
/// Symbol names need not be UTF-8: the library escapes the bytes that are not.
fn write_symbol(
    demangler: &Demangler,
    out: &mut impl Write,
    color: bool,
    symbol: &[u8],
) -> io::Result<()> {
    if let Ok(demangled) = demangler.demangle_bytes(symbol) {
        color::write_demangled(out, color, &demangled)?;
    } else {
        out.write_all(symbol)?;
    }
    out.write_all(b"\n")
}

#[cfg(test)]
mod tests;
