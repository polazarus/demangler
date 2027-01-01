use super::*;

#[cfg(feature = "cpp-gnu-v2")]
#[test]
fn legacy_cpp_detection_retains_the_tree() {
    let detection = detect(b"foo__Fiv");
    assert_eq!(detection.scheme, Scheme::CppGnuV2);
    assert!(detection.parsed.is_some());
    assert_eq!(detection.symbol, b"foo__Fiv");
    assert_eq!(detection.parse_symbol, b"foo__Fiv");
}

#[cfg(feature = "d")]
#[test]
fn d_detection_retains_the_tree() {
    let detection = detect(b"_D3foo3barFZv");
    assert_eq!(detection.scheme, Scheme::D);
    assert!(detection.parsed.is_some());
}

#[cfg(feature = "d")]
#[test]
fn a_tiny_budget_keeps_the_detected_scheme_for_the_dispatch_reparse() {
    // The configured parse fails, so classification falls back to the default
    // limits; dispatch then applies the budget and rejects, instead of silently
    // treating the name as plain C.
    let detection = detect_with(
        b"_D3foo3barFZv",
        Budget::new().with_input_bytes(0),
        &Pools::new(),
    );
    assert_eq!(detection.scheme, Scheme::D);
    assert!(detection.probed);
    assert!(detection.parsed.is_none());
}

#[cfg(feature = "ada")]
#[test]
fn a_raised_input_budget_reaches_a_long_ada_prefilter() {
    use crate::budget::DEFAULT_INPUT;
    use alloc::format;

    let symbol = format!("ada__{}", "a".repeat(DEFAULT_INPUT + 1));
    assert_eq!(detect(symbol.as_bytes()).scheme, Scheme::C);
    let budget = Budget::new().with_input_bytes(2 * DEFAULT_INPUT);
    assert_eq!(
        detect_with(symbol.as_bytes(), budget, &Pools::new()).scheme,
        Scheme::Ada
    );
}

#[cfg(feature = "swift")]
#[test]
fn legacy_swift_detection_retains_the_tree() {
    let detection = detect(b"_TtSi");
    assert_eq!(detection.scheme, Scheme::SwiftLegacy);
    assert!(detection.parsed.is_some());
}

#[test]
fn dispatch_view_keeps_stripped_suffixes() {
    let detection = detect(b"main.llvm.9D1C9369");
    assert_eq!(detection.scheme, Scheme::C);
    assert_eq!(detection.symbol, b"main.llvm.9D1C9369");
    assert_eq!(detection.parse_symbol, b"main");
}

#[cfg(feature = "coff")]
#[cfg(feature = "cpp-gnu-v2")]
#[test]
fn coff_detection_retains_the_inner_tree_and_outer_decoration() {
    let detection = detect(b"__imp_foo__Fiv");
    assert_eq!(detection.scheme, Scheme::CppGnuV2);
    assert!(detection.parsed.is_some());
    assert_eq!(detection.symbol, b"foo__Fiv");
    assert_eq!(detection.parse_symbol, b"foo__Fiv");
    assert!(detection.decoration.is_some());
}

#[cfg(feature = "d")]
#[test]
fn a_failed_prefilter_is_retried_only_for_a_configured_budget() {
    let runs = |budget: Budget| {
        let count = core::cell::Cell::new(0);
        let found = probe(budget, Scheme::D, |_| -> Option<()> {
            count.set(count.get() + 1);
            None
        });
        assert!(found.is_none());
        count.get()
    };
    assert_eq!(runs(Budget::default()), 1);
    assert_eq!(runs(Budget::new().with_input_bytes(1)), 2);
}

#[cfg(feature = "d")]
#[test]
fn a_tree_within_a_configured_budget_is_kept() {
    let budget = Budget::new().with_input_bytes(100);
    let detection = detect_with(b"_D3foo3barFZv", budget, &Pools::new());
    assert!(detection.probed);
    assert!(detection.parsed.is_some());
}

/// The short cut for C names never takes one that a scheme claims.
#[cfg(feature = "_any")]
#[test]
fn simple_c_names_are_what_every_test_leaves() {
    const WORDS: &[&str] = &[
        "a",
        "Z",
        "x9",
        "Java",
        "JNI",
        "caml",
        "camlA",
        "ZN",
        "ZN3fooE",
        "OBJC",
        "CLASS",
        "METACLASS",
        "IVAR",
        "PROTOCOL",
        "ada",
        "system",
        "gnat",
        "MOD",
        "main",
        "go",
        "type",
        "kfun",
        "D3foo",
        "T",
        "TtSi",
        "R",
        "S",
        "s4main",
        "Z3foov",
        "foo",
        "Fiv",
        "17h",
        "0",
        "0123456789abcdef",
        "GLOBAL",
        "I",
        "imp",
        "objc",
        "class",
        "PASCALMAIN",
        "SYSTEM",
        "cold",
    ];
    let mut simple = 0;
    let mut check = |name: &str| {
        let name = name.as_bytes();
        if is_simple_c_name(name) {
            simple += 1;
            let full = detect_prefixed(name, Budget::new(), &Pools::new());
            assert_eq!(full.scheme, Scheme::C, "{}", name.escape_ascii());
            assert_eq!(full.parse_symbol, name);
        }
    };
    for first in WORDS {
        check(first);
        for second in WORDS {
            for third in WORDS {
                check(&alloc::format!("{first}{second}_{third}"));
                check(&alloc::format!("{first}_{second}_{third}"));
            }
        }
    }
    assert!(simple > 100_000, "{simple}");
    for other in [
        "",
        "_a",
        "9a",
        "a__b",
        "a.b",
        "a@b",
        "a$b",
        "Java_a",
        "OBJC_CLASS_a",
    ] {
        assert!(!is_simple_c_name(other.as_bytes()), "{other}");
    }
}
