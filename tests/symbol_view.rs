//! `Demangled::symbol`: names, scopes and kinds, by hand-checked example and
//! against the printed text of the reference corpora.
#![cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "cpp-gnu-v2",
    feature = "rust"
))]

use demangler::{Demangler, SymbolKind};

/// Check a symbol's kind, name and scope, the scope written outermost first.
#[track_caller]
fn check(symbol: &str, kind: SymbolKind, name: Option<&str>, scope: &[&str]) {
    let demangled = Demangler::new()
        .demangle(symbol)
        .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    let info = demangled
        .symbol()
        .unwrap_or_else(|| panic!("{symbol}: no view"));
    let mut found: Vec<String> = info.scope().map(|name| name.to_string()).collect();
    found.reverse();
    let found_name = info.name().map(|name| name.to_string());
    assert_eq!(
        (info.kind(), found_name.as_deref(), found),
        (
            kind,
            name,
            scope.iter().map(|&name| name.to_owned()).collect()
        ),
        "{symbol} => {demangled}"
    );
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn itanium_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        ("_Z3foov", K::Function, Some("foo"), &[][..]),
        (
            "_ZN3foo3BarIiE3bazERKSsd",
            K::Function,
            Some("baz"),
            &["foo", "Bar"],
        ),
        ("_ZN3foo3barE", K::Variable, Some("bar"), &["foo"]),
        ("_ZN3FooC1Ev", K::Constructor, Some("Foo"), &["Foo"]),
        ("_ZN3FooD1Ev", K::Destructor, Some("~Foo"), &["Foo"]),
        (
            "_ZN3FoocviEv",
            K::ConversionOperator,
            Some("operator"),
            &["Foo"],
        ),
        ("_ZN3FooplERKS_", K::Function, Some("operator+"), &["Foo"]),
        (
            "_ZN12_GLOBAL__N_11fEv",
            K::Function,
            Some("f"),
            &["(anonymous namespace)"],
        ),
        // A well-known substitution is several names in one node, and names
        // the class template when a constructor follows.
        (
            "_ZNSs6appendEv",
            K::Function,
            Some("append"),
            &["std", "string"],
        ),
        (
            "_ZNSsC1Ev",
            K::Constructor,
            Some("basic_string"),
            &["std", "basic_string"],
        ),
        (
            "_ZNSt6vectorIiSaIiEE9push_backERKi",
            K::Function,
            Some("push_back"),
            &["std", "vector"],
        ),
        // Local names continue into the enclosing function.
        ("_ZZN2ns1fEvE1x", K::Variable, Some("x"), &["ns", "f"]),
        ("_ZZ3foovEN1A1bEv", K::Function, Some("b"), &["foo", "A"]),
        (
            "_ZZN2ns1fEvENKUlvE_clEv",
            K::Function,
            Some("operator()"),
            &["ns", "f", "'lambda'"],
        ),
        (
            "_ZZN2ns1fEvENKUlvE0_clEv",
            K::Function,
            Some("operator()"),
            &["ns", "f", "'lambda0'"],
        ),
        // Symbols about another one report that one.
        ("_ZTVN3foo3BarE", K::VTable, Some("Bar"), &["foo"]),
        ("_ZTI3Foo", K::TypeInfo, Some("Foo"), &[]),
        ("_ZTIi", K::TypeInfo, None, &[]),
        ("_ZTIPKi", K::TypeInfo, None, &[]),
        (
            "_ZGVZN2ns1fEvE1x",
            K::GuardVariable,
            Some("x"),
            &["ns", "f"],
        ),
        ("_ZThn8_N3Foo3barEv", K::Thunk, Some("bar"), &["Foo"]),
        ("_ZThn8_N3FooD0Ev", K::Thunk, Some("~Foo"), &["Foo"]),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "cpp-msvc")]
