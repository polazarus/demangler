//! `Demangled::ast` and the `as_<backend>` shortcuts hand out the parsed tree.

use demangler::{Demangler, Scheme};

#[test]
fn plain_names_have_no_tree() {
    let demangled = Demangler::new().demangle("main").unwrap();
    assert_eq!(demangled.scheme(), Scheme::C);
    #[cfg(feature = "rust")]
    assert!(demangled.ast().is_none());
    #[cfg(feature = "rust")]
    assert!(demangled.as_rust().is_none());
}

#[cfg(feature = "cpp-itanium")]
#[test]
fn cpp_tree_matches_the_result() {
    use demangler::AstRef;

    let demangled = Demangler::new().demangle("_ZN3foo3barEv").unwrap();
    let Some(AstRef::Cpp(ast)) = demangled.ast() else {
        panic!("expected a C++ tree");
    };
    assert_eq!(ast.scheme(), demangled.scheme());
    assert_eq!(ast.to_string(), demangled.to_string());
    assert!(std::ptr::eq(ast, demangled.as_cpp().unwrap()));
    #[cfg(feature = "rust")]
    assert!(demangled.as_rust().is_none());
}

#[cfg(feature = "rust")]
#[test]
fn rust_tree_reports_its_scheme() {
    let demangled = Demangler::new().demangle("_RNvCs1234_4main4main").unwrap();
    let ast = demangled.as_rust().expect("a Rust tree");
    assert_eq!(ast.scheme(), Scheme::RustV0);
    assert_eq!(ast.to_string(), demangled.to_string());
}

#[cfg(feature = "swift")]
#[test]
fn swift_tree_prints_like_the_result() {
    let demangled = Demangler::new().demangle("$s4main3fooyySiF").unwrap();
    let ast = demangled.as_swift().expect("a Swift tree");
    assert_eq!(ast.scheme(), Scheme::SwiftStable);
    assert_eq!(ast.to_string(), demangled.to_string());
}

#[cfg(feature = "d")]
#[test]
fn d_keeps_its_tree() {
    let demangled = Demangler::new().demangle("_D4test3fooFZv").unwrap();
    let ast = demangled.as_d().expect("a D tree");
    assert_eq!(ast.scheme(), Scheme::D);
    assert_eq!(ast.to_string(), demangled.to_string());
}

#[cfg(feature = "go")]
#[test]
fn go_tree_is_reachable_through_ast() {
    use demangler::AstRef;

    let demangled = Demangler::new()
        .demangle_with_scheme(Scheme::Go, "fmt.Println")
        .unwrap();
    assert!(matches!(demangled.ast(), Some(AstRef::Go(_))));
    assert_eq!(demangled.as_go().unwrap().scheme(), Scheme::Go);
}

#[cfg(all(feature = "coff", feature = "cpp-msvc"))]
#[test]
fn a_decorated_symbol_exposes_the_inner_tree() {
    let demangled = Demangler::new().demangle("__imp_?x@@3HA").unwrap();
    assert!(demangled.coff_decoration().is_some());
    let ast = demangled.as_cpp().expect("the decorated C++ tree");
    assert_eq!(ast.scheme(), Scheme::CppMsvc);
}

/// The example of `docs/usage.md`.
#[cfg(feature = "d")]
#[test]
fn a_d_tree_is_inspectable() {
    use demangler::{Budget, d};

    let ast = d::parse(b"_D3foo3barFiZv", Budget::default()).unwrap();
    let function = ast.root().children().last().unwrap();
    assert_eq!(function.kind(), d::Kind::Function);
    assert_eq!(function.child(0).unwrap().text(), Some(&b"bar"[..]));
    assert_eq!(function.child(1).unwrap().kind(), d::Kind::Parameter);
}

/// A symbol of each language and a text of its tree.
#[cfg(any(
    feature = "cpp-itanium",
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
    feature = "ocaml"
))]
const TREES: &[(Scheme, &str, &str)] = &[
    #[cfg(feature = "cpp-itanium")]
    (Scheme::CppItanium, "_ZN3foo3barEv", "bar"),
    #[cfg(feature = "rust")]
    (Scheme::RustV0, "_RNvCs1234_4main3bar", "bar"),
    #[cfg(feature = "swift")]
    (Scheme::SwiftStable, "$s4main3baryySiF", "bar"),
    #[cfg(feature = "go")]
    (Scheme::Go, "main.(*T).bar.func1", "bar"),
    #[cfg(feature = "objc")]
    (Scheme::ObjC, "-[Foo bar]", "bar"),
    #[cfg(feature = "kotlin-native")]
    (Scheme::KotlinNative, "kfun:foo#bar(kotlin.Int){}", "bar"),
    #[cfg(feature = "d")]
    (Scheme::D, "_D3foo3barFiZv", "bar"),
    #[cfg(feature = "jni")]
    (Scheme::Jni, "Java_foo_T_bar", "bar"),
    #[cfg(feature = "ada")]
    (Scheme::Ada, "foo__bar", "bar"),
    #[cfg(feature = "fortran")]
    (Scheme::Fortran, "__foo_MOD_bar", "bar"),
    #[cfg(feature = "delphi")]
    (Scheme::Delphi, "FOO_$$_BAR$LONGINT", "BAR"),
    #[cfg(feature = "ocaml")]
    (Scheme::OCaml, "camlFoo.bar_11", "bar"),
];

/// One function reads the tree of every language.
#[cfg(any(
    feature = "cpp-itanium",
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
    feature = "ocaml"
))]
#[test]
fn every_tree_is_walked_by_one_function() {
    use demangler::{AstRef, Node};

    fn texts<'t>(node: impl Node<'t>, found: &mut Vec<&'t [u8]>) {
        found.extend(node.text_bytes());
        assert_eq!(node.children().len(), node.children().count());
        assert_eq!(node.children().next_back(), node.children().last());
        assert_eq!(node.kind(), node.kind());
        assert!(format!("{node:?}").contains(&format!("{:?}", node.kind())));
        for child in node.children() {
            texts(child, found);
        }
    }

    for &(scheme, symbol, expected) in TREES {
        let demangled = Demangler::new()
            .demangle_with_scheme(scheme, symbol)
            .unwrap();
        let mut found = Vec::new();
        match demangled.ast().expect("a tree") {
            #[cfg(feature = "cpp-itanium")]
            AstRef::Cpp(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "rust")]
            AstRef::Rust(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "swift")]
            AstRef::Swift(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "go")]
            AstRef::Go(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "objc")]
            AstRef::ObjC(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "kotlin-native")]
            AstRef::KotlinNative(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "d")]
            AstRef::D(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "jni")]
            AstRef::Jni(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "ada")]
            AstRef::Ada(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "fortran")]
            AstRef::Fortran(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "delphi")]
            AstRef::Delphi(ast) => texts(ast.root(), &mut found),
            #[cfg(feature = "ocaml")]
            AstRef::OCaml(ast) => texts(ast.root(), &mut found),
            other => panic!("{other:?}"),
        }
        assert!(found.contains(&expected.as_bytes()), "{symbol}: {found:?}");
    }
}
