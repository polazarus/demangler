//! `Demangled::symbol`: names, scopes and kinds, by hand-checked example and
//! against the printed text of the reference corpora.
#![cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "cpp-gnu-v2",
    feature = "rust",
    feature = "swift",
    feature = "d",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]

use demangler::{Demangled, Demangler, Scheme, SymbolKind};

/// Check a symbol's kind, name and scope, the scope written outermost first.
#[cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "cpp-gnu-v2",
    feature = "rust",
    feature = "swift",
    feature = "d"
))]
#[track_caller]
fn check(symbol: &str, kind: SymbolKind, name: Option<&str>, scope: &[&str]) {
    let demangled = Demangler::new()
        .demangle(symbol)
        .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    check_view(&demangled, symbol, kind, name, scope);
}

/// [`check`] in a scheme that detection leaves general names to.
#[cfg(any(
    feature = "go",
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]
#[track_caller]
fn check_all(scheme: Scheme, cases: &[(&str, SymbolKind, Option<&str>, &[&str])]) {
    for &(symbol, kind, name, scope) in cases {
        let demangled = Demangler::new()
            .demangle_with_scheme(scheme, symbol)
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        check_view(&demangled, symbol, kind, name, scope);
    }
}

#[track_caller]
fn check_view(
    demangled: &Demangled<'_>,
    symbol: &str,
    kind: SymbolKind,
    name: Option<&str>,
    scope: &[&str],
) {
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

#[cfg(feature = "swift")]
#[test]
fn swift_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        (
            "$s4main3FooV3bar3bazSiSS_tF",
            K::Function,
            Some("bar"),
            &["main", "Foo"][..],
        ),
        // An extension's member belongs to the extended type.
        (
            "$sSmsSKRzrlE7popLast7ElementSTQzSgyF",
            K::Function,
            Some("popLast"),
            &["Swift", "RangeReplaceableCollection"],
        ),
        (
            "$s11Distributed012LocalTestingA16ActorSystemErrorV7messageSSvg",
            K::Accessor,
            Some("message"),
            &["Distributed", "LocalTestingDistributedActorSystemError"],
        ),
        (
            "$s8Dispatch0A8WallTimeV13distantFutureACvpZ",
            K::Variable,
            Some("distantFuture"),
            &["Dispatch", "DispatchWallTime"],
        ),
        (
            "$s17_StringProcessing14AnyRegexOutputVyAC7ElementVSgSScig",
            K::Accessor,
            Some("subscript"),
            &["_StringProcessing", "AnyRegexOutput"],
        ),
        (
            "$s11Distributed07ExecuteA11TargetErrorV0D4CodeO2eeoiySbAE_AEtFZ",
            K::Function,
            Some("=="),
            &["Distributed", "ExecuteDistributedTargetError", "ErrorCode"],
        ),
        (
            "$s11Distributed012LocalTestingA11ActorSystemCACycfC",
            K::Constructor,
            Some("__allocating_init"),
            &["Distributed", "LocalTestingDistributedActorSystem"],
        ),
        (
            "$sS2cEycfC",
            K::Constructor,
            Some("init"),
            &["Swift", "CancellationError"],
        ),
        (
            "$s7Runtime7PDBFileCfd",
            K::Destructor,
            Some("deinit"),
            &["Runtime", "PDBFile"],
        ),
        (
            "$ss12__SwiftValueCfD",
            K::Destructor,
            Some("__deallocating_deinit"),
            &["Swift", "__SwiftValue"],
        ),
        // A private or local name's discriminator is not part of it.
        (
            "_TF13devirt_accessP5_DISC15getPrivateClassFT_CS_P5_DISC12PrivateClass",
            K::Function,
            Some("getPrivateClass"),
            &["devirt_access"],
        ),
        (
            "$s4main6myFuncyyF1xL_SivpfF",
            K::CompilerGenerated,
            Some("x"),
            &["main", "myFunc"],
        ),
        (
            "$s13__lldb_expr_110$10016c2d8yXZ1B10$10016c2e0LLC",
            K::Type,
            Some("B"),
            &["__lldb_expr_1", "(unknown context at $10016c2d8)"],
        ),
        (
            "$SSC9SomeErrorLeVD",
            K::Type,
            Some("related decl 'e' for SomeError"),
            &["__C_Synthesized"],
        ),
        // Contexts continue out of functions and extensions.
        (
            "_TFVFE15nested_genericsSS3fooFT_T_L_6CheeseCfT8materialx_GS0_x_",
            K::Constructor,
            Some("init"),
            &["Swift", "String", "foo", "Cheese"],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

/// The outermost layer decides the kind, the innermost one the names.
#[cfg(feature = "swift")]
#[test]
fn swift_layers() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        (
            "$s4main3fooyySiFyyXEfU_TA.1",
            K::Thunk,
            Some("closure #1"),
            &["main", "foo"][..],
        ),
        (
            "$ss17FixedWidthIntegerP19leadingZeroBitCountSivgTj",
            K::Thunk,
            Some("leadingZeroBitCount"),
            &["Swift", "FixedWidthInteger"],
        ),
        (
            "_TTWC13call_protocol1CS_1PS_FS1_3foofT_Si",
            K::Thunk,
            Some("foo"),
            &["call_protocol", "P"],
        ),
        (
            "$s4main3FooC3fooyyFAA3BarCADyyFTV",
            K::Thunk,
            Some("foo"),
            &["main", "Foo"],
        ),
        (
            "_TToFC3foo3bar3basfT3zimCS_3zim_T_",
            K::Thunk,
            Some("bas"),
            &["foo", "bar"],
        ),
        // A specialization is still the function.
        (
            "_TTSg5Si___TTSf1cl35_TFF7specgen6callerFSiT_U_FTSiSi_T_Si___TF7specgen12take_closureFFTSiSi_T_T_",
            K::Function,
            Some("take_closure"),
            &["specgen"],
        ),
        (
            "$s11Distributed012LocalTestingA11ActorSystemCMn",
            K::TypeInfo,
            Some("LocalTestingDistributedActorSystem"),
            &["Distributed"],
        ),
        (
            "$sSnyxGSEsSERzrlMc",
            K::CompilerGenerated,
            Some("Range"),
            &["Swift"],
        ),
        (
            "$sSSs33ExpressibleByUnicodeScalarLiteralsWP",
            K::VTable,
            Some("String"),
            &["Swift"],
        ),
        ("$sBBWV", K::VTable, None, &[]),
        ("$s4main1x_WZ", K::CompilerGenerated, Some("x"), &["main"]),
        // One initializer for two variables has no single name.
        ("$s4main1x_1y_WZ", K::CompilerGenerated, None, &[]),
        (
            "$s9MacroUser13testStringify1a1bySi_SitF9stringifyfMf1_",
            K::CompilerGenerated,
            Some("stringify"),
            &["MacroUser", "testStringify"],
        ),
        ("_TtSb", K::Type, Some("Bool"), &["Swift"]),
        ("_TtTSiSu_", K::Type, None, &[]),
        // Two symbols in a row are not one name.
        ("_$S3BBBBf0602365061_", K::Unspecified, None, &[]),
        // A context may be a layer too: the initial value of `state`.
        (
            "_TFIZvV8mangling10HasVarInit5stateSbiu_KT_Sb",
            K::Closure,
            Some("implicit closure #1"),
            &["mangling", "HasVarInit", "state"],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "d")]
#[test]
fn d_names() {
    use SymbolKind as K;
    for (symbol, kind, name, scope) in [
        ("_Dmain", K::Function, Some("D main"), &[][..]),
        (
            "_D3std5stdio4File5closeMFNfZv",
            K::Function,
            Some("close"),
            &["std", "stdio", "File"],
        ),
        (
            "_D3app9globalInti",
            K::Variable,
            Some("globalInt"),
            &["app"],
        ),
        (
            "_D3std11parallelism20ParallelForeachError6__ctorMFZCQByQBxQBn",
            K::Constructor,
            Some("this"),
            &["std", "parallelism", "ParallelForeachError"],
        ),
        (
            "_D3std4zlib10UnCompress6__dtorMFNlZv",
            K::Destructor,
            Some("~this"),
            &["std", "zlib", "UnCompress"],
        ),
        (
            "_D3foo3bar__T3bazTiZ3quxFZv",
            K::Function,
            Some("qux"),
            &["foo", "bar", "baz"],
        ),
        (
            "_D3std3uni18simpleCaseFoldingsFNfwZ5Range6__ctorMFNaNbNcNiNfwZSQCjQCiQChFNfwZQBq",
            K::Constructor,
            Some("this"),
            &["std", "uni", "simpleCaseFoldings", "Range"],
        ),
        // A compiler special reports what it was made for.
        (
            "_D3std8encoding25EncodingSchemeUtf16Native6__initZ",
            K::CompilerGenerated,
            Some("EncodingSchemeUtf16Native"),
            &["std", "encoding"],
        ),
        (
            "_D3std6base6415Base64Exception6__vtblZ",
            K::VTable,
            Some("Base64Exception"),
            &["std", "base64"],
        ),
        (
            "_D3std6digest6Digest11__InterfaceZ",
            K::TypeInfo,
            Some("Digest"),
            &["std", "digest"],
        ),
        ("_D6__initZ", K::CompilerGenerated, None, &[]),
        // `Z` in place of a type marks an internal symbol.
        (
            "_D3app11__moduleRefZ",
            K::CompilerGenerated,
            Some("__moduleRef"),
            &["app"],
        ),
    ] {
        check(symbol, kind, name, scope);
    }
}

#[cfg(feature = "go")]
#[test]
fn go_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Go,
        &[
            ("fmt.Println", K::Unspecified, Some("Println"), &["fmt"]),
            (
                "runtime.memmove.abi0",
                K::Function,
                Some("memmove"),
                &["runtime"],
            ),
            (
                "net/http.(*Request).Write",
                K::Function,
                Some("Write"),
                &["net/http", "Request"],
            ),
            (
                "slices.Sort[[]int32,int32]",
                K::Function,
                Some("Sort"),
                &["slices"],
            ),
            (
                "gopkg.in/yaml%2ev3.Unmarshal",
                K::Unspecified,
                Some("Unmarshal"),
                &["gopkg.in/yaml.v3"],
            ),
            (
                "fmt.(*ss).Token.func1",
                K::Closure,
                Some("func1"),
                &["fmt", "ss", "Token"],
            ),
            (
                "sync.OnceFunc.func1.1",
                K::Closure,
                Some("1"),
                &["sync", "OnceFunc", "func1"],
            ),
            (
                "crypto/sha256.init.0",
                K::Function,
                Some("init"),
                &["crypto/sha256"],
            ),
            (
                "runtime.(*p).destroy.freemcache.func2",
                K::Closure,
                Some("func2"),
                &["runtime", "p", "destroy", "freemcache"],
            ),
            (
                "runtime.(*sweepLocked).sweep.(*mheap).freeSpan.func2",
                K::Closure,
                Some("func2"),
                &["runtime", "sweepLocked", "sweep", "mheap", "freeSpan"],
            ),
            (
                "internal/godebug.(*Setting).register-fm",
                K::Thunk,
                Some("register"),
                &["internal/godebug", "Setting"],
            ),
            (
                "runtime.gcenable.gowrap1",
                K::Thunk,
                Some("gowrap1"),
                &["runtime", "gcenable"],
            ),
        ],
    );
}

