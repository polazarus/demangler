//! MSVC C++ productions that the vendored LLVM test corpus does not exercise.
//!
//! The table pins the rarer function classes, thunk adjustors, special names,
//! member-pointer template arguments and pointer qualifiers, and the numeric
//! guards, so they stay tested in the published crate too.
#![cfg(feature = "cpp-msvc")]

use demangler::cpp;

/// `(mangled, expected)` pairs printed in the LLVM `undname` style.
const CASES: &[(&str, &str)] = &[
    // Function classes, near and far.
    ("?f@C@@AAEXXZ", "private: void __thiscall C::f(void)"),
    ("?f@C@@BAEXXZ", "private: void __thiscall C::f(void)"),
    ("?f@C@@DAXXZ", "private: static void __cdecl C::f(void)"),
    ("?f@C@@LAXXZ", "protected: static void __cdecl C::f(void)"),
    ("?f@C@@RAEXXZ", "public: void __thiscall C::f(void)"),
    ("?f@C@@TAXXZ", "public: static void __cdecl C::f(void)"),
    // Adjustor thunks.
    (
        "?f@C@@GBA@AEXXZ",
        "[thunk]: private: void __thiscall C::f`adjustor{16}'(void)",
    ),
    (
        "?f@C@@HBA@AEXXZ",
        "[thunk]: private: void __thiscall C::f`adjustor{16}'(void)",
    ),
    (
        "?f@C@@OBA@AEXXZ",
        "[thunk]: protected: virtual void __thiscall C::f`adjustor{16}'(void)",
    ),
    (
        "?f@C@@WBA@AEXXZ",
        "[thunk]: public: virtual void __thiscall C::f`adjustor{16}'(void)",
    ),
    // `vtordisp` and `vtordispex` thunks, one per access code.
    (
        "?f@C@@$0PPPPPPPM@A@AEXXZ",
        "[thunk]: private: virtual void __thiscall C::f`vtordisp{-4, 0}'(void)",
    ),
    (
        "?f@C@@$1PPPPPPPM@A@AEXXZ",
        "[thunk]: private: virtual void __thiscall C::f`vtordisp{-4, 0}'(void)",
    ),
    (
        "?f@C@@$2PPPPPPPM@A@AEXXZ",
        "[thunk]: protected: virtual void __thiscall C::f`vtordisp{-4, 0}'(void)",
    ),
    (
        "?f@C@@$3PPPPPPPM@A@AEXXZ",
        "[thunk]: protected: virtual void __thiscall C::f`vtordisp{-4, 0}'(void)",
    ),
    (
        "?f@C@@$5PPPPPPPM@A@AEXXZ",
        "[thunk]: public: virtual void __thiscall C::f`vtordisp{-4, 0}'(void)",
    ),
    (
        "?f@C@@$R0A@B@C@D@AEXXZ",
        "[thunk]: private: virtual void __thiscall C::f`vtordispex{0, 1, 2, 3}'(void)",
    ),
    // Calling conventions and builtins.
    ("?f@@YMXXZ", "void __clrcall f(void)"),
    ("?f@@YNXXZ", "void __clrcall f(void)"),
    ("?f@@YAX_L@Z", "void __cdecl f(__int128)"),
    // Special member names.
    (
        "??_XC@@QAEPAXI@Z",
        "public: void * __thiscall C::`placement delete closure'(unsigned int)",
    ),
    (
        "??_YC@@QAEPAXI@Z",
        "public: void * __thiscall C::`placement delete[] closure'(unsigned int)",
    ),
    (
        "??__AC@@QAEXXZ",
        "public: void __thiscall C::`managed vector ctor iterator'(void)",
    ),
    (
        "??__BC@@QAEXXZ",
        "public: void __thiscall C::`managed vector dtor iterator'(void)",
    ),
    (
        "??__CC@@QAEXXZ",
        "public: void __thiscall C::`eh vector copy ctor iterator'(void)",
    ),
    (
        "??__DC@@QAEXXZ",
        "public: void __thiscall C::`eh vector vbase copy ctor iterator'(void)",
    ),
    (
        "??__GC@@QAEXXZ",
        "public: void __thiscall C::`vector copy ctor iterator'(void)",
    ),
    (
        "??__HC@@QAEXXZ",
        "public: void __thiscall C::`vector vbase copy ctor iterator'(void)",
    ),
    (
        "??__IC@@QAEXXZ",
        "public: void __thiscall C::`managed vector vbase copy ctor iterator'(void)",
    ),
    // Variable storage classes.
    ("?x@@0HA", "private: static int x"),
    ("?x@@1HA", "protected: static int x"),
    ("?x@@2HA", "public: static int x"),
    ("?x@@4HA", "int x"),
    // Pointer qualifiers, including `__ptrauth` after another qualifier.
    (
        "?foo@@YAXPEAPEI__ptrauth20OK@AH@Z",
        "void __cdecl foo(int *__restrict __ptrauth(3, 1, 234) *)",
    ),
    (
        "?foo@@YAXPEAPEF__ptrauth20OK@AH@Z",
        "void __cdecl foo(int __unaligned *__ptrauth(3, 1, 234) *)",
    ),
    ("?f@@YAX$$QAH@Z", "void __cdecl f(int &&)"),
    // `__unaligned` is of what is pointed to, `__restrict` of the pointer.
    (
        "?f@@YAXPEIFAH@Z",
        "void __cdecl f(int __unaligned *__restrict)",
    ),
    ("?p@@3PEIAHEIA", "int *__restrict p"),
    ("?p@@3PEFAHEFA", "int __unaligned *p"),
    ("?p@@3PEFQA@@HEQ1@", "int __unaligned A::*p"),
    // `noexcept`, before a reference qualifier.
    (
        "?f@@YAXP6AHX_E@Z",
        "void __cdecl f(int (__cdecl *)(void) noexcept)",
    ),
    (
        "?f@@YAXP8A@@EGBAXX_E@Z",
        "void __cdecl f(void (__cdecl A::*)(void) const noexcept &)",
    ),
    // No access and no return type: nothing before the calling convention.
    ("??8@YA@XZ", "__cdecl operator==(void)"),
    // The name of a symbol in the arguments can be named again: here `operator int`,
    // then `g` of a thunk.
    (
        "??$f@$1??BA@@QAEHXZ?2@@@YAXXZ",
        "void __cdecl f<&public: int __thiscall A::operator int(void), operator int>(void)",
    ),
    (
        "??$f@$1?g@A@@W7AEXXZV1@@@YAXXZ",
        "void __cdecl f<&[thunk]: public: virtual void __thiscall A::g`adjustor{8}'(void), class g>(void)",
    ),
    ("?f@@YAXAIAH@Z", "void __cdecl f(int &__restrict)"),
    ("?f@@YAXUA@@@Z", "void __cdecl f(struct A)"),
    (
        "?f@@YAXP8A@@EAEXXZ@Z",
        "void __cdecl f(void (__thiscall A::*)(void))",
    ),
    // Member-pointer and member-data-pointer template arguments.
    ("??$f@$1?x@@3HA@@YAXXZ", "void __cdecl f<&int x>(void)"),
    ("??$f@$H?x@@3HA0@@YAXXZ", "void __cdecl f<{int x, 1}>(void)"),
    (
        "??$f@$I?x@@3HA0A@@@YAXXZ",
        "void __cdecl f<{int x, 1, 0}>(void)",
    ),
    (
        "??$f@$J?x@@3HA0A@A@@@YAXXZ",
        "void __cdecl f<{int x, 1, 0, 0}>(void)",
    ),
    ("??$f@$F0A@@@YAXXZ", "void __cdecl f<{1, 0}>(void)"),
    ("??$f@$G0A@B@@@YAXXZ", "void __cdecl f<{1, 0, 1}>(void)"),
];

