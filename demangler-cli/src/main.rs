//! # demangler
//!
//! Demangles symbol names of any language: those given, those in any text with
//! `filter`, or one piece at a time with `explain`.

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
mod filter;
mod options;

use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Args, CommandFactory, Parser, Subcommand};
use clap_complete::{Shell, generate};
use demangler::{Demangled, Scheme};

use options::{Options, Reader, SCHEMES, When};

/// The columns of a terminal that does not tell.
const WIDTH: usize = 80;

/// Demangle symbol names
///
/// A name that is not mangled, or cannot be demangled, is printed as it is.
#[derive(Debug, Parser)]
#[command(
    name = "demangler",
    version,
    propagate_version = true,
    disable_version_flag = true,
    disable_help_subcommand = true,
    infer_long_args = true,
    args_override_self = true,
    override_usage = "demangler [OPTIONS] [SYMBOL]...\n       demangler [OPTIONS] <COMMAND>",
    after_help = SCHEMES
)]
struct Command {
    #[command(subcommand)]
    mode: Option<Mode>,

    #[command(flatten)]
    options: Options,

    /// Without a subcommand, those of `demangle`.
    #[command(flatten)]
    names: Names,

    // Not a subcommand: that would take one more word from the names, and have options
    // such as `--scheme`.
    /// Print the completion script of a shell
    #[arg(long, value_name = "SHELL", exclusive = true)]
    completions: Option<Shell>,
}

#[derive(Debug, Subcommand)]
enum Mode {
    /// Demangle names (the default)
    ///
    /// A name that is not mangled, or cannot be demangled, is printed as it is.
    #[command(after_help = SCHEMES)]
    Demangle(Names),

    /// Demangle the names in any text, like `c++filt`
    ///
    /// Copies standard input with its names demangled, or prints the given names. What
    /// is not a mangled name stays as it is.
    #[command(after_help = SCHEMES)]
    Filter(Filter),

    /// Show what each piece of a name means
    #[command(after_help = SCHEMES)]
    Explain(Names),

    /// What `--completions` asks for.
    #[command(skip)]
    Completions(Shell),
}

/// Names, and what to do with them.
#[derive(Debug, Args)]
struct Names {
    /// End names with NUL, not a newline: on standard input, and in the output of `demangle`
    #[arg(short = '0', long)]
    null: bool,

    /// Names to demangle; without any, or with `-`, one per line of standard input
    #[arg(value_name = "SYMBOL")]
    symbols: Vec<OsString>,
}

/// What `c++filt` accepts.
#[derive(Debug, Args)]
struct Filter {
    // The parsers always have limits, so these two change nothing.
    /// Accepted for `c++filt`: there are always limits
    #[arg(short = 'R', long, hide = true, overrides_with = "no_recurse_limit")]
    recurse_limit: bool,

    /// Accepted for `c++filt`: there are always limits
    #[arg(short = 'r', long, hide = true)]
    no_recurse_limit: bool,

    /// Accepted for `c++filt`
    #[arg(short = 'i', long, hide = true)]
    no_verbose: bool,

    /// Names to demangle, printed one per line, instead of standard input
    #[arg(value_name = "SYMBOL")]
    symbols: Vec<OsString>,
}

