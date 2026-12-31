//! What the nodes of whole trees say: kind, text, place and payload.
//!
//! The printed text does not show all of it, so the corpus tests would miss a
//! node that is stored wrongly.

#![cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "rust",
    feature = "swift"
))]

use demangler::Demangler;

/// Define a function that writes one line per node, parents first.
macro_rules! dump {
    ($module:ident, $node:ident => $line:expr) => {
        fn dump($node: demangler::$module::NodeRef<'_>, depth: usize, out: &mut String) {
            out.push_str(&"  ".repeat(depth));
            let line: String = $line;
            out.push_str(&line);
            out.push('\n');
            for child in $node.children() {
                dump(child, depth + 1, out);
            }
        }
    };
}

#[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc"))]
fn cpp_tree(symbol: &str) -> String {
    dump!(cpp, node => {
        let span = node.span().unwrap();
        format!("{:?} {:?} {}..{}", node.kind(), node.text().unwrap_or("-"), span.start, span.end)
    });
    let demangled = Demangler::new().demangle(symbol).unwrap();
    let mut out = String::new();
    dump(demangled.as_cpp().unwrap().root(), 0, &mut out);
    out
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn itanium_tree() {
    assert_eq!(
        cpp_tree("_ZNK2ns1AIiE3getERKS1_"),
        r#"Encoding "-" 2..22
  Function "-" 2..22
    NestedName "const" 2..17
      Name "-" 2..12
        NestedName "-" 2..9
          UnqualifiedName "-" 4..7
            Identifier "ns" 4..7
          UnqualifiedName "-" 7..9
            Identifier "A" 7..9
        TemplateArgs "-" 9..12
          BuiltinType "int" 10..11
      UnqualifiedName "-" 12..16
        Identifier "get" 12..16
    ParameterList "-" 17..22
      Parameter "-" 17..22
        ReferenceType "-" 17..22
          QualifiedType "const" 18..22
            Name "-" 2..12
              NestedName "-" 2..9
                UnqualifiedName "-" 4..7
                  Identifier "ns" 4..7
                UnqualifiedName "-" 7..9
                  Identifier "A" 7..9
              TemplateArgs "-" 9..12
                BuiltinType "int" 10..11
"#
    );
}

#[cfg(feature = "cpp-msvc")]
#[test]
fn msvc_tree() {
    assert_eq!(
        cpp_tree("?get@?$A@H@ns@@QEBAHPEBD_N@Z"),
        r#"Encoding "-" 0..28
  MemberFunction "public: __cdecl const" 0..28
    NestedName "-" 0..28
      NestedName "-" 0..28
        UnqualifiedName "-" 11..14
          Identifier "ns" 11..14
        Name "-" 5..11
          UnqualifiedName "-" 7..9
            Identifier "A" 7..9
          TemplateArgs "-" 9..11
            BuiltinType "int" 9..10
      UnqualifiedName "-" 1..5
        Identifier "get" 1..5
    BuiltinType "int" 19..20
    ParameterList "-" 20..27
      Parameter "-" 20..24
        PointerType "-" 20..24
          QualifiedType "const" 23..24
            BuiltinType "char" 23..24
      Parameter "-" 24..26
        BuiltinType "bool" 24..26
"#
    );
}

#[cfg(feature = "rust")]
#[test]
fn rust_tree() {
    dump!(rust, node => {
        let span = node.span().unwrap();
        let text = String::from_utf8_lossy(node.text().unwrap_or(b"-"));
        format!("{:?} {text:?} {}..{} {:?}", node.kind(), span.start, span.end, node.data())
    });
    let symbol = "_RINvNtCs1234_4main3foos_3barFG_UKCRL0_hEuKj1f_E";
    let demangled = Demangler::new().demangle(symbol).unwrap();
    let mut out = String::new();
    dump(demangled.as_rust().unwrap().root(), 0, &mut out);
    assert_eq!(
        out,
        r#"GenericArgs "-" 2..48 None
  Nested "-" 3..29 Namespace(Internal)
    Nested "-" 5..23 Namespace(Internal)
      CrateRoot "main" 7..19 Disambiguator(246208)
      Ident "foo" 19..23 Disambiguator(0)
    Ident "bar" 23..29 Disambiguator(1)
  Fn "-" 29..42 Function { binder: 1, is_unsafe: true, abi: Some([67]), ret_elided: true }
    Ref "-" 35..40 Mutability(false)
      Lifetime "-" 36..39 Lifetime(1)
      BasicType "u8" 39..40 None
    BasicType "()" 41..42 None
  Const "-" 43..47 None
    BasicType "usize" 43..44 None
    ConstValue "1f" 44..46 Const(Integer { negative: false })
"#
    );
}

#[cfg(feature = "swift")]
#[test]
fn swift_tree() {
    dump!(swift, node => format!("{:?} {:?} {:?}", node.kind(), node.text().unwrap_or("-"), node.data()));
    let mut out = String::new();
    for symbol in ["$s4main3fooyyxlFyycfU0_", "$s4main3fooyyYaFTY1_"] {
        let demangled = Demangler::new().demangle(symbol).unwrap();
        dump(demangled.as_swift().unwrap().root(), 0, &mut out);
    }
    assert_eq!(
        out,
        r#"TopLevel "-" None
  ExplicitClosure "-" Index(1)
    Function "-" None
      Module "main" None
      Identifier "foo" None
      LabelList "-" None
      Type "-" None
        DependentGenericType "-" None
          DependentGenericSignature "-" None
            DependentGenericParamCount "-" Number { value: 1, len: 0 }
          Type "-" None
            FunctionType "-" None
              ArgumentTuple "-" None
                Type "-" None
                  DependentGenericParamType "-" Number { value: 0, len: 0 }
              ReturnType "-" None
                Type "-" None
                  Tuple "-" None
    Type "-" None
      FunctionType "-" None
        ArgumentTuple "-" None
          Type "-" None
            Tuple "-" None
        ReturnType "-" None
          Type "-" None
            Tuple "-" None
TopLevel "-" None
  Global "-" Global { code: ResumePartialFunction, operand: IndexAndResume { index: 2, style: Suspend } }
  Function "-" None
    Module "main" None
    Identifier "foo" None
    Type "-" None
      FunctionType "-" None
        AsyncAnnotation "-" None
        ArgumentTuple "-" None
          Type "-" None
            Tuple "-" None
        ReturnType "-" None
          Type "-" None
            Tuple "-" None
"#
    );
}

/// Lists far longer than those of real symbols, with a budget that allows them.
#[cfg(any(feature = "cpp-itanium", feature = "cpp-msvc", feature = "swift"))]
#[test]
fn a_very_long_list_is_whole() {
    use demangler::Budget;

    const LEN: usize = 70_000;
    let budget = Budget::new()
        .with_input_bytes(1 << 20)
        .with_work(1 << 26)
        .with_nodes(1 << 20)
        .with_expansion_visits(16_000_000)
        .with_expansion_bytes(1 << 26);
    let demangler = Demangler::with_budget(budget);
    let count = |symbol: &str, name: &str| {
        let result = demangler.demangle(symbol).unwrap();
        result.to_string().matches(name).count()
    };
    #[cfg(feature = "cpp-itanium")]
    assert_eq!(count(&format!("_Z1f{}", "i".repeat(LEN)), "int"), LEN);
    #[cfg(feature = "cpp-msvc")]
    assert_eq!(count(&format!("?f@@YAX{}@Z", "H".repeat(LEN)), "int"), LEN);
    #[cfg(feature = "swift")]
    assert_eq!(
        count(&format!("$s4main1fyySi_{}tF", "Si".repeat(LEN - 1)), "Int"),
        LEN
    );
}
