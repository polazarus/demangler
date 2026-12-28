//! `Demangled::write_parts`: the same text as `Display`, with what each piece is.

#![cfg(all(
    feature = "ada",
    feature = "cpp-gnu-v2",
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "d",
    feature = "delphi",
    feature = "fortran",
    feature = "go",
    feature = "jni",
    feature = "kotlin-native",
    feature = "objc",
    feature = "ocaml",
    feature = "rust",
    feature = "swift"
))]

use demangler::{Demangled, Demangler, Role};
use std::fmt::Write;

const REFS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/refs/");

/// The pieces of the text, those next to each other with the same role joined.
fn parts(demangled: &Demangled<'_>) -> Vec<(Role, String)> {
    let mut parts: Vec<(Role, String)> = Vec::new();
    demangled
        .write_parts(&mut |role, text| {
            match parts.last_mut() {
                Some((last, joined)) if *last == role => joined.push_str(text),
                _ => parts.push((role, text.to_string())),
            }
            Ok(())
        })
        .unwrap();
    parts
}

/// The text with a letter for the role of each piece: `s<foo>::n<bar>`.
fn marked(symbol: &str) -> String {
    let demangled = Demangler::new().demangle(symbol).unwrap();
    let mut out = String::new();
    for (role, text) in parts(&demangled) {
        let letter = match role {
            Role::Name => 'n',
            Role::Scope => 's',
            Role::Type => 't',
            Role::Qualifier => 'q',
            Role::Suffix => 'x',
            _ => {
                out.push_str(&text);
                continue;
            }
        };
        write!(out, "{letter}[{text}]").unwrap();
    }
    out
}

#[test]
fn pieces_have_the_text_of_display() {
    let demangler = Demangler::new();
    let mut checked = 0;
    for (file, column) in [
        ("field/names.tsv", 1),
        ("cpp/msvc/exception-tables.tsv", 0),
        ("cpp/msvc/real-torch-2.5.1-cpu-win64-fbgemm.txt", 0),
        ("ocaml/corpus/ocaml4.tsv", 1),
    ] {
        let Ok(text) = std::fs::read_to_string(format!("{REFS}{file}")) else {
            eprintln!("skipping: {file} not found");
            return;
        };
        for line in text.lines().filter(|line| !line.starts_with('#')) {
            let Some(symbol) = line.split('\t').nth(column) else {
                continue;
            };
            let Ok(result) = demangler.demangle(symbol) else {
                continue;
            };
            let parts = parts(&result);
            let joined: String = parts.iter().map(|(_, text)| text.as_str()).collect();
            assert_eq!(joined, result.to_string(), "{symbol}");
            // The name alone can be printed too.
            let mut name = String::new();
            write!(name, "{}", result.without_parameters()).unwrap();
            assert!(!name.is_empty(), "{symbol}");
            checked += 1;
        }
    }
    assert!(checked >= 10_800, "{checked}");
}

/// The piece that is the symbol's name is what the symbol view gives.
#[test]
fn the_name_is_that_of_the_symbol_view() {
    let Ok(text) = std::fs::read_to_string(format!("{REFS}field/names.tsv")) else {
        return;
    };
    let demangler = Demangler::new();
    let mut found = 0;
    for symbol in text.lines().filter_map(|line| line.split('\t').nth(1)) {
        let Ok(result) = demangler.demangle(symbol) else {
            continue;
        };
        let Some(name) = result.symbol().and_then(|info| info.name()) else {
            continue;
        };
        let name = name.to_string();
        found += usize::from(
            parts(&result)
                .iter()
                .any(|(role, text)| *role == Role::Name && text.contains(&name)),
        );
    }
    // The others have no name of their own that is printed, such as the marker of an
    // OCaml unit, or spell it in another way, such as the constructor of a lambda.
    assert!(found >= FOUND, "{found}");
}

/// Names of the field corpus whose own name is a piece. Raise it; never lower it.
const FOUND: usize = 3_900;