fn main() -> ExitCode {
    let (mode, options, reader) = match parse(std::env::args_os()) {
        Ok(parsed) => parsed,
        Err(error) => {
            // The help and the version are here too. Nothing is left if this fails.
            let _ = error.print();
            return ExitCode::from(u8::try_from(error.exit_code()).unwrap_or(2));
        }
    };
    let stdout = io::stdout();
    let has_no_color = std::env::var_os("NO_COLOR").is_some_and(|value| !value.is_empty());
    let color = match options.color {
        When::Auto => stdout.is_terminal() && !has_no_color,
        When::Always => true,
        When::Never => false,
    };
    let width = std::env::var("COLUMNS")
        .ok()
        .and_then(|columns| columns.parse().ok())
        .unwrap_or(WIDTH);
    let style = explain::Style { color, width };
    let mut out = io::BufWriter::new(stdout.lock());
    let result = run(&mode, &reader, &mut io::stdin().lock(), &mut out, style);
    if result.and_then(|()| out.flush()).is_err() {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

/// Read the command line.
///
/// An Objective-C method, `-[Foo bar]`, is a symbol and not options: it and what
/// follows it are taken as if after `--`.
fn parse(args: impl IntoIterator<Item = OsString>) -> Result<(Mode, Options, Reader), clap::Error> {
    let mut args: Vec<OsString> = args.into_iter().collect();
    let first = args
        .iter()
        .position(|arg| arg == "--" || arg.as_encoded_bytes().starts_with(b"-["));
    if let Some(at) = first
        && args.get(at).is_some_and(|arg| arg != "--")
    {
        args.insert(at, "--".into());
    }
    let mut command = Command::try_parse_from(args)?;
    if let Some(shell) = command.completions {
        if command.mode.is_some() {
            return Err(Command::command().error(
                ErrorKind::ArgumentConflict,
                "`--completions` cannot be used with a subcommand",
            ));
        }
        command.mode = Some(Mode::Completions(shell));
    }
    // `main -p filter`: only the first word can be a subcommand.
    if command.mode.is_some() && !command.names.symbols.is_empty() {
        return Err(Command::command().error(
            ErrorKind::ArgumentConflict,
            "a subcommand cannot be after a symbol; put `--` before the symbols",
        ));
    }
    let Some(reader) = Reader::new(&command.options) else {
        return Err(Command::command().error(
            ErrorKind::ArgumentConflict,
            "the schemes `auto` and `none` cannot be combined with others",
        ));
    };
    // `-0 explain` is `explain -0`.
    if command.names.null {
        match &mut command.mode {
            Some(Mode::Demangle(names) | Mode::Explain(names)) => names.null = true,
            // `--completions` is alone.
            None | Some(Mode::Completions(_)) => {}
            Some(Mode::Filter(_)) => {
                return Err(Command::command().error(
                    ErrorKind::ArgumentConflict,
                    "`filter` finds names in any text, and has no `--null`",
                ));
            }
        }
    }
    let mode = command.mode.unwrap_or(Mode::Demangle(command.names));
    Ok((mode, command.options, reader))
}

fn run(
    mode: &Mode,
    reader: &Reader,
    input: &mut impl BufRead,
    out: &mut impl Write,
    style: explain::Style,
) -> io::Result<()> {
    match mode {
        Mode::Demangle(names) => {
            let end: &[u8] = if names.null { b"\0" } else { b"\n" };
            each(names, input, |symbol| {
                write_symbol(reader, out, style.color, symbol)?;
                out.write_all(end)
            })
        }
        Mode::Explain(names) => {
            let mut is_first = true;
            each(names, input, |symbol| {
                // An empty line separates explanations.
                if !is_first {
                    out.write_all(b"\n")?;
                }
                is_first = false;
                explain::run(out, reader, style, symbol)
            })
        }
        Mode::Filter(filter) if filter.symbols.is_empty() => {
            filter::run(input, out, reader, style.color)
        }
        Mode::Filter(filter) => filter.symbols.iter().try_for_each(|symbol| {
            filter::write_symbol(out, reader, style.color, symbol.as_encoded_bytes())?;
            out.write_all(b"\n")
        }),
        Mode::Completions(shell) => {
            // `generate` panics when it cannot write, which it always can to memory.
            let mut script = Vec::new();
            generate(*shell, &mut Command::command(), "demangler", &mut script);
            if *shell == Shell::Fish {
                // The `argparse` of fish refuses `_` as a short name, then nothing completes.
                let script = String::from_utf8_lossy(&script);
                let script = script.replace(" _/strip-underscore", " strip-underscore");
                return out.write_all(script.as_bytes());
            }
            out.write_all(&script)
        }
    }
}

/// Give each symbol to `write`: those of the command line, or of `input`.
fn each(
    names: &Names,
    input: &mut impl BufRead,
    mut write: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<()> {
    let is_input = match names.symbols.as_slice() {
        [] => true,
        [only] => only == "-",
        _ => false,
    };
    if !is_input {
        return names
            .symbols
            .iter()
            .try_for_each(|symbol| write(symbol.as_encoded_bytes()));
    }
    let end = if names.null { b'\0' } else { b'\n' };
    let mut line = Vec::new();
    while input.read_until(end, &mut line)? > 0 {
        let mut symbol = line.strip_suffix(&[end]).unwrap_or(&line);
        // A line of a Windows file. After NUL, every byte is of the name.
        if !names.null {
            symbol = symbol.strip_suffix(b"\r").unwrap_or(symbol);
        }
        write(symbol)?;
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
        color::write_demangled(out, color, &result)
    } else {
        out.write_all(symbol)
    }
}

#[cfg(test)]
mod tests;
