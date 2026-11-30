//! The linker suffixes `Demangler` strips are reported on the result.

use demangler::Demangler;

/// Demangle `symbol` and return its text and both reported suffixes.
fn split(symbol: &str) -> (String, Option<String>, Option<String>) {
    let demangled = Demangler::new()
        .demangle(symbol)
        .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
    (
        demangled.to_string(),
        demangled.thin_lto_suffix().map(str::to_owned),
        demangled.version_suffix().map(text),
    )
}

fn owned(
    text: &str,
    thin_lto: Option<&str>,
    version: Option<&str>,
) -> (String, Option<String>, Option<String>) {
    (
        text.to_owned(),
        thin_lto.map(str::to_owned),
        version.map(str::to_owned),
    )
}

#[test]
fn undecorated_names_report_no_suffix() {
    assert_eq!(split("main"), owned("main", None, None));
    // A pass-through name keeps every byte, so nothing was stripped.
    assert_eq!(
        split("main@@GLIBC_2.2.5"),
        owned("main@@GLIBC_2.2.5", None, None)
    );
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn itanium_reports_both_suffixes() {
    assert_eq!(
        split("_Z3foov.llvm.9D1C9369"),
        owned("foo()", Some(".llvm.9D1C9369"), None)
    );
    assert_eq!(
        split("_Z3foov@@GLIBCXX_3.4"),
        owned("foo()", None, Some("@@GLIBCXX_3.4"))
    );
    // A version after the ThinLTO ending, as `ld` writes it.
    assert_eq!(
        split("__Z3foov.llvm.9D1C9369@@16"),
        owned("foo()", Some(".llvm.9D1C9369"), Some("@@16"))
    );
    // A version before it.
    assert_eq!(
        split("_Z3foov@V1.llvm.9D1C9369"),
        owned("foo()", Some(".llvm.9D1C9369"), Some("@V1"))
    );
    // A clone suffix is mangling, not a linker suffix.
    assert_eq!(
        split("_Z3foov.constprop.0"),
        owned("foo() (.constprop.0)", None, None)
    );
}

#[cfg(feature = "cpp-msvc")]
#[test]
fn microsoft_names_keep_their_at_signs() {
    let demangled = Demangler::new().demangle("?foo@@YAXXZ").unwrap();
    assert_eq!(demangled.scheme(), demangler::Scheme::CppMsvc);
    assert_eq!(demangled.version_suffix(), None);
    assert_eq!(demangled.thin_lto_suffix(), None);
    let demangled = Demangler::new().demangle("?foo@@YAXXZ.llvm.1234").unwrap();
    assert_eq!(demangled.thin_lto_suffix(), Some(".llvm.1234"));
    assert_eq!(demangled.version_suffix(), None);
}

#[cfg(feature = "rust")]
#[test]
fn rust_reports_both_suffixes() {
    assert_eq!(
        split("_ZN4test4main17h1234567890abcdefE.llvm.AB12@@16"),
        owned(
            "test::main::h1234567890abcdef",
            Some(".llvm.AB12"),
            Some("@@16")
        )
    );
}

#[cfg(feature = "swift")]
#[test]
fn swift_reports_the_thin_lto_suffix() {
    assert_eq!(
        split("$s4main3fooyySiF.llvm.12AB"),
        owned("main.foo(Swift.Int) -> ()", Some(".llvm.12AB"), None)
    );
}

#[cfg(feature = "d")]
#[test]
fn a_tree_kept_from_detection_reports_its_suffixes() {
    // Detection parses D names and keeps the tree.
    let (text, thin_lto, version) = split("_D4test3fooFZv.llvm.1234@@16");
    assert_eq!(thin_lto.as_deref(), Some(".llvm.1234"));
    assert_eq!(version.as_deref(), Some("@@16"));
    assert_eq!(text, split("_D4test3fooFZv").0);
}

#[cfg(feature = "objc")]
#[test]
fn objective_c_reports_both_suffixes() {
    let (_, thin_lto, version) = split("_OBJC_CLASS_$_Foo@V.llvm.9D1C9369");
    assert_eq!(thin_lto.as_deref(), Some(".llvm.9D1C9369"));
    assert_eq!(version.as_deref(), Some("@V"));
}

#[cfg(feature = "go")]
#[test]
fn go_names_keep_every_byte() {
    let demangled = Demangler::new()
        .demangle_with_scheme(demangler::Scheme::Go, "main.main")
        .unwrap();
    assert_eq!(demangled.thin_lto_suffix(), None);
    assert_eq!(demangled.version_suffix(), None);
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn forced_schemes_and_selections_report_suffixes() {
    let forced = Demangler::new()
        .demangle_with_scheme(demangler::Scheme::CppItanium, "_Z3foov.llvm.1234@@16")
        .unwrap();
    assert_eq!(forced.thin_lto_suffix(), Some(".llvm.1234"));
    assert_eq!(forced.version_suffix(), Some(&b"@@16"[..]));
    let selected = Demangler::new()
        .selection()
        .allow_schemes(&[demangler::Scheme::CppItanium])
        .demangle("_Z3foov@@16")
        .unwrap();
    assert_eq!(selected.version_suffix(), Some(&b"@@16"[..]));
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn a_version_from_raw_bytes_need_not_be_utf8() {
    let demangled = Demangler::new()
        .demangle_bytes(b"_Z3foov@\xff.llvm.12")
        .unwrap();
    assert_eq!(demangled.to_string(), "foo()");
    assert_eq!(demangled.thin_lto_suffix(), Some(".llvm.12"));
    assert_eq!(demangled.version_suffix(), Some(&b"@\xff"[..]));
    let after = Demangler::new()
        .demangle_bytes(b"_Z3foov.llvm.12@\xff")
        .unwrap();
    assert_eq!(after.to_string(), "foo()");
    assert_eq!(after.thin_lto_suffix(), Some(".llvm.12"));
    assert_eq!(after.version_suffix(), Some(&b"@\xff"[..]));
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn a_named_version_after_the_thin_lto_suffix_is_stripped() {
    assert_eq!(
        split("_Z3foov.llvm.1234@@GLIBCXX_3.4"),
        owned("foo()", Some(".llvm.1234"), Some("@@GLIBCXX_3.4"))
    );
}
