use alloc::string::ToString;

use super::*;

#[test]
fn detects_go_names() {
    for name in [
        "fmt.Println",
        "main.main",
        "runtime.memmove.abi0",
        "runtime.(*mLockProfile).captureStack",
        "example.com/demangle/corpus/pkg%2ev1.Make",
        "type:.eq.main.Pair[string,int]",
        "type:.eqfunc96",
        "type:.hashfunc.go/types.importKey",
        "type:*",
        "go:itab.*os.File,io.Writer",
        "go:string.\"hello\"",
        "go.shape.int",
        "go.shape.struct { x int }",
        "cmp.Compare[go.shape.struct { x int }]",
        "$f64.3ff0000000000000",
        "internal/sync.(*HashTrieMap[go.shape.interface {},go.shape.interface {}]).Load",
        "internal/sync..dict.HashTrieMap[interface {},interface {}]",
        "gclocals·+ISnmBhJ1y+frD3sAmLgtg==",
        "runtime..stmp_31<1>",
        "fmt.(*pp).printArg.jump41<1>",
        "regexp.(*onePassInst).regexp/syntax.op",
        "runtime.(*sweepLocked).sweep.(*mheap).freeSpan.func3",
    ] {
        assert!(is_go(name.as_bytes()), "{name}");
    }
}

#[test]
fn rejects_non_go_names() {
    for name in [
        "",
        "main",
        "memcpy",
        "_start",
        "12345",
        "_ZN3Foo3barEv",
        "_RNvC4test4main",
        "?foo@@YAXXZ",
        "$s4main3fooSi_yF",
        "$nope",
        "foo.bar baz",
        "foo.bar(baz)",
        "_ZN3fooE.llvm.9D1C9369",
        "foo.llvm.9D1C9369",
        "l_.str.45",
        "l___const.main.table",
        "__GLOBAL__sub_I_azurefs.cc",
    ] {
        assert!(!is_go(name.as_bytes()), "{name}");
    }
}

#[test]
fn detection_keeps_unicode_and_escapes_invalid_bytes() {
    // A valid Unicode identifier is a Go name, not a byte-error.
    assert!(is_go("pkg.Föö".as_bytes()));
    assert!(is_go("runtime.memequal64·f".as_bytes()));
    // Bytes that are not UTF-8 do not make a Go-shaped name stop being Go.
    assert!(is_go(b"pkg.F\xffoo"));
    assert!(is_go(b"type:.eq.pkg.F\xffoo"));
    assert!(!is_go(b"main"));
    assert!(!is_go(b"foo.bar baz"));
}

#[test]
fn never_panics_on_arbitrary_input() {
    const CHARSET: &[u8] = b"abcXYZ019._()[]{},:*/%+-<>;= \"\\\xC2\xB7";
    let mut state = 0x1234_5678_u64;
    let mut next = || {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 33) as usize
    };
    for _ in 0..20_000 {
        let len = next() % 48;
        let mut bytes = alloc::vec::Vec::with_capacity(len);
        for _ in 0..len {
            bytes.push(CHARSET[next() % CHARSET.len()]);
        }
        if let Ok(text) = core::str::from_utf8(&bytes) {
            let _ = parse_bytes_with_budget(text.as_bytes(), crate::Scheme::Go.default_budget());
            let _ = is_go(text.as_bytes());
        }
    }
}

#[test]
fn never_panics_on_truncated_names() {
    for name in [
        "runtime.(*HashTrieMap[go.shape.struct { x int }]).Load.func1",
        "runtime.memequal64·f",
        "go:itab.*os.File,io.Writer",
        "type:.namedata.*func() int-",
        "gclocals·+ISnmBhJ1y+frD3sAmLgtg==",
        "example.com/x..stmp_31<1>",
        "fmt.(*pp).printArg.jump41<1>",
        "type:.eqfunc.go/types.importKey",
        "text/template.(*Template).text/template/parse.action.arginfo1<1>",
    ] {
        for end in 0..=name.len() {
            if let Some(prefix) = name.get(..end) {
                let _ =
                    parse_bytes_with_budget(prefix.as_bytes(), crate::Scheme::Go.default_budget());
            }
        }
    }
}

fn print(name: &str) -> alloc::string::String {
    parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget())
        .map_or_else(|error| alloc::format!("{error:?}"), |ast| ast.to_string())
}

