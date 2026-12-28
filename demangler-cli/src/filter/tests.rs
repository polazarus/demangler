use super::*;
use std::io::{BufReader, Cursor};

fn filter(input: &[u8]) -> Vec<u8> {
    let whole = filter_by(input, 8192);
    // Where the reads end does not matter.
    for size in [1, 7] {
        assert_eq!(filter_by(input, size), whole);
    }
    whole
}

fn text_of(schemes: &str, input: &str) -> String {
    let mut out = Vec::new();
    let mut input = Cursor::new(input);
    run(&mut input, &mut out, &Reader::test(schemes), false).unwrap();
    String::from_utf8(out).unwrap()
}

fn filter_by(input: &[u8], size: usize) -> Vec<u8> {
    let mut input = BufReader::with_capacity(size, Cursor::new(input));
    let mut out = Vec::new();
    run(&mut input, &mut out, &Reader::test("auto"), false).unwrap();
    out
}

fn text(input: &str) -> String {
    String::from_utf8(filter(input.as_bytes())).unwrap()
}

#[test]
fn names_in_a_text_are_replaced() {
    for (input, expected) in [
        ("0000 T _ZN3Foo3barEv\n", "0000 T Foo::bar()\n"),
        ("call <_Z3foov+0x10>", "call <foo()+0x10>"),
        ("(_Z3foov)\t\"_Z3barv\"", "(foo())\t\"bar()\""),
        ("Was it _Z3foov?", "Was it foo()?"),
        ("It was _Z3foov.\r\n", "It was foo().\r\n"),
        ("jmp _Z3foov@plt", "jmp foo()@plt"),
        ("_Z3foov@@V1", "foo()@@V1"),
        ("_Z3foov.llvm.123", "foo().llvm.123"),
        ("__imp__Z3foov", "__imp_foo()"),
        ("x ?f@@YAXXZ y", "x void __cdecl f(void) y"),
        ("$s4main3fooyyF", "main.foo() -> ()"),
        ("._Z3foov", ".foo()"),
        (".text._Z3foov", ".text._Z3foov"),
        (
            "at ??R<lambda_1>@@QEBAXXZ+0x10",
            "at public: void __cdecl <lambda_1>::operator()(void) const+0x10",
        ),
        (
            "(kfun:a.B#get(kotlin.Int){}kotlin.Int), x",
            "(a.B.get(kotlin.Int): kotlin.Int), x",
        ),
        ("<kfun:a#f(){}+0x10>", "<a.f()+0x10>"),
        ("a.com/x/pkg%2ev1.Make\n", "a.com/x/pkg.v1.Make\n"),
        ("Really?<br>_Z3foov<b>", "Really?<br>foo()<b>"),
    ] {
        assert_eq!(text(input), expected, "{input}");
    }
}

#[test]
fn other_text_is_copied() {
    for input in [
        "",
        "\n\n",
        "main printf file.name e.g. a.b.c What? foo@example.com\n",
        "my ($s, $sys) = \"$s.pm\"; $Sys::x",
        "0__1p+0 4__1__ foo__Fi __firstlineno__ = __2cx; _comp_cmd_koji__build()",
        "$SSH -i \"$SHELL\" $S_",
        "http://a.com/x%20y.z?q=1 \"%2e\" kfun: kfun:x What?<b>",
        "_Z _ZN3fooEQ _ZN3foo",
        "caf\u{e9} \u{1f600}",
    ] {
        assert_eq!(text(input), input);
    }
    let bytes: Vec<u8> = (0..=u8::MAX).cycle().take(5000).collect();
    assert_eq!(filter(&bytes), bytes);
}

/// Long runs do not take more memory than one name may have, and nothing is lost.
#[test]
fn long_runs_are_copied() {
    for size in [LONGEST - 1, LONGEST, LONGEST + 1, 3 * LONGEST] {
        let mut input = b"_Z".to_vec();
        input.resize(size, b'P');
        input.extend_from_slice(b" _Z3foov");
        let mut expected = input.clone();
        expected.truncate(size + 1);
        expected.extend_from_slice(b"foo()");
        assert!(filter_by(&input, 100) == expected, "{size}");
    }
}

#[test]
fn only_names_are_coloured() {
    let mut out = Vec::new();
    let mut input = Cursor::new(b"T _Z3fooi x");
    run(&mut input, &mut out, &Reader::test("auto"), true).unwrap();
    let expected = "T \x1b[1;33mfoo\x1b[0m(\x1b[32mint\x1b[0m) x";
    assert_eq!(String::from_utf8(out).unwrap(), expected);
}

/// A chosen scheme is trusted, and no other is tried.
#[test]
fn the_schemes_can_be_chosen() {
    let input = "_Z1fv ?f@@YAXXZ foo__Fi _RNvC1a1b $sys a__b runtime.f";
    for (schemes, expected) in [
        ("none", input),
        (
            "gnu-v3",
            "f() ?f@@YAXXZ foo__Fi _RNvC1a1b $sys a__b runtime.f",
        ),
        (
            "c++",
            "f() void __cdecl f(void) foo(int) _RNvC1a1b $sys a(bool) runtime.f",
        ),
        (
            "rust,msvc",
            "_Z1fv void __cdecl f(void) foo__Fi a::b $sys a__b runtime.f",
        ),
        (
            "swift",
            "_Z1fv ?f@@YAXXZ foo__Fi _RNvC1a1b Swift a__b runtime.f",
        ),
    ] {
        assert_eq!(text_of(schemes, input), expected, "{schemes}");
    }
    assert_eq!(text_of("gnat", "a__b"), "a.b");
    // The first that accepts the name wins, and Go accepts any.
    assert_eq!(text_of("ada,go", "a__b"), "a.b");
    assert_eq!(text_of("go,ada", "a__b"), "a__b");
}

/// Long text without spaces takes neither memory nor the square of its length.
#[test]
fn hostile_text_is_copied_in_bounds() {
    for piece in [
        "kfun:",
        "kfun:a#f(",
        "?<a>",
        "?<",
        "a/",
        "a%2e/",
        "%2e",
        "._Z",
        "Z1f<",
        "(((",
        "$s4main",
        "<>",
        "?a@@YAX",
        "_",
    ] {
        let input = piece.repeat(200_000 / piece.len());
        assert_eq!(text(&input).len(), input.len(), "{piece}");
    }
    // Names are found on both sides of where a long run is cut.
    let input = "_Z1fv,".repeat(50_000);
    assert_eq!(
        filter_by(input.as_bytes(), 8192),
        "f(),".repeat(50_000).into_bytes()
    );
}