/// Inputs the grammar rejects, including the numeric guards.
const REJECTED: &[&str] = &[
    // Unknown `??__` operator, and one cut short.
    "??__ZC@@QAEXXZ",
    "??__",
    // `$6` is no vtordisp access code.
    "?f@C@@$6PPPPPPPM@A@AEXXZ",
    // `5` is no variable storage class.
    "?x@@5HA",
    // A union tag needs a name; `W` must be `W4`.
    "?f@@YAXT@Z",
    "?f@@YAXW5A@@Z",
    // A member function pointer cannot take a far class code here.
    "?f@@YAXP8A@@BEAEXXZ@Z",
    // `$1` names a symbol.
    "??0AvgPool2dImpl@nn@torch@@QEAA@V?$ExpandingArray@$1_J@2@@Z",
    // `$K` is no member-pointer template argument.
    "??$f@$K0@@YAXXZ",
    // The destructor that `2` names has no class here.
    "??$f@$1??1A@@QAE@XZV2@@@YAXXZ",
    // A hex number one digit past 64 bits overflows.
    "??$f@$0PPPPPPPPPPPPPPPPP@@@YAXXZ",
    // A thread-safe static guard number must be present and fit 64 bits.
    "?$TSS@?1??f@@YAXXZ@4HA",
    "?$TSS99999999999999999999@?1??f@@YAXXZ@4HA",
    // A string literal with no CRC, a wide one with half a character, and one longer
    // than its length.
    "??_C@_1A@ABC@@",
    "??_C@_13ABC@?$AAa?$AA@",
    "??_C@_13ABC@?$AAa?$AAb?$AAc@",
];