#[test]
fn reads_names_of_gccs_compiler() {
    for (name, expected) in [
        ("archive_1tar.Header..d", "archive/tar.Header..d"),
        ("runtime.__arpd__request..d", "runtime._arpd_request..d"),
        ("bool..p", "bool..p"),
        (
            "archive_1tar.Header.allowedFormats..func1..f",
            "archive/tar.Header.allowedFormats..func1..f",
        ),
        (
            "internal_1xcoff.NewArchive..func1.isra.0",
            "internal/xcoff.NewArchive..func1.isra.0",
        ),
        ("bufio..import", "bufio..import"),
        ("type.._2_2_2gob_0decEngine", "type..***gob.decEngine"),
        (
            "type.._6100_7unsafe_0Pointer..g",
            "type..[100]unsafe.Pointer..g",
        ),
        (
            "pimt..interface_4Read_bfunc_8_9_5..io_0T",
            "pimt..interface{Read func()}..io.T",
        ),
        ("imt..io.Reader..os.File", "imt..io.Reader..os.File"),
        ("go..C12", "go..C12"),
        ("m._xe9_u4e16..f", "m.é世..f"),
    ] {
        assert!(is_go(name.as_bytes()), "{name}");
        assert_eq!(print(name), expected, "{name}");
    }
    // Not an escape, no name, a digit first, an unknown suffix, no unnamed type.
    for name in [
        "a._z..f",
        "a._u4e1..f",
        "a..b..f",
        "1a.b..f",
        "a.b..x",
        "a.b..func",
        "type..int",
        "imt..a",
        "a.b..",
    ] {
        assert!(
            parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).is_err(),
            "{name}"
        );
    }
    // A closure of the Go toolchain, in a package with an underscore.
    assert_eq!(print("a_1b.glob..func1"), "a_1b.glob..func1");
}

#[test]
fn reads_names_from_before_go_1_20() {
    for (name, expected) in [
        ("type.*[]uint8", "type:*[]uint8"),
        ("type.struct { x int }", "type:struct { x int }"),
        ("type..eq.main.Pair", "type:.eq.main.Pair"),
        ("type..namedata.*T-", "type:.namedata.*T-"),
        ("go.itab.*os.File,io.Reader", "go:itab.*os.File,io.Reader"),
        ("go.link.pkghashbytes.a/b", "go:link.pkghashbytes.a/b"),
        ("go.buildid", "go:buildid"),
        ("type.1aHUSr2f", "type:1aHUSr2f"),
        ("type..pv/nRKLf", "type:.pv/nRKLf"),
        ("fmt.glob..func1·f", "fmt.glob..func1.f"),
        // The domain name and the package, not the prefix.
        ("go.opencensus.io/tag.New", "go.opencensus.io/tag.New"),
        ("go.(**mspan).runtime.base", "go.(**mspan).runtime.base"),
    ] {
        assert!(is_go(name.as_bytes()), "{name}");
        assert_eq!(print(name), expected, "{name}");
    }
    // A static variable of a C function.
    assert!(!is_go(b"type.12345678"));
}

#[test]
fn reads_hashed_types_and_unicode_names() {
    for name in [
        "type:.6C8muNxS",
        "type:1aHUSr2f",
        "a/b.vfsgen۰File.Name",
        "unique.Map[net/netip.addrDetail].internal/concurrent.iter",
    ] {
        assert!(is_go(name.as_bytes()), "{name}");
        assert_eq!(print(name), name);
    }
    assert!(parse_bytes_with_budget(b"type:.6C8muNx", crate::Scheme::Go.default_budget()).is_err());
    assert!(
        parse_bytes_with_budget("a.۰b".as_bytes(), crate::Scheme::Go.default_budget()).is_err()
    );
}

#[test]
fn parse_is_display() {
    assert_eq!(
        parse_bytes_with_budget(b"fmt.Println", crate::Scheme::Go.default_budget())
            .unwrap()
            .to_string(),
        "fmt.Println"
    );
}

#[test]
fn parse_errors_carry_the_offset() {
    let error =
        parse_bytes_with_budget(b"fmt.(*T.M", crate::Scheme::Go.default_budget()).unwrap_err();
    assert_eq!(error.kind(), crate::ParseErrorKind::UnexpectedEnd);
    assert_eq!(error.offset(), Some(9), "{error}");
    let error =
        parse_bytes_with_budget(b"fmt.(*T].M", crate::Scheme::Go.default_budget()).unwrap_err();
    assert_eq!(error.kind(), crate::ParseErrorKind::Invalid);
    assert_eq!(error.offset(), Some(7), "{error}");
}

#[test]
fn ast_exposes_structure() {
    let ast = parse_bytes_with_budget(b"runtime.memmove.abi0", crate::Scheme::Go.default_budget())
        .unwrap();
    assert_eq!(ast.abi(), Some(Abi::Abi0));
    let root = ast.root();
    assert_eq!(root.kind(), Kind::Function);
    assert_eq!(root.data(), NodeData::Abi(Abi::Abi0));
    assert_eq!(root.child(0).unwrap().text(), Some(&b"runtime"[..]));
    assert_eq!(root.child(1).unwrap().kind(), Kind::Name);
}
