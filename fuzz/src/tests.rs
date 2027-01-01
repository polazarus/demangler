//! Names from a fixed seed: the grammars keep writing what the parsers read.
//!
//! These run with any Rust, unlike the fuzzer, and hold the share of names
//! that demangle: a grammar that no parser accepts would find nothing.

use arbitrary::{Arbitrary, Unstructured};
use std::fmt::Display;

const NAMES: usize = 20_000;

/// The share in percent of the names that `check` demangles.
fn accepted<S: for<'a> Arbitrary<'a> + Display>(check: fn(&S) -> Option<String>) -> usize {
    let mut state = 1_u64;
    let mut bytes = Vec::new();
    let mut count = 0;
    for index in 0..NAMES {
        bytes.clear();
        while bytes.len() < 16 + index % 400 {
            // SplitMix64.
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let mut word = state;
            word = (word ^ (word >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            word = (word ^ (word >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            bytes.extend((word ^ (word >> 31)).to_le_bytes());
        }
        let Ok(symbol) = S::arbitrary(&mut Unstructured::new(&bytes)) else {
            continue;
        };
        let text = check(&symbol);
        if std::env::var_os("SHOW").is_some() {
            println!("{symbol}\t{}", text.as_deref().unwrap_or("-"));
        }
        count += usize::from(text.is_some());
    }
    count * 100 / NAMES
}

#[test]
fn rust_v0_names_demangle() {
    let share = accepted(crate::check_rust_v0);
    assert!(share >= 70, "{share}%");
}

#[test]
fn swift_names_demangle() {
    let share = accepted(crate::check_swift);
    assert!(share >= 60, "{share}%");
}

#[test]
fn itanium_names_demangle() {
    let share = accepted(crate::check_itanium);
    assert!(share >= 75, "{share}%");
}

#[test]
fn msvc_names_demangle() {
    let share = accepted(crate::check_msvc);
    assert!(share >= 75, "{share}%");
}

#[test]
fn d_names_demangle() {
    let share = accepted(crate::check_d);
    assert!(share >= 85, "{share}%");
}

#[test]
fn legacy_cpp_names_demangle() {
    let share = accepted(crate::check_legacy_cpp);
    assert!(share >= 80, "{share}%");
}

#[test]
fn legacy_swift_names_demangle() {
    let share = accepted(crate::check_legacy_swift);
    assert!(share >= 85, "{share}%");
}

#[test]
fn kotlin_names_demangle() {
    let share = accepted(crate::check_kotlin);
    assert!(share >= 90, "{share}%");
}

#[test]
fn small_names_demangle() {
    let share = accepted(crate::check_small);
    assert!(share >= 85, "{share}%");
}