#[cfg(feature = "go")]
#[test]
fn go_compiler_made_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Go,
        &[
            (
                "bufio.(*Reader).Read.arginfo1",
                K::CompilerGenerated,
                Some("Read"),
                &["bufio", "Reader"],
            ),
            ("bufio..inittask", K::CompilerGenerated, Some("bufio"), &[]),
            (
                "cmp..dict.Less[int]",
                K::CompilerGenerated,
                Some("Less"),
                &["cmp"],
            ),
            (
                "type:*net/http.Request",
                K::TypeInfo,
                Some("Request"),
                &["net/http"],
            ),
            ("type:[]int", K::TypeInfo, None, &[]),
            (
                "type:.eq.io.SectionReader",
                K::CompilerGenerated,
                Some("SectionReader"),
                &["io"],
            ),
            (
                "go:itab.*bufio.Reader,io.Reader",
                K::VTable,
                Some("Reader"),
                &["bufio"],
            ),
            (r#"go:string."a.b""#, K::StringLiteral, None, &[]),
        ],
    );
}

#[cfg(feature = "objc")]
#[test]
fn objc_names() {
    use SymbolKind as K;
    check_all(
        Scheme::ObjC,
        &[
            ("-[Foo bar:baz:]", K::Function, Some("bar:baz:"), &["Foo"]),
            (
                "+[Foo(Extra) make]",
                K::Function,
                Some("make"),
                &["Foo", "Extra"],
            ),
            ("_OBJC_CLASS_$_Foo", K::TypeInfo, Some("Foo"), &[]),
            (
                "_OBJC_IVAR_$_Foo._bar",
                K::CompilerGenerated,
                Some("_bar"),
                &["Foo"],
            ),
        ],
    );
}

