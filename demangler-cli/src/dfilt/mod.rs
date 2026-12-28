//! `dfilt`: demangles the symbol names in any text, like `c++filt`.

use std::ffi::OsString;
use std::io::{self, BufRead, Write};
use std::process::ExitCode;

use clap::Parser;

use crate::options::{Options, Reader, SCHEMES};
use crate::{filter, options};

/// Demangle the symbol names in a text, like `c++filt`
///
/// Copies standard input with its names demangled, or prints the given names. What
/// is not a mangled name stays as it is.
#[derive(Debug, Parser)]
#[command(
    name = "dfilt",
    version,
    disable_version_flag = true,
    infer_long_args = true,
    args_override_self = true,
    after_help = SCHEMES
)]
struct Command {
    #[command(flatten)]
    options: Options,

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

/// Run the command with the arguments of the process.
pub fn main() -> ExitCode {
    options::main(
        |command: &Command| &command.options,
        |command, reader, out, color| run(command, reader, &mut io::stdin().lock(), out, color),
    )
}

fn run(
    command: &Command,
    reader: &Reader,
    input: &mut impl BufRead,
    out: &mut (impl Write + ?Sized),
    color: bool,
) -> io::Result<()> {
    if command.symbols.is_empty() {
        return filter::run(input, out, reader, color);
    }
    for symbol in &command.symbols {
        filter::write_symbol(out, reader, color, symbol.as_encoded_bytes())?;
        out.write_all(b"\n")?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
