#![no_main]

use demangler_fuzz::{check_small, small::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_small(&symbol);
});
