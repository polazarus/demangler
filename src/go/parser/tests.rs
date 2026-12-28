use crate::budget::{DEFAULT_INPUT, ParseLimits};
use alloc::string::{String, ToString};

use super::*;
use crate::go::parse_bytes_with_budget;

/// The default nesting depth.
const MAX_DEPTH: usize = 32;

/// Parse with the compiled-in budget, the way the public entry point does.
fn parse_with(symbol: &[u8]) -> Result<Ast<'_>, ParseError> {
    parse_bytes(
        symbol,
        ParseLimits::new(crate::Scheme::Go.default_budget(), crate::Scheme::Go),
    )
}

fn text(name: &str) -> String {
    parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget())
        .unwrap()
        .to_string()
}

#[test]
fn splits_package_and_function() {
    assert_eq!(text("fmt.Println"), "fmt.Println");
    assert_eq!(
        text("runtime.(*mLockProfile).captureStack"),
        "runtime.(*mLockProfile).captureStack"
    );
    assert_eq!(
        text("example.com/demangle/corpus/pkg%2ev1.Make"),
        "example.com/demangle/corpus/pkg.v1.Make"
    );
}

#[test]
fn parses_closures_and_wrappers() {
    assert_eq!(text("main.main.func1.1"), "main.main.func1.1");
    assert_eq!(
        text("fmt.(*pp).handleMethods.deferwrap1"),
        "fmt.(*pp).handleMethods.deferwrap1"
    );
    assert_eq!(
        text("runtime.gcBgMarkStartWorkers.gowrap1"),
        "runtime.gcBgMarkStartWorkers.gowrap1"
    );
    assert_eq!(
        text("sync/atomic.(*Uint64).Load-fm"),
        "sync/atomic.(*Uint64).Load-fm"
    );
    assert_eq!(
        text("internal/godebug.update-range1"),
        "internal/godebug.update-range1"
    );
}

#[test]
fn parses_inlined_components() {
    assert_eq!(
        text("example.com/x/lib.init.0.Counter.func1"),
        "example.com/x/lib.init.0.Counter.func1"
    );
    assert_eq!(
        text("runtime.(*sweepLocked).sweep.(*mheap).freeSpan.func3"),
        "runtime.(*sweepLocked).sweep.(*mheap).freeSpan.func3"
    );
    assert_eq!(text("runtime.memequal64·f"), "runtime.memequal64.f");
}

#[test]
fn parses_generics_and_shapes() {
    assert_eq!(
        text("cmp.Compare[go.shape.int]"),
        "cmp.Compare[go.shape.int]"
    );
    assert_eq!(
        text("internal/sync.(*HashTrieMap[go.shape.interface {},go.shape.interface {}]).Load"),
        "internal/sync.(*HashTrieMap[go.shape.interface {},go.shape.interface {}]).Load"
    );
    assert_eq!(text("cmp..dict.Compare[int]"), "cmp..dict.Compare[int]");
    assert_eq!(text("go.shape.int"), "go.shape.int");
}

#[test]
fn parses_compiler_symbols() {
    assert_eq!(text("main..inittask"), "main..inittask");
    assert_eq!(
        text("errors..interfaceSwitch.0"),
        "errors..interfaceSwitch.0"
    );
    assert_eq!(
        text("runtime.gclocals·+ISnmBhJ1y+frD3sAmLgtg=="),
        "runtime.gclocals.+ISnmBhJ1y+frD3sAmLgtg=="
    );
    assert_eq!(text("runtime.gcbits."), "runtime.gcbits.");
    assert_eq!(text("runtime.gcbits.*"), "runtime.gcbits.*");
    assert_eq!(
        text("example.com/x.(*Err).Error.arginfo1<1>"),
        "example.com/x.(*Err).Error.arginfo1<1>"
    );
}

/// Check the root of `name` and the kinds and texts of its children.
fn check(name: &str, root: (Kind, NodeData, Option<&str>), parts: &[(Kind, &str)]) {
    let parsed =
        parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).unwrap();
    let (kind, data, text) = root;
    let root = parsed.root();
    assert_eq!((root.kind(), root.data()), (kind, data), "{name}");
    assert_eq!(root.text(), text.map(str::as_bytes), "{name}");
    let found = root.children().iter().map(|part| {
        assert!(part.is_leaf());
        (part.kind(), part.text().unwrap_or_default())
    });
    let parts = parts.iter().map(|&(kind, text)| (kind, text.as_bytes()));
    assert!(found.eq(parts), "{name}: {root:?}");
}

