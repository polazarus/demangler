#![no_main]

use demangler_fuzz::{check_legacy_cpp, legacy_cpp::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_legacy_cpp(&symbol);
});
