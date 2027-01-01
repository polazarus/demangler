#![no_main]

use demangler_fuzz::{check_rust_v0, rust_v0::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_rust_v0(&symbol);
});
