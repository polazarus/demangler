//! What every scheme does in the same way.
#![cfg_attr(
    not(any(
        feature = "rust",
        feature = "swift",
        feature = "go",
        feature = "objc",
        feature = "kotlin-native",
        feature = "d",
        feature = "jni",
        feature = "ada",
        feature = "fortran",
        feature = "delphi",
        feature = "ocaml",
        feature = "cpp-itanium",
        feature = "cpp-msvc",
        feature = "cpp-gnu-v2"
    )),
    expect(unused_imports, unused_macros, reason = "no backend is compiled")
)]

use demangler::{Budget, Demangler, Error, Language, ParseErrorKind, Scheme};

/// A backend's own `parse`, as text.
type Parse = fn(&[u8]) -> Result<String, ParseErrorKind>;

macro_rules! parse {
    ($module:ident) => {
        |symbol| {
            demangler::$module::parse(symbol, Budget::default())
                .map(|ast| ast.to_string())
                .map_err(|error| error.kind())
        }
    };
}

/// A name of each scheme.
const NAMES: &[(Scheme, &str, Parse)] = &[
    #[cfg(feature = "cpp-itanium")]
    (Scheme::CppItanium, "_Z3foov", parse!(cpp)),
    #[cfg(feature = "cpp-msvc")]
    (Scheme::CppMsvc, "?f@@YAXXZ", parse!(cpp)),
    #[cfg(feature = "cpp-gnu-v2")]
    (Scheme::CppGnuV2, "foo__Fi", parse!(cpp)),
    #[cfg(feature = "rust")]
    (Scheme::RustV0, "_RNvCs1234_7mycrate3foo", parse!(rust)),
    #[cfg(feature = "rust")]
    (
        Scheme::RustLegacy,
        "_ZN3foo3bar17h0123456789abcdefE",
        parse!(rust),
    ),
    #[cfg(feature = "swift")]
    (Scheme::SwiftStable, "$s4main3fooyyF", parse!(swift)),
    #[cfg(feature = "swift")]
    (Scheme::SwiftLegacy, "_TF4main3fooFT_T_", parse!(swift)),
    #[cfg(feature = "go")]
    (Scheme::Go, "main.foo", parse!(go)),
    #[cfg(feature = "objc")]
    (Scheme::ObjC, "-[Foo bar]", parse!(objc)),
    #[cfg(feature = "kotlin-native")]
    (
        Scheme::KotlinNative,
        "kfun:foo#bar(){}",
        parse!(kotlin_native),
    ),
    #[cfg(feature = "d")]
    (Scheme::D, "_D3foo3barFZv", parse!(d)),
    #[cfg(feature = "jni")]
    (Scheme::Jni, "Java_a_B_c", parse!(jni)),
    #[cfg(feature = "ada")]
    (Scheme::Ada, "pkg__foo", parse!(ada)),
    #[cfg(feature = "fortran")]
    (Scheme::Fortran, "__foo_MOD_bar", parse!(fortran)),
    #[cfg(feature = "delphi")]
    (Scheme::Delphi, "FOO_$$_BAR$LONGINT", parse!(delphi)),
    #[cfg(feature = "ocaml")]
    (Scheme::OCaml, "camlFoo.bar_12", parse!(ocaml)),
];

#[test]
fn a_backend_takes_the_names_that_the_demangler_takes() {
    for &(scheme, name, parse) in NAMES {
        for suffix in [
            "",
            ".llvm.12AB",
            "@@V1",
            "@V1.llvm.12AB",
            ".llvm.12AB@@V1",
            ".cold",
        ] {
            let symbol = format!("{name}{suffix}");
            let forced = Demangler::new()
                .demangle_with_scheme(scheme, &symbol)
                .map(|result| result.to_string())
                .map_err(|error| error.parse_error().unwrap().kind());
            assert_eq!(parse(symbol.as_bytes()), forced, "{scheme}: {symbol}");
        }
    }
}