#[cfg(feature = "kotlin-native")]
#[test]
fn kotlin_native_names() {
    use SymbolKind as K;
    check_all(
        Scheme::KotlinNative,
        &[
            (
                "kfun:com.example#main(){}",
                K::Function,
                Some("main"),
                &["com", "example"],
            ),
            (
                "kfun:com.example.Box#<init>(){}",
                K::Constructor,
                Some("<init>"),
                &["com", "example", "Box"],
            ),
            (
                "kfun:kotlin.CharSequence#<get-length>(){}kotlin.Int-trampoline",
                K::Accessor,
                Some("length"),
                &["kotlin", "CharSequence"],
            ),
            (
                "kfun:kotlin.Byte#$<bridge-NUN>toLong(){}kotlin.Long(){}kotlin.Long",
                K::Thunk,
                Some("toLong"),
                &["kotlin", "Byte"],
            ),
            (
                "kfun:com.example.kdemo.useAll$lambda$0#internal",
                K::Closure,
                Some("useAll$lambda$0"),
                &["com", "example", "kdemo"],
            ),
            (
                "kfun:com.example.kdemo.useAll$lambda$1.invoke#internal",
                K::Function,
                Some("invoke"),
                &["com", "example", "kdemo", "useAll$lambda$1"],
            ),
            (
                "kfun:com.example.Color.$init_global#internal",
                K::CompilerGenerated,
                Some("Color"),
                &["com", "example"],
            ),
            (
                "kfun:kotlin.text.$init_global$_LowercaseMappings.kt#internal",
                K::CompilerGenerated,
                Some("text"),
                &["kotlin"],
            ),
            (
                "kclass:com.example.Box",
                K::TypeInfo,
                Some("Box"),
                &["com", "example"],
            ),
            (
                "ktype:kotlin.Array<kotlin.Int>",
                K::Type,
                Some("Array"),
                &["kotlin"],
            ),
            ("ktype:<dynamic>", K::Type, None, &[]),
            (
                "kvar:com.example.Singleton.$instance",
                K::Variable,
                Some("$instance"),
                &["com", "example", "Singleton"],
            ),
            (
                "kpackage:com.example",
                K::Unspecified,
                Some("example"),
                &["com"],
            ),
        ],
    );
}

