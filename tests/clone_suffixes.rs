//! What GCC and LLVM add to the name of a copy or part of a function (`.cold`,
//! `.part.0`) is kept, and never changes which scheme a name is.

use demangler::{Demangler, Scheme};

const SUFFIXES: [&str; 5] = [
    ".cold",
    ".cold.1",
    ".part.0",
    ".constprop.0.isra.0",
    ".lto_priv.0",
];

/// Schemes that print a suffix in parentheses.
const PARENTHESES: &[(Scheme, &str)] = &[
    #[cfg(feature = "cpp-itanium")]
    (Scheme::CppItanium, "_ZN3foo3barEv"),
    #[cfg(feature = "cpp-msvc")]
    (Scheme::CppMsvc, "?bar@foo@@YAXXZ"),
    #[cfg(feature = "cpp-gnu-v2")]
    (Scheme::CppGnuV2, "bar__3fooi"),
    #[cfg(feature = "cpp-gnu-v2")]
    (Scheme::CppEdg, "foo__tm__2_i"),
    #[cfg(feature = "d")]
    (Scheme::D, "_D3foo3barFZv"),
    #[cfg(feature = "objc")]
    (Scheme::ObjC, "-[Foo bar:]"),
    #[cfg(feature = "kotlin-native")]
    (Scheme::KotlinNative, "kfun:foo#bar(kotlin.Int){}"),
    #[cfg(feature = "jni")]
    (Scheme::Jni, "Java_foo_Bar_baz__I"),
    #[cfg(feature = "ada")]
    (Scheme::Ada, "ada__text_io__put"),
    #[cfg(feature = "fortran")]
    (Scheme::Fortran, "__foo_MOD_bar"),
    #[cfg(feature = "delphi")]
    (Scheme::Delphi, "FOO_$$_BAR$LONGINT"),
    #[cfg(feature = "ocaml")]
    (Scheme::OCaml, "caml_ba_compare"),
];

/// Schemes that print it as their own tools do.
const VERBATIM: &[(Scheme, &str)] = &[
    (Scheme::C, "main"),
    (Scheme::Unknown, "_start"),
    #[cfg(feature = "rust")]
    (Scheme::RustLegacy, "_ZN3foo3bar17h0123456789abcdefE"),
    #[cfg(feature = "rust")]
    (Scheme::RustV0, "_RNvCs1234_7mycrate3foo"),
    #[cfg(feature = "go")]
    (Scheme::Go, "net/http.(*Server).Serve"),
];

#[test]
fn every_scheme_keeps_the_suffix() {
    let demangler = Demangler::new();
    let text = |scheme, symbol: &str| {
        assert_eq!(Scheme::detect(symbol), scheme, "{symbol}");
        let result = demangler
            .demangle(symbol)
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert_eq!(result.scheme(), scheme, "{symbol}");
        result.to_string()
    };
    for suffix in SUFFIXES {
        for &(scheme, symbol) in PARENTHESES {
            let expected = format!("{} ({suffix})", text(scheme, symbol));
            assert_eq!(text(scheme, &format!("{symbol}{suffix}")), expected);
        }
        for &(scheme, symbol) in VERBATIM {
            let expected = format!("{}{suffix}", text(scheme, symbol));
            assert_eq!(text(scheme, &format!("{symbol}{suffix}")), expected);
        }
    }
}

#[cfg(feature = "fortran")]
#[test]
fn a_tree_reports_its_suffix() {
    let ast = demangler::fortran::parse(b"foo_.constprop.0", demangler::Budget::default()).unwrap();
    assert_eq!(ast.suffix(), ".constprop.0");
    assert_eq!(ast.root().text(), Some(&b"foo"[..]));
    let ast = demangler::fortran::parse(b"foo_", demangler::Budget::default()).unwrap();
    assert_eq!(ast.suffix(), "");
}

#[cfg(feature = "objc")]
#[test]
fn an_instance_variable_named_cold_has_no_suffix() {
    let ast =
        demangler::objc::parse(b"_OBJC_IVAR_$_Foo.cold", demangler::Budget::default()).unwrap();
    assert_eq!(ast.suffix(), "");
    assert_eq!(ast.to_string(), "Objective-C ivar Foo.cold");
}

#[cfg(feature = "kotlin-native")]
#[test]
fn a_field_named_cold_has_no_suffix() {
    let ast =
        demangler::kotlin_native::parse(b"kfield:foo.cold", demangler::Budget::default()).unwrap();
    assert_eq!(ast.suffix(), "");
}

#[cfg(feature = "go")]
#[test]
fn a_go_function_named_cold_is_read_when_asked_for() {
    let demangled = Demangler::new()
        .demangle_with_scheme(Scheme::Go, "main.cold")
        .unwrap();
    assert_eq!(demangled.to_string(), "main.cold");
}