#[test]
fn a_name_of_another_scheme_is_not_in_this_scheme() {
    let kind = |scheme, symbol: &str| {
        Demangler::new()
            .demangle_with_scheme(scheme, symbol)
            .map_err(|error| error.parse_error().unwrap().kind())
            .map(|result| result.to_string())
    };
    for &(scheme, ..) in NAMES {
        // Names without a prefix have only a grammar.
        if matches!(scheme, Scheme::Go | Scheme::Ada) {
            continue;
        }
        for other in ["", "main", "?", "-", "_Z", "_R", "$s", "_T", "é"] {
            // A prefix of the scheme itself, and nothing after it.
            if matches!(
                (scheme, other),
                (Scheme::CppItanium | Scheme::RustLegacy, "_Z")
                    | (Scheme::CppMsvc, "?")
                    | (Scheme::RustV0, "_R")
                    | (Scheme::SwiftStable | Scheme::Delphi, "$s")
                    | (Scheme::SwiftLegacy, "_T")
            ) {
                assert!(kind(scheme, other).is_err(), "{scheme}: {other:?}");
                continue;
            }
            assert_eq!(
                kind(scheme, other),
                Err(ParseErrorKind::NotThisScheme),
                "{scheme}: {other:?}"
            );
        }
    }
}

#[test]
fn a_scheme_that_is_not_compiled_in_says_so() {
    let demangler = Demangler::new();
    for (scheme, compiled) in [
        (Scheme::CppItanium, cfg!(feature = "cpp-itanium")),
        (Scheme::CppMsvc, cfg!(feature = "cpp-msvc")),
        (Scheme::CppHp, cfg!(feature = "cpp-gnu-v2")),
        (Scheme::RustV0, cfg!(feature = "rust")),
        (Scheme::SwiftStable, cfg!(feature = "swift")),
        (Scheme::Go, cfg!(feature = "go")),
        (Scheme::OCaml, cfg!(feature = "ocaml")),
    ] {
        let error = demangler.demangle_with_scheme(scheme, "9").unwrap_err();
        assert_eq!(error == Error::NotCompiled { scheme }, !compiled);
        assert_eq!(error.scheme(), Some(scheme));
    }
    let error = demangler
        .demangle_with_language(Language::Rust, "9")
        .unwrap_err();
    if cfg!(feature = "rust") {
        assert_eq!(error, Error::NoMatchingScheme);
    } else {
        assert!(matches!(error, Error::NotCompiled { .. }));
        assert_eq!(
            error.to_string(),
            format!(
                "support for {} symbols is not compiled in",
                error.scheme().unwrap()
            )
        );
    }
}

#[cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "d",
    feature = "rust"
))]
#[test]
fn a_function_literal_is_a_closure() {
    use demangler::SymbolKind as Kind;

    let cases: &[(&str, Kind)] = &[
        #[cfg(feature = "cpp-itanium")]
        ("_ZZ3foovENKUlvE_clEv", Kind::Closure),
        #[cfg(feature = "cpp-itanium")]
        ("_ZZ3foovENKUlT_E0_clIiEEDaS_", Kind::Closure),
        #[cfg(feature = "cpp-itanium")]
        ("_ZZ3foovENKUlvE_clEv.cold", Kind::Closure),
        #[cfg(feature = "cpp-itanium")]
        ("_ZNK3FooclEv", Kind::Function),
        #[cfg(feature = "cpp-itanium")]
        ("_ZZ3foovENUlvE_8__invokeEv", Kind::Function),
        #[cfg(feature = "cpp-msvc")]
        (
            "??R<lambda_0123456789abcdef0123456789abcdef>@@QEBA@XZ",
            Kind::Closure,
        ),
        #[cfg(feature = "cpp-msvc")]
        ("??RFoo@@QEBAXXZ", Kind::Function),
        #[cfg(feature = "d")]
        ("_D3foo3barFZ9__lambda1FZv", Kind::Closure),
        #[cfg(feature = "d")]
        ("_D3foo3barFZ7__lambdFZv", Kind::Function),
        #[cfg(feature = "rust")]
        ("_RNCNvCs1234_7mycrate3foo0B3_", Kind::Closure),
        #[cfg(feature = "cpp-itanium")]
        ("_Z3foov", Kind::Function),
    ];
    for &(symbol, kind) in cases {
        let demangled = Demangler::new()
            .demangle(symbol)
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert_eq!(demangled.symbol().unwrap().kind(), kind, "{symbol}");
    }
}

#[test]
fn names_can_be_padded() {
    assert_eq!(format!("[{:<6}]", Language::Go), "[Go    ]");
    assert_eq!(format!("[{:>4}]", Scheme::C), "[   C]");
    assert_eq!(format!("[{:<6}]", demangler::BudgetKind::Work), "[work  ]");
}

#[cfg(feature = "d")]
#[test]
fn the_debug_text_of_an_error_has_no_false_offset() {
    let error = demangler::d::parse(b"main", Budget::default()).unwrap_err();
    assert_eq!(
        format!("{error:?}"),
        "ParseError { kind: NotThisScheme, offset: None }"
    );
}