#[test]
fn pieces_have_their_role() {
    for (symbol, expected) in [
        (
            "_ZNK3app5Cache4findERKSsPS0_",
            "s[app]::s[Cache]::n[find](t[std::string]q[ const&], s[app]::s[Cache]q[*]) q[const]",
        ),
        (
            "_ZNSt6vectorIiSaIiEE9push_backERKi",
            "s[std]::s[vector]<t[int], t[std::allocator]<t[int]>>::n[push_back](t[int]q[ const&])",
        ),
        ("_ZN3FooIiED1Ev", "s[Foo]<t[int]>::n[~Foo]()"),
        ("_ZTV3Foo", "vtable for n[Foo]"),
        ("_Z1fPFivE", "n[f](t[int] q[(*)]())"),
        ("_ZN3foo3barEv.cold", "s[foo]::n[bar]()x[ (.cold)]"),
        (
            "?find@Cache@app@@QEBAPEAV12@AEBVKey@2@@Z",
            "q[public:] q[class ]s[app]::s[Cache]q[ *] q[__cdecl] s[app]::s[Cache]::n[find](q[class ]s[app]::s[Key]q[ const &]) q[const]",
        ),
        (
            "??1?$Foo@H@ns@@UEAA@XZ",
            "q[public:] q[virtual] q[__cdecl] s[ns]::s[Foo]<t[int]>::n[~Foo]<t[int]>(void)",
        ),
        (
            "$unwind$2$?f@@YAXXZ",
            "unwind info 2 for t[void] q[__cdecl] n[f](void)",
        ),
        (
            "foo__3BarPCci",
            "s[Bar]::n[foo](t[char]q[ const *], t[int])",
        ),
        ("_$_3Foo", "s[Foo]::n[~Foo](void)"),
        (
            "_RNvMs_Cs1234_7mycrateNtB4_3Foo3bar",
            "<s[mycrate][3c1c0]::s[Foo]>::n[bar]",
        ),
        (
            "_ZN4main4main17h0123456789abcdefE",
            "s[main]::n[main]::h0123456789abcdef",
        ),
        (
            "_RNCNvCs1234_7mycrate4main0B3_",
            "s[mycrate][3c1c0]::s[main]::n[{closure#0}]",
        ),
        (
            "$sSS7cStringSSSPys4Int8VG_tcfC",
            "s[Swift].s[String].n[init](cString: s[Swift].s[UnsafePointer]<s[Swift].s[Int8]>) -> s[Swift].s[String]",
        ),
        (
            "$s4main3fooyyFyycfU_",
            "n[closure #1] () -> () in s[main].s[foo]() -> ()",
        ),
        (
            "_D3std5stdio7writelnFAyaZv",
            "s[std].s[stdio].n[writeln](q[immutable](t[char])[])",
        ),
        ("main.(*T).Method.func1", "s[main].(*s[T]).n[Method.func1]"),
        ("Java_com_example_Foo_bar", "s[com.example.Foo].n[bar]"),
        ("camlStdlib__List.map_569", "s[Stdlib__List].n[map]"),
        ("main", "n[main]"),
        ("-[Foo bar:]", "-[s[Foo] n[bar:]]"),
    ] {
        assert_eq!(marked(symbol), expected, "{symbol}");
    }
}

/// The text without the signature of the function that the symbol is.
#[test]
fn a_function_can_be_its_name_alone() {
    for (symbol, expected) in [
        ("_ZNK3foo3barEi", "foo::bar"),
        ("_ZNK1A1fIiEEvT_", "A::f<int>"),
        ("_ZNK1AcvT_IiEEv", "A::operator int<int>"),
        ("_ZN3foo3barB5cxx11Ev.cold", "foo::bar[abi:cxx11]"),
        (
            "_ZZN3foo3barEvENKUliE_clEi",
            "foo::bar()::'lambda'(int)::operator()",
        ),
        // These are not functions.
        ("_ZThn8_N3Foo3barEv", "non-virtual thunk to Foo::bar()"),
        ("_ZZ1fvE1x", "f()::x"),
        ("_ZTV3Foo", "vtable for Foo"),
        (
            "?find@Cache@app@@QEBAPEAV12@AEBVKey@2@@Z",
            "app::Cache::find",
        ),
        ("??0Foo@ns@@QEAA@XZ", "ns::Foo::Foo"),
        ("??BFoo@@QEAAHXZ", "Foo::operator int"),
        ("?x@S@@2HB", "public: static int const S::x"),
        ("foo__3BarPCci", "Bar::foo"),
        ("_D3std5stdio7writelnFAyaZv", "std.stdio.writeln"),
        ("Java_com_example_Foo_bar__I", "com.example.Foo.bar"),
        ("kfun:a.B#get(kotlin.Int){}kotlin.Int", "a.B.get"),
        ("$s4main3FooV3bar1xySi_tF", "main.Foo.bar"),
        ("$sSS7cStringSSSPys4Int8VG_tcfC", "Swift.String.init"),
        ("$s4main3fooyyFyycfU_", "closure #1 in main.foo() -> ()"),
        ("_RNvC1a1b.cold", "a::b"),
        ("main", "main"),
    ] {
        let result = Demangler::new().demangle(symbol).unwrap();
        let result = result.without_parameters();

        assert_eq!(result.to_string(), expected, "{symbol}");
        let joined: String = parts(&result).into_iter().map(|(_, text)| text).collect();
        assert_eq!(joined, expected, "{symbol}");
    }
}

/// Only Rust names have a hash to omit.
#[test]
fn a_hash_can_be_omitted() {
    for (symbol, expected, compact) in [
        ("_RNvCs1234_5krate3foo", "krate::foo", "krate::foo"),
        (
            "_RINvCs1234_5krate3fooNtCs5678_5other1TKj3_E",
            "krate::foo::<other::T, 3usize>",
            "krate::foo::<other::T, 3>",
        ),
        (
            "_ZN5krate3foo17h0123456789abcdefE",
            "krate::foo",
            "krate::foo",
        ),
        ("_ZN3foo3barEv", "foo::bar()", "foo::bar()"),
    ] {
        let result = Demangler::new().demangle(symbol).unwrap().without_hash();

        assert_eq!(result.to_string(), expected, "{symbol}");
        assert_eq!(format!("{result:#}"), compact, "{symbol}");
        let joined: String = parts(&result).into_iter().map(|(_, text)| text).collect();
        assert_eq!(joined, expected, "{symbol}");
    }
    // The compact form of a function's name alone has no hash either.
    let result = Demangler::new().demangle("_RNvCs1234_5krate3foo").unwrap();
    assert_eq!(format!("{:#}", result.without_parameters()), "krate::foo");
}
