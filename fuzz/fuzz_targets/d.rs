#![no_main]

use demangler_fuzz::{check_d, d::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_d(&symbol);
});