#[test]
fn parses_type_descriptors() {
    for (name, kind, payload) in [
        (
            "type:.eq.main.Pair[string,int]",
            TypeKind::Equal,
            "main.Pair[string,int]",
        ),
        ("type:*", TypeKind::Pointer, ""),
        (
            "type:.importpath.example.com/x.",
            TypeKind::ImportPath,
            "example.com/x.",
        ),
        ("type:.eqfunc96", TypeKind::EqualFunc, "96"),
        (
            "type:.eqfunc.go/types.importKey",
            TypeKind::EqualFunc,
            ".go/types.importKey",
        ),
        (
            "type:.hashfunc.go/types.importKey",
            TypeKind::HashFunc,
            ".go/types.importKey",
        ),
        (
            "type:.namedata.*func() int-",
            TypeKind::NameData,
            "*func() int-",
        ),
    ] {
        let data = NodeData::Type(kind);
        check(name, (Kind::TypeDescriptor, data, Some(payload)), &[]);
        assert_eq!(text(name), name);
    }
}

#[test]
fn parses_functions() {
    let function = (Kind::Function, NodeData::None, None);
    for (name, parts) in [
        (
            "fmt.(*pp).printArg.jump41<1>",
            &[
                (Kind::Package, "fmt"),
                (Kind::Receiver, "pp"),
                (Kind::Name, "printArg"),
                (Kind::JumpTable, "41"),
                (Kind::Version, "1"),
            ][..],
        ),
        // A method may be qualified by its package.
        (
            "regexp.(*onePassInst).regexp/syntax.op",
            &[
                (Kind::Package, "regexp"),
                (Kind::Receiver, "onePassInst"),
                (Kind::Name, "regexp/syntax.op"),
            ],
        ),
        (
            "text/template.(*Template).text/template/parse.action.arginfo1<1>",
            &[
                (Kind::Package, "text/template"),
                (Kind::Receiver, "Template"),
                (Kind::Name, "text/template/parse.action"),
                (Kind::Internal, "arginfo1"),
                (Kind::Version, "1"),
            ],
        ),
        // More parts than are stored inline.
        (
            "pkg.F.func1.gowrap2.deferwrap3-range4.5.G-fm",
            &[
                (Kind::Package, "pkg"),
                (Kind::Name, "F"),
                (Kind::Closure, "1"),
                (Kind::GoWrap, "2"),
                (Kind::DeferWrap, "3"),
                (Kind::Range, "4"),
                (Kind::Nested, "5"),
                (Kind::Inlined, "G"),
                (Kind::MethodValue, ""),
            ],
        ),
    ] {
        check(name, function, parts);
        assert_eq!(text(name), name);
    }
}

#[test]
fn parses_other_local_symbols() {
    let package = (Kind::Package, "main");
    for (name, kind, parts) in [
        ("main..inittask", Kind::InitTask, &[package][..]),
        (
            "main..stmp_31<1>",
            Kind::StaticTemp,
            &[package, (Kind::Index, "31"), (Kind::Version, "1")],
        ),
        (
            "main..dict.F[int]",
            Kind::Dictionary,
            &[package, (Kind::Type, "F[int]")],
        ),
        (
            "main..interfaceSwitch.0",
            Kind::InterfaceSwitch,
            &[package, (Kind::Index, "0")],
        ),
        (
            "main..typeAssert.1",
            Kind::TypeAssert,
            &[package, (Kind::Index, "1")],
        ),
        (
            "main..gobytes.2",
            Kind::GoBytes,
            &[package, (Kind::Index, "2")],
        ),
        (
            "main.glob..func1",
            Kind::GlobalClosure,
            &[package, (Kind::Name, "func1")],
        ),
        (
            "gcbits.0100",
            Kind::Data,
            &[(Kind::Name, "gcbits"), (Kind::Payload, "0100")],
        ),
    ] {
        check(name, (kind, NodeData::None, None), parts);
        assert_eq!(text(name), name);
    }
}

