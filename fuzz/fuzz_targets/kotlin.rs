#![no_main]

use demangler_fuzz::{check_kotlin, kotlin::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_kotlin(&symbol);
});