#[test]
fn rare_productions_print() {
    for &(symbol, expected) in CASES {
        let ast = cpp::parse(symbol.as_bytes(), demangler::Budget::default())
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert_eq!(ast.to_string(), expected, "{symbol}");
    }
}

/// Names from the libraries of conda-forge that were read wrongly before.
#[test]
fn field_names_print() {
    for (symbol, expected) in [
        // `$TSS0` is name 0 for the back references after it.
        (
            "?$TSS0@?1??getIdentity@btMatrix3x3@@SAAEBV2@XZ@4HA",
            "TSS0 `public: static class btMatrix3x3 const & __cdecl \
             btMatrix3x3::getIdentity(void)'::`2'",
        ),
        // The initializer of a static member is not an operator.
        (
            "??_table_$initializer$@Address@v1@channelz@grpc@@0P6AXXZEA@@3P6AXXZEA",
            "private: static void (__cdecl *grpc::channelz::v1::Address::\
             _table_$initializer$)(void)",
        ),
        // Wide literals without a terminator, empty and cut.
        ("??_C@_13LBAGMAIH@?$AA?6@", "`string'"),
        ("??_C@_11LOCGONAA@@", "`string'"),
        ("??_C@_1CK@MHIILAEE@?$AAM?$AAi?$AAc@", "`string'"),
        // Tables name the base that they are for.
        (
            "??_8InvertibleRSAFunction@CryptoPP@@7BPKCS8PrivateKey@1@@",
            "const CryptoPP::InvertibleRSAFunction::`vbtable'{for `CryptoPP::PKCS8PrivateKey'}",
        ),
        (
            "??_R4A@@6BB@@@",
            "const A::`RTTI Complete Object Locator'{for `B'}",
        ),
        // The method has the same parameters as the pointer to it.
        (
            "?v@@3V?$M@VT@@P8C@@EAAXAEAVA@@PEAVB@@@Z$1?m@2@QEAAX01@Z@@A",
            "class M<class T, void (__cdecl C::*)(class A &, class B *), \
             &public: void __cdecl C::m(class A &, class B *)> v",
        ),
    ] {
        let ast = cpp::parse(symbol.as_bytes(), demangler::Budget::default())
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert_eq!(ast.to_string(), expected, "{symbol}");
    }
}