#[cfg(feature = "jni")]
#[test]
fn jni_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Jni,
        &[
            (
                "Java_com_example_Weird_11_m__Ljava_lang_String_2",
                K::Function,
                Some("m"),
                &["com", "example", "Weird_1"],
            ),
            ("Java_Root_ping__", K::Function, Some("ping"), &["Root"]),
        ],
    );
}

#[cfg(feature = "ada")]
#[test]
fn ada_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Ada,
        &[
            (
                "ada_probe__child__deep",
                K::Unspecified,
                Some("deep"),
                &["ada_probe", "child"],
            ),
            (
                "ada_probe__prot__setP",
                K::Function,
                Some("set"),
                &["ada_probe", "prot"],
            ),
            (
                "ada_probe__singletonTKB",
                K::Function,
                Some("singleton"),
                &["ada_probe"],
            ),
            (
                "ada_probe__prot__wait_B7s",
                K::CompilerGenerated,
                Some("wait"),
                &["ada_probe", "prot"],
            ),
            (
                "gnat__foo___elabb",
                K::CompilerGenerated,
                Some("foo"),
                &["gnat"],
            ),
        ],
    );
}

#[cfg(feature = "fortran")]
#[test]
fn fortran_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Fortran,
        &[
            (
                "__fprobe_MOD_point_norm",
                K::Unspecified,
                Some("point_norm"),
                &["fprobe"],
            ),
            ("my_ext_sub_", K::Unspecified, Some("my_ext_sub"), &[]),
            ("MAIN__", K::Function, Some("main"), &[]),
            (
                "__fprobe_MOD___vtab_fprobe_Point",
                K::VTable,
                Some("Point"),
                &["fprobe"],
            ),
            (
                "__fprobe_MOD___copy_fprobe_Point",
                K::CompilerGenerated,
                Some("Point"),
                &["fprobe"],
            ),
        ],
    );
}