#[test]
fn splits_object_file_versions() {
    let version = |name: &str| {
        let parsed =
            parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).unwrap();
        parsed.version().map(String::from)
    };
    assert_eq!(version("fmt.Println"), None);
    assert_eq!(version("fmt.Println<1>").as_deref(), Some("1"));
    assert_eq!(text("fmt.Println<1>"), "fmt.Println<1>");
    assert!(
        parse_bytes_with_budget(b"fmt.Println<x>", crate::Scheme::Go.default_budget()).is_err()
    );
    assert!(parse_bytes_with_budget(b"fmt.Println<>", crate::Scheme::Go.default_budget()).is_err());
}

#[test]
fn parses_specials() {
    check(
        "go:itab.*os.File,io.Writer",
        (Kind::InterfaceTable, NodeData::None, None),
        &[(Kind::Type, "*os.File"), (Kind::Type, "io.Writer")],
    );
    check(
        "go:string.\"100%\"",
        (Kind::String, NodeData::None, Some("\"100%\"")),
        &[],
    );
    check(
        "go:buildid",
        (Kind::Special, NodeData::None, None),
        &[(Kind::Name, "buildid")],
    );
    check(
        "go:info.int",
        (Kind::Special, NodeData::None, None),
        &[(Kind::Name, "info"), (Kind::Payload, "int")],
    );
    check(
        "go.shape.int",
        (Kind::Shape, NodeData::None, Some("int")),
        &[],
    );
}

#[test]
fn strips_abi_markers() {
    assert_eq!(
        parse_bytes_with_budget(b"runtime.memmove.abi0", crate::Scheme::Go.default_budget())
            .unwrap()
            .abi(),
        Some(Abi::Abi0)
    );
    assert_eq!(
        parse_bytes_with_budget(
            b"runtime.memmove.abiinternal",
            crate::Scheme::Go.default_budget()
        )
        .unwrap()
        .abi(),
        Some(Abi::Internal)
    );
    assert_eq!(
        parse_bytes_with_budget(
            b"runtime.memmove.abiwrap",
            crate::Scheme::Go.default_budget()
        )
        .unwrap()
        .abi(),
        Some(Abi::Wrap)
    );
    assert_eq!(
        parse_bytes_with_budget(b"runtime.memmove", crate::Scheme::Go.default_budget())
            .unwrap()
            .abi(),
        None
    );
    assert_eq!(text("runtime.memmove.abi0"), "runtime.memmove");
}

#[test]
fn parses_constants() {
    let parsed =
        parse_bytes_with_budget(b"$f64.3ff0000000000000", crate::Scheme::Go.default_budget())
            .unwrap();
    let root = parsed.root();
    assert_eq!(root.kind(), Kind::Constant);
    assert_eq!(root.data(), NodeData::Constant(ConstantClass::F64));
    assert_eq!(root.text(), Some(&b"3ff0000000000000"[..]));
    assert_eq!(text("$i64.0000000000000001"), "$i64.0000000000000001");
}

#[test]
fn rejects_malformed_names() {
    for name in [
        "",
        "type:",
        "type:.unknown.x",
        "go:",
        "go:itab.no-comma",
        "go:string.",
        "go.shape.",
        "$nope",
        "fmt.",
        "fmt.Println(",
        "fmt.Println[",
        "fmt.Println[go.shape.int",
        "fmt.Println-unknown",
        "main..nope",
        "main.(*T).",
        "main.()",
        "main.123",
    ] {
        assert!(
            parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).is_err(),
            "{name}"
        );
    }
}

#[test]
fn input_budget_is_enforced() {
    let mut name = String::from("fmt.");
    name.push_str(&"a".repeat(DEFAULT_INPUT));
    assert!(
        matches!(parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).unwrap_err(), e if e.budget_kind().is_some())
    );
}

#[test]
fn depth_budget_is_enforced() {
    let mut name = String::from("pkg.F");
    name.push_str(&"[".repeat(MAX_DEPTH + 1));
    name.push_str(&"]".repeat(MAX_DEPTH + 1));
    assert!(
        matches!(parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).unwrap_err(), e if e.budget_kind() == Some(BudgetKind::ParseDepth))
    );
}