#[test]
fn malformed_productions_are_rejected() {
    for &symbol in REJECTED {
        assert!(
            cpp::parse(symbol.as_bytes(), demangler::Budget::default()).is_err(),
            "{symbol} should be rejected"
        );
    }
}

#[test]
fn thread_safe_static_guards_parse() {
    for symbol in ["?$TSS0@?1??f@@YAXXZ@4HA", "?$TSS0@?1??f@A@@YAXXZ@4HA"] {
        let ast = cpp::parse(symbol.as_bytes(), demangler::Budget::default())
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert!(
            ast.to_string().starts_with("TSS0 `void __cdecl "),
            "{symbol}"
        );
    }
}

#[test]
fn an_equal_parameter_type_takes_its_own_back_reference_slot() {
    // A compiler that found the two `int *` equal would have written `0`, so the second
    // has a slot and `char *` is slot 2.
    let symbol = "?f@@YAXPAHPAHPAD2@Z";
    let ast = cpp::parse(symbol.as_bytes(), demangler::Budget::default())
        .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    assert_eq!(
        ast.to_string(),
        "void __cdecl f(int *, int *, char *, char *)"
    );
}

#[test]
fn types_that_differ_below_the_surface_take_their_own_slots() {
    // Each pair of parameters differs only in a function pointer's parameters,
    // its calling convention, an enclosing function or a template's symbol
    // argument, and the digit after them names the second one.
    for (symbol, expected) in [
        (
            "?f@@YAXP6AXH@ZP6AXN@Z1@Z",
            "void __cdecl f(void (__cdecl *)(int), void (__cdecl *)(double), \
             void (__cdecl *)(double))",
        ),
        (
            // Dropping the second slot would silently name `char *` here.
            "?f@@YAXP6AXH@ZP6AXN@ZPAD1@Z",
            "void __cdecl f(void (__cdecl *)(int), void (__cdecl *)(double), char *, \
             void (__cdecl *)(double))",
        ),
        (
            "?f@@YAXP6AXH@ZP6GXH@Z1@Z",
            "void __cdecl f(void (__cdecl *)(int), void (__stdcall *)(int), \
             void (__stdcall *)(int))",
        ),
        (
            "?f@@YAXPAUS@?1??g@@YAXXZ@PAU1?1??h@@YAXXZ@1@Z",
            "void __cdecl f(struct `void __cdecl g(void)'::`2'::S *, \
             struct `void __cdecl h(void)'::`2'::S *, struct `void __cdecl h(void)'::`2'::S *)",
        ),
        (
            "?f@@YAXV?$A@$1?x@@3HA@@V?$A@$1?y@@3HA@@1@Z",
            "void __cdecl f(class A<&int x>, class A<&int y>, class A<&int y>)",
        ),
    ] {
        let ast = cpp::parse(symbol.as_bytes(), demangler::Budget::default())
            .unwrap_or_else(|error| panic!("{symbol}: {error}"));
        assert_eq!(ast.to_string(), expected, "{symbol}");
    }
}

#[test]
fn comparing_equal_shared_types_is_charged_to_work() {
    // Both templates spell the same graph, whose last parameter expands to
    // 8^7 references, so comparing them has to stop at the work budget.
    let pointers: String = (0..7)
        .flat_map(|slot| {
            [
                "P6AX".to_owned(),
                slot.to_string().repeat(8),
                "@Z".to_owned(),
            ]
        })
        .collect();
    let template = format!("V?$T@P6AXPAUA@@{pointers}@Z@@");
    let symbol = format!("?f@@YAX{template}{template}@Z");
    let error = cpp::parse(symbol.as_bytes(), demangler::Budget::default()).unwrap_err();
    assert_eq!(error.budget_kind(), Some(demangler::BudgetKind::Work));
}
