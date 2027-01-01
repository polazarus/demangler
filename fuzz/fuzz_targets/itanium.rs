#![no_main]

use demangler_fuzz::{check_itanium, itanium::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_itanium(&symbol);
});
