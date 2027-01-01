#![no_main]

use demangler_fuzz::{check_legacy_swift, legacy_swift::Symbol};

libfuzzer_sys::fuzz_target!(|symbol: Symbol| {
    let _ = check_legacy_swift(&symbol);
});
