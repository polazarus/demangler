#![no_main]

use demangler_fuzz::{check_swift, swift::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_swift(&symbol);
});
