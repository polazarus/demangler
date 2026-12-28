//! The `demangle` and `dfilt` commands.
//!
//! This library is what the two commands share. It is not an interface for other
//! programs, and any version may change it: use the [`demangler`] crate.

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
pub mod demangle;
pub mod dfilt;
mod explain;
mod filter;
mod options;
