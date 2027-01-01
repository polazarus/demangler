#![no_main]

libfuzzer_sys::fuzz_target!(|symbol: &[u8]| demangler_fuzz::check_bytes(symbol));