#[test]
fn msvc_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        (
            "?baz@?$Bar@H@foo@@QEAAXAEBHN@Z",
            K::Function,
            Some("baz"),
            &["foo", "Bar"][..],
        ),
        (
            "??0Foo@bar@@QEAA@XZ",
            K::Constructor,
            Some("Foo"),
            &["bar", "Foo"],
        ),
        (
            "??1Foo@bar@@QEAA@XZ",
            K::Destructor,
            Some("~Foo"),
            &["bar", "Foo"],
        ),
        ("??0?$Foo@H@@QEAA@XZ", K::Constructor, Some("Foo"), &["Foo"]),
        (
            "??BFoo@@QEAAHXZ",
            K::ConversionOperator,
            Some("operator"),
            &["Foo"],
        ),
        ("??HFoo@@QEAAHXZ", K::Function, Some("operator+"), &["Foo"]),
        ("?x@Foo@@2HA", K::Variable, Some("x"), &["Foo"]),
        ("?x@?1??foo@@YAXXZ@4HA", K::Variable, Some("x"), &["foo"]),
        (
            "?f@?A0x12345678@@YAXXZ",
            K::Function,
            Some("f"),
            &["`anonymous namespace'"],
        ),
        ("??_7Foo@bar@@6B@", K::VTable, Some("Foo"), &["bar"]),
        ("??_R4Foo@@6B@", K::TypeInfo, Some("Foo"), &[]),
        ("??_R0?AVFoo@bar@@@8", K::TypeInfo, Some("Foo"), &["bar"]),
        ("??_9Base@@$BA@AE", K::Thunk, Some("Base"), &[]),
        (
            "??_B?1??getS@@YAAAUS@@XZ@51",
            K::GuardVariable,
            Some("getS"),
            &[],
        ),
        ("??__Efoo@@YAXXZ", K::CompilerGenerated, Some("foo"), &[]),
        ("??_C@_02PCEFGMJL@hi?$AA@", K::StringLiteral, None, &[]),
        (
            "??@a6a285da2eea70dba6b578022be61d81@",
            K::Unspecified,
            None,
            &[],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "cpp-gnu-v2")]
#[test]
fn legacy_cpp_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        ("baz__3Bari", K::Function, Some("baz"), &["Bar"][..]),
        ("__3Bari", K::Constructor, Some("Bar"), &["Bar"]),
        ("_$_3Bar", K::Destructor, Some("~Bar"), &["Bar"]),
        ("__vt_3Foo", K::VTable, Some("Foo"), &[]),
        (
            "_GLOBAL_$I$foo__3Bar",
            K::CompilerGenerated,
            Some("foo"),
            &["Bar"],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "rust")]