#[test]
fn suffix_lists_are_bounded_by_the_input_budget() {
    let name = alloc::format!("pkg.F{}", ".func1".repeat(1024));
    assert!(parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget()).is_ok());
}

#[test]
fn rejects_unbalanced_groups() {
    assert!(parse_bytes_with_budget(b"pkg.F[)]", crate::Scheme::Go.default_budget()).is_err());
    assert!(
        parse_bytes_with_budget(
            b"pkg.F[go.shape.struct { x int })",
            crate::Scheme::Go.default_budget()
        )
        .is_err()
    );
}

#[test]
fn middle_dot_separators_are_accepted() {
    assert_eq!(text("runtime·memmove"), "runtime.memmove");
}

#[test]
fn package_paths_are_decoded() {
    let parsed = parse_bytes_with_budget(
        b"gopkg.in/yaml%2ev3.F[go.shape.int]",
        crate::Scheme::Go.default_budget(),
    )
    .unwrap();
    let package = parsed.root().child(0).unwrap();
    assert_eq!(package.text(), Some(&b"gopkg.in/yaml%2ev3"[..]));
    assert_eq!(parsed.to_string(), "gopkg.in/yaml.v3.F[go.shape.int]");
}

#[test]
fn byte_path_matches_the_text_path() {
    for name in [
        "fmt.Println",
        "runtime.(*mLockProfile).captureStack",
        "example.com/demangle/corpus/pkg%2ev1.Make",
        "type:.eq.main.Pair[string,int]",
        "go:itab.*os.File,io.Writer",
        "go:string.\"100%\"",
        "runtime.gclocals·+ISnmBhJ1y+frD3sAmLgtg==",
        "text/template.(*Template).text/template/parse.action.arginfo1<1>",
        "$f64.3ff0000000000000",
    ] {
        assert_eq!(
            parse_with(name.as_bytes()).unwrap().to_string(),
            parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget())
                .unwrap()
                .to_string(),
            "{name}"
        );
    }
}

#[test]
fn byte_path_replays_the_corpus() {
    for path in [
        "refs/go/corpus/go1.24.4-binary.txt",
        "refs/go/corpus/go1.24.4-object.txt",
        "refs/go/corpus/go1.24.4-archive.txt",
    ] {
        let path = std::format!("{}/{path}", std::env!("CARGO_MANIFEST_DIR"));
        let Ok(data) = std::fs::read_to_string(&path) else {
            continue;
        };
        for line in data.lines() {
            let name = line.trim_end();
            if name.is_empty() {
                continue;
            }
            let Ok(text) =
                parse_bytes_with_budget(name.as_bytes(), crate::Scheme::Go.default_budget())
            else {
                continue;
            };
            let bytes = parse_with(name.as_bytes()).unwrap_or_else(|error| {
                panic!("{name}: byte path failed: {error}");
            });
            assert_eq!(bytes.to_string(), text.to_string(), "{name}");
        }
    }
}

#[test]
fn invalid_utf8_text_is_escaped() {
    let ast = parse_with(b"type:.eq.main.F\xffoo").unwrap();
    assert_eq!(ast.to_string(), "type:.eq.main.F\\xffoo");
    // A decoded `%XX` escape that is not UTF-8 is escaped, not re-encoded.
    let ast = parse_with(b"type:.eq.example.com/x%2ff%ff.T").unwrap();
    assert_eq!(ast.to_string(), "type:.eq.example.com/x/f\\xff.T");
    // Opaque payloads keep their own quoting and backslashes.
    let ast = parse_with(b"go:string.\"a\\b\"").unwrap();
    assert_eq!(ast.to_string(), "go:string.\"a\\b\"");
}

#[test]
fn valid_unicode_text_stays_verbatim() {
    let ast = parse_with("runtime.memequal64·f".as_bytes()).unwrap();
    assert_eq!(ast.to_string(), "runtime.memequal64.f");
    let ast = parse_with("type:.eq.pkg.Föö".as_bytes()).unwrap();
    assert_eq!(ast.to_string(), "type:.eq.pkg.Föö");
}
