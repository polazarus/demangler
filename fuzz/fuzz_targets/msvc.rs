#![no_main]

use demangler_fuzz::{check_msvc, msvc::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_msvc(&symbol);
});