#[test]
fn rust_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        (
            "_RNvNtCs1234_7mycrate3foo3bar",
            K::Unspecified,
            Some("bar"),
            &["mycrate", "foo"][..],
        ),
        (
            "_RINvNtC3std3mem8align_ofdE",
            K::Unspecified,
            Some("align_of"),
            &["std", "mem"],
        ),
        (
            "_RNCNvCs1234_7mycrate4main0B3_",
            K::Closure,
            Some("{closure#0}"),
            &["mycrate", "main"],
        ),
        // A method's scope is its `Self` type, whichever impl it came from.
        (
            "_RNvMs_NtCs1234_7mycrate3fooNtB4_3Bar3baz",
            K::Unspecified,
            Some("baz"),
            &["mycrate", "foo", "Bar"],
        ),
        (
            "_RNvXCs1234_7mycrateNtB2_3BarNtNtCs1234_4core3fmt5Debug3fmt",
            K::Unspecified,
            Some("fmt"),
            &["mycrate", "Bar"],
        ),
        (
            "_RNvMNtCs1234_4core3strSe3len",
            K::Unspecified,
            Some("len"),
            &["[str]"],
        ),
        // `<&mycrate::Bar>::baz`: a crate's hash is left out here too.
        (
            "_RNvMCs1234_7mycrateRNtB2_3Bar3baz",
            K::Unspecified,
            Some("baz"),
            &["&mycrate::Bar"],
        ),
        // The trailing hash is not a name.
        (
            "_ZN4core3fmt9Formatter3pad17h0123456789abcdefE",
            K::Unspecified,
            Some("pad"),
            &["core", "fmt", "Formatter"],
        ),
        (
            "_ZN4main28_$u7b$$u7b$closure$u7d$$u7d$17h0123456789abcdefE",
            K::Closure,
            Some("{{closure}}"),
            &["main"],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn names_say_when_they_are_one_piece_and_have_arguments() {
    let demangled = Demangler::new().demangle("_ZN3FooIiED1Ev").unwrap();
    let symbol = demangled.symbol().unwrap();
    let name = symbol.name().unwrap();
    assert_eq!((name.as_str(), name.has_generic_args()), (None, false));
    let class = symbol.scope().next().unwrap();
    assert_eq!(
        (class.as_str(), class.has_generic_args()),
        (Some("Foo"), true)
    );

    // The name outlives the view it came from.
    drop(symbol);
    assert_eq!(name.to_string(), "~Foo");
}

#[test]
fn names_without_a_tree_have_no_view() {
    assert!(
        Demangler::new()
            .demangle("printf")
            .unwrap()
            .symbol()
            .is_none()
    );
}

/// Every corpus name must appear in the printed text, in scope order.
///
/// The printed text is checked against reference demanglers elsewhere, so this
/// ties the view to them. Returns how many symbols had a name, and for how many
/// of those the text spells the whole path in one piece; `None` without `refs/`.
fn agrees_with_text(file: &str) -> Option<(usize, usize)> {
    let corpus = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("refs")
        .join(file);
    // `refs/` is not part of the published crate.
    let bytes = std::fs::read(&corpus).ok()?;
    let parser = Demangler::new();
    let mut named = 0;
    let mut whole = 0;
    for line in String::from_utf8_lossy(&bytes).lines() {
        // Corpora are plain lists, `mangled<TAB>text` or a C++ table.
        let line = line.trim().trim_start_matches("{\"");
        let end = line.find(['\t', ' ', '"']).unwrap_or(line.len());
        let Ok(demangled) = parser.demangle(&line[..end]) else {
            continue;
        };
        let Some(symbol) = demangled.symbol() else {
            continue;
        };
        let Some(name) = symbol.name() else {
            assert_eq!(
                symbol.scope().count(),
                0,
                "{demangled}: scope without a name"
            );
            continue;
        };
        named += 1;
        // Names leave out the hash Rust prints after a crate, as `{:#}` does.
        let text = format!("{demangled:#}");
        let mut path: Vec<String> = symbol.scope().map(|name| name.to_string()).collect();
        path.reverse();
        path.push(name.to_string());
        let mut rest = text.as_str();
        for name in &path {
            let Some(at) = rest.find(name.as_str()) else {
                panic!("{file}: {}\n  text  {text}\n  names {path:?}", &line[..end]);
            };
            rest = &rest[at + name.len()..];
        }
        // With nothing between the names, the text spells the whole path, so
        // a scope the view missed would show up as a `::` before it.
        let whole_path = path.join("::");
        let mut spelled = text.match_indices(whole_path.as_str()).peekable();
        if spelled.peek().is_some() {
            whole += 1;
            assert!(
                spelled.any(|(at, _)| !text[..at].ends_with("::")),
                "{file}: {} has more scope than {whole_path}: {text}",
                &line[..end]
            );
        }
    }
    Some((named, whole))
}

/// Per corpus: the backend it needs, how many symbols have a name, and for how
/// many the whole path was checked. These counts only rise.
const CORPORA: [(&str, bool, usize, usize); 5] = [
    (
        "cpp/itanium/DemangleTestCases.inc",
        cfg!(feature = "cpp-itanium"),
        29_912,
        24_614,
    ),
    (
        "cpp/msvc/real-torch-2.5.1-cpu-win64-torch_cpu.txt",
        cfg!(feature = "cpp-msvc"),
        57_476,
        54_129,
    ),
    (
        "cpp/legacy/gnu-v2-large.txt",
        cfg!(feature = "cpp-gnu-v2"),
        1_523,
        1_470,
    ),
    (
        "rust/corpus/toolchain-1.100.0-rustc-v0.txt",
        cfg!(feature = "rust"),
        2_000,
        495,
    ),
    (
        "rust/corpus/toolchain-1.75.0-legacy.txt",
        cfg!(feature = "rust"),
        1_180,
        1_180,
    ),
];

#[test]
fn corpus_names_appear_in_the_printed_text() {
    for (file, enabled, named_floor, whole_floor) in CORPORA {
        if enabled && let Some((named, whole)) = agrees_with_text(file) {
            println!("{file}: {named} named, {whole} spelled whole");
            assert!(
                named >= named_floor,
                "{file}: only {named} symbols had a name"
            );
            assert!(
                whole >= whole_floor,
                "{file}: only {whole} paths were checked whole"
            );
        }
    }
}