#[cfg(feature = "delphi")]
#[test]
fn delphi_names() {
    use SymbolKind as K;
    check_all(
        Scheme::Delphi,
        &[
            (
                "DELPHI_PROBE$_$TPROBECLASS_$_TNESTED_$__$$_DEEP",
                K::Function,
                Some("DEEP"),
                &["DELPHI_PROBE", "TPROBECLASS", "TNESTED"],
            ),
            (
                "DELPHI_PROBE$_$TPROBECLASS_$__$$_$createclass",
                K::Constructor,
                Some("$createclass"),
                &["DELPHI_PROBE", "TPROBECLASS"],
            ),
            (
                "DELPHI_PROBE$_$TPROBECLASS_$__$$_$destroyclass",
                K::Destructor,
                Some("$destroyclass"),
                &["DELPHI_PROBE", "TPROBECLASS"],
            ),
            (
                "U_$DELPHI_PROBE_$$_UNITCOUNTER",
                K::Variable,
                Some("UNITCOUNTER"),
                &["DELPHI_PROBE"],
            ),
            (
                "VMT_$DELPHI_PROBE.NS_$$_TNAMESPACED",
                K::VTable,
                Some("TNAMESPACED"),
                &["DELPHI_PROBE.NS"],
            ),
            (
                "RTTI_$DELPHI_PROBE_$$_TPROBEREC",
                K::TypeInfo,
                Some("TPROBEREC"),
                &["DELPHI_PROBE"],
            ),
            (
                "DELPHI_PROBE_$$_finalize_implicit$",
                K::CompilerGenerated,
                Some("DELPHI_PROBE"),
                &[],
            ),
            (
                "FINALIZE$_$DELPHI_PROBE",
                K::CompilerGenerated,
                Some("DELPHI_PROBE"),
                &[],
            ),
        ],
    );
}

