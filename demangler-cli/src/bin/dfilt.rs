//! Demangles the symbol names in a text. See [`demangler_cli::dfilt`].

use clap as _;
use demangler as _;

fn main() -> std::process::ExitCode {
    demangler_cli::dfilt::main()
}
