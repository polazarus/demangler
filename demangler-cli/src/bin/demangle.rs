//! Demangles symbol names, or explains them. See [`demangler_cli::demangle`].

use clap as _;
use demangler as _;

fn main() -> std::process::ExitCode {
    demangler_cli::demangle::main()
}