#[cfg(feature = "ocaml")]
#[test]
fn ocaml_names() {
    use SymbolKind as K;
    check_all(
        Scheme::OCaml,
        &[
            (
                "camlStdlib__List.fold_left_map_626",
                K::Unspecified,
                Some("fold_left_map"),
                &["Stdlib__List"],
            ),
            (
                "camlOcaml_prime$27.f_1",
                K::Unspecified,
                Some("f"),
                &["Ocaml_prime'"],
            ),
            (
                "camlStdlib__Seq.fun_1604",
                K::Closure,
                Some("fun"),
                &["Stdlib__Seq"],
            ),
            (
                "camlOcaml_pack.Ocaml_pack_base.code_begin",
                K::CompilerGenerated,
                Some("Ocaml_pack_base"),
                &["Ocaml_pack"],
            ),
            ("camlFoo.entry_12", K::Unspecified, Some("entry"), &["Foo"]),
            ("camlStdlib.3", K::CompilerGenerated, Some("Stdlib"), &[]),
            ("caml_curry3_2", K::Unspecified, Some("caml_curry3_2"), &[]),
        ],
    );
}

#[cfg(feature = "swift")]
#[test]
fn swift_names_say_when_they_have_arguments() {
    let demangled = Demangler::new()
        .demangle("$S3nix7MyclassCfd7MyaliasL_ayx__GD")
        .unwrap();
    let args: Vec<bool> = demangled
        .symbol()
        .unwrap()
        .scope()
        .map(|name| name.has_generic_args())
        .collect();
    // `deinit`, `Myclass<A>`, `nix`.
    assert_eq!(args, [false, true, false]);
}

#[cfg(feature = "d")]
#[test]
fn d_names_say_when_they_have_arguments() {
    let demangled = Demangler::new()
        .demangle("_D3foo3bar__T3bazTiZ3quxFZv")
        .unwrap();
    let class = demangled.symbol().unwrap().scope().next().unwrap();
    assert_eq!(
        (class.as_str(), class.has_generic_args()),
        (Some("baz"), true)
    );
}

#[cfg(feature = "go")]
#[test]
fn go_names_say_when_they_have_arguments_or_escapes() {
    let demangled = Demangler::new()
        .demangle_with_scheme(Scheme::Go, "gopkg.in/yaml%2ev3.(*Map[go.shape.int]).Get")
        .unwrap();
    let info = demangled.symbol().unwrap();
    assert_eq!(info.name().unwrap().as_str(), Some("Get"));
    let scope: Vec<_> = info
        .scope()
        .map(|name| (name.as_str(), name.has_generic_args()))
        .collect();
    // The package has an escape to decode, so it is not one piece of text.
    assert_eq!(scope, [(Some("Map"), true), (None, false)]);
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

/// One reference corpus and what the view must get out of it.
struct Corpus {
    file: &'static str,
    /// The backend it needs is built in.
    enabled: bool,
    /// The scheme to ask for, where detection leaves the general names out.
    scheme: Option<Scheme>,
    /// What the printed text puts between a scope and the name in it.
    separator: &'static str,
    /// How many symbols have a name. This count only rises.
    named: usize,
    /// For how many the text spells the whole path. This count only rises.
    whole: usize,
}

/// Every corpus name must appear in the printed text, in scope order.
///
/// The printed text is checked against reference demanglers elsewhere, so this
/// ties the view to them. Returns how many symbols had a name, and for how many
/// of those the text spells the whole path in one piece; `None` without `refs/`.
fn agrees_with_text(corpus: &Corpus) -> Option<(usize, usize)> {
    let Corpus {
        file,
        scheme,
        separator,
        ..
    } = *corpus;
    // Swift writes a local name before its context (`x in f`), so its names
    // are not in order, and three library types as `[A]`, `[A : B]` and `A?`.
    let swift = file.starts_with("swift/");
    // Go type strings and Objective-C methods contain spaces.
    let spaced = file.starts_with("go/") || file.starts_with("objc/");
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("refs")
        .join(file);
    // `refs/` is not part of the published crate.
    let bytes = std::fs::read(path).ok()?;
    let parser = Demangler::new();
    let mut named = 0;
    let mut whole = 0;
    for line in String::from_utf8_lossy(&bytes).lines() {
        // Corpora are plain lists, `mangled<TAB>text` or a C++ table.
        let line = line.trim().trim_start_matches("{\"");
        let end = if spaced {
            line.find('\t')
        } else {
            line.find(['\t', ' ', '"'])
        };
        let end = end.unwrap_or(line.len());
        let Ok(demangled) = scheme.map_or_else(
            || parser.demangle(&line[..end]),
            |scheme| parser.demangle_with_scheme(scheme, &line[..end]),
        ) else {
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
        let sugar = swift
            && path.windows(2).any(|pair| {
                pair[0] == "Swift" && matches!(&*pair[1], "Array" | "Dictionary" | "Optional")
            });
        let mut rest = text.as_str();
        // The reference leaves `init` out of a specialized constructor.
        let nameless = |name: &String| swift && name == "init" && text.contains(".<");
        for name in path.iter().filter(|name| !sugar && !nameless(name)) {
            let Some(at) = rest.find(name.as_str()) else {
                panic!("{file}: {}\n  text  {text}\n  names {path:?}", &line[..end]);
            };
            if !swift {
                rest = &rest[at + name.len()..];
            }
        }
        // With nothing between the names, the text spells the whole path, so
        // a scope the view missed would show up as a separator before it.
        let whole_path = path.join(separator);
        let mut spelled = text.match_indices(whole_path.as_str()).peekable();
        if spelled.peek().is_some() {
            whole += 1;
            assert!(
                spelled.any(|(at, _)| {
                    let before = &text[..at];
                    // `go:itab.` and `type:.eq.` are tags, not scopes.
                    !before.ends_with(separator)
                        || (file.starts_with("go/") && before.contains(':'))
                }),
                "{file}: {} has more scope than {whole_path}: {text}",
                &line[..end]
            );
        }
    }
    Some((named, whole))
}

const CORPORA: [Corpus; 21] = [
    Corpus {
        file: "cpp/itanium/DemangleTestCases.inc",
        enabled: cfg!(feature = "cpp-itanium"),
        scheme: None,
        separator: "::",
        named: 29_912,
        whole: 24_614,
    },
    Corpus {
        file: "cpp/msvc/real-torch-2.5.1-cpu-win64-torch_cpu.txt",
        enabled: cfg!(feature = "cpp-msvc"),
        scheme: None,
        separator: "::",
        named: 57_476,
        whole: 54_129,
    },
    Corpus {
        file: "cpp/legacy/gnu-v2-large.txt",
        enabled: cfg!(feature = "cpp-gnu-v2"),
        scheme: None,
        separator: "::",
        named: 1_523,
        whole: 1_470,
    },
    Corpus {
        file: "rust/corpus/toolchain-1.100.0-rustc-v0.txt",
        enabled: cfg!(feature = "rust"),
        scheme: None,
        separator: "::",
        named: 2_000,
        whole: 495,
    },
    Corpus {
        file: "rust/corpus/toolchain-1.75.0-legacy.txt",
        enabled: cfg!(feature = "rust"),
        scheme: None,
        separator: "::",
        named: 1_180,
        whole: 1_180,
    },
    Corpus {
        file: "swift/toolchain-6.4.2-manglings.txt",
        enabled: cfg!(feature = "swift"),
        scheme: None,
        separator: ".",
        named: 23_830,
        whole: 22_375,
    },
    Corpus {
        file: "swift/manglings.txt",
        enabled: cfg!(feature = "swift"),
        scheme: None,
        separator: ".",
        named: 344,
        whole: 289,
    },
    Corpus {
        file: "d/libphobos-2.110.0.tsv",
        enabled: cfg!(feature = "d"),
        scheme: None,
        separator: ".",
        named: 10_718,
        whole: 3_719,
    },
    Corpus {
        file: "d/hand.tsv",
        enabled: cfg!(feature = "d"),
        scheme: None,
        separator: ".",
        named: 168,
        whole: 162,
    },
    Corpus {
        file: "go/corpus/go1.24.4-archive.txt",
        enabled: cfg!(feature = "go"),
        scheme: Some(Scheme::Go),
        separator: ".",
        named: 6_009,
        whole: 3_260,
    },
    Corpus {
        file: "go/corpus/go1.24.4-binary.txt",
        enabled: cfg!(feature = "go"),
        scheme: Some(Scheme::Go),
        separator: ".",
        named: 3_314,
        whole: 2_410,
    },
    Corpus {
        file: "objc/corpus/mattermost-2.46.0-ios.txt",
        enabled: cfg!(feature = "objc"),
        scheme: Some(Scheme::ObjC),
        separator: ".",
        named: 18_138,
        whole: 17_946,
    },
    Corpus {
        file: "objc/corpus/methods-clang-19.txt",
        enabled: cfg!(feature = "objc"),
        scheme: Some(Scheme::ObjC),
        separator: ".",
        named: 26,
        whole: 0,
    },
    Corpus {
        file: "kotlin-native/corpus/kotlin-2.4.21-linux-x86_64.txt",
        enabled: cfg!(feature = "kotlin-native"),
        scheme: Some(Scheme::KotlinNative),
        separator: ".",
        named: 1_371,
        whole: 999,
    },
    Corpus {
        file: "jni/corpus/jdk21-libraries.txt",
        enabled: cfg!(feature = "jni"),
        scheme: Some(Scheme::Jni),
        separator: ".",
        named: 1_037,
        whole: 1_037,
    },
    Corpus {
        file: "jni/corpus/jdk21-javac-h.txt",
        enabled: cfg!(feature = "jni"),
        scheme: Some(Scheme::Jni),
        separator: ".",
        named: 42,
        whole: 42,
    },
    Corpus {
        file: "ada/corpus/gnat-14.2-linux-x86_64.tsv",
        enabled: cfg!(feature = "ada"),
        scheme: Some(Scheme::Ada),
        separator: ".",
        named: 45,
        whole: 45,
    },
    Corpus {
        file: "fortran/corpus/gfortran-14.2-linux-x86_64.tsv",
        enabled: cfg!(feature = "fortran"),
        scheme: Some(Scheme::Fortran),
        separator: ".",
        named: 55,
        whole: 55,
    },
    Corpus {
        file: "delphi/corpus/fpc-3.2.2-linux-x86_64.tsv",
        enabled: cfg!(feature = "delphi"),
        scheme: Some(Scheme::Delphi),
        separator: ".",
        named: 92,
        whole: 92,
    },
    Corpus {
        file: "ocaml/corpus/fixture.tsv",
        enabled: cfg!(feature = "ocaml"),
        scheme: Some(Scheme::OCaml),
        separator: ".",
        named: 94,
        whole: 94,
    },
    Corpus {
        file: "ocaml/corpus/stdlib.tsv",
        enabled: cfg!(feature = "ocaml"),
        scheme: Some(Scheme::OCaml),
        separator: ".",
        named: 3_619,
        whole: 3_619,
    },
];

#[test]
fn corpus_names_appear_in_the_printed_text() {
    for corpus in CORPORA {
        let file = corpus.file;
        if corpus.enabled
            && let Some((named, whole)) = agrees_with_text(&corpus)
        {
            println!("{file}: {named} named, {whole} spelled whole");
            assert!(
                named >= corpus.named,
                "{file}: only {named} symbols had a name"
            );
            assert!(
                whole >= corpus.whole,
                "{file}: only {whole} paths were checked whole"
            );
        }
    }
}
