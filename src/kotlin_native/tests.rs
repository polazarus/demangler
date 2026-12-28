use alloc::string::{String, ToString};
use core::fmt::Write;

use super::*;

/// The default nesting depth.
const MAX_DEPTH: usize = 32;

#[test]
fn parse_is_display() {
    assert_eq!(
        parse_bytes_with_budget(
            b"kfun:com.example#main(){}",
            crate::Scheme::KotlinNative.default_budget()
        )
        .unwrap()
        .to_string(),
        "com.example.main()"
    );
}

#[test]
fn parse_errors_carry_the_offset() {
    // The bad byte inside a slice-validated path.
    let error = parse_bytes_with_budget(
        b"kclass:com.ex!mple.Box",
        crate::Scheme::KotlinNative.default_budget(),
    )
    .unwrap_err();
    assert_eq!(error.kind(), crate::ParseErrorKind::Invalid);
    assert_eq!(error.offset(), Some(13), "{error}");
    // Where the signature parser stopped.
    let error = parse_bytes_with_budget(
        b"kfun:com.example#foo(kotlin.Int",
        crate::Scheme::KotlinNative.default_budget(),
    )
    .unwrap_err();
    assert!(error.offset().is_some(), "{error}");
    let error = parse_bytes_with_budget(b"kfoo:bar", crate::Scheme::KotlinNative.default_budget())
        .unwrap_err();
    assert_eq!(error.kind(), crate::ParseErrorKind::NotThisScheme);
}

/// A node as `Kind "text" data(children)`.
fn outline(node: NodeRef<'_>, out: &mut String) {
    write!(out, "{:?}", node.kind()).unwrap();
    if let Some(text) = node.text() {
        write!(out, " \"{}\"", text.escape_ascii()).unwrap();
    }
    match node.data() {
        NodeData::None => {}
        NodeData::Function(modifiers) => {
            for (set, name) in [
                (modifiers.is_static, " static"),
                (modifiers.is_suspend, " suspend"),
                (modifiers.is_internal, " internal"),
                (modifiers.is_impl, " impl"),
            ] {
                out.push_str(if set { name } else { "" });
            }
        }
        data => write!(out, " {data:?}").unwrap(),
    }
    if !node.is_leaf() {
        out.push('(');
        for (index, child) in node.children().iter().enumerate() {
            out.push_str(if index > 0 { ", " } else { "" });
            outline(child, out);
        }
        out.push(')');
    }
}

fn tree(symbol: &str) -> String {
    let mut out = String::new();
    let ast = parse_bytes_with_budget(
        symbol.as_bytes(),
        crate::Scheme::KotlinNative.default_budget(),
    )
    .unwrap();
    outline(ast.root(), &mut out);
    out
}

#[test]
fn ast_exposes_structure() {
    for (symbol, expected) in [
        (
            "kfun:com.example.Box#get(){}kotlin.Int",
            r#"Function(Path "com.example.Box", Name "get", Parameters, Result(ClassType "kotlin.Int"))"#,
        ),
        // No parameter list at all.
        (
            "kfun:a.b#internal",
            r#"Function internal(Path "a", Name "b")"#,
        ),
        (
            "kfun:a#f#suspend@kotlin.A(kotlin.B?...;0:1){0\u{a7}<kotlin.C&kotlin.D>}[kotlin.E~<dynamic>]",
            "Function suspend(Path \"a\", Name \"f\", Receiver(ClassType \"kotlin.A\"), \
             Parameters(Vararg(ClassType \"kotlin.B\" Nullable), \
             TypeParameterType Reference { container: 0, index: 1, nullable: false }), \
             TypeParameters(TypeParameter Index(0)(ClassType \"kotlin.C\", ClassType \"kotlin.D\")), \
             Result(Flexible(ClassType \"kotlin.E\", Dynamic)))",
        ),
        (
            "ktype:kotlin.Map<out|kotlin.A,*>",
            "TypeSymbol(ClassType \"kotlin.Map\"(Projection Variance(Out)(ClassType \"kotlin.A\"), Star))",
        ),
        ("kproperty:a.B#c", r#"Property "a.B#c""#),
    ] {
        assert_eq!(tree(symbol), expected, "{symbol}");
    }
}

/// The target's signature is shown, and the bridge's own is not stored.
#[test]
fn a_bridge_stores_one_signature() {
    let symbol = "kfun:a#f(kotlin.A){}kotlin.B(kotlin.C){}kotlin.D";
    let ast = parse_bytes_with_budget(
        symbol.as_bytes(),
        crate::Scheme::KotlinNative.default_budget(),
    )
    .unwrap();
    assert_eq!(ast.to_string(), "a.f(kotlin.A): kotlin.B");
    // Path, name, two types, their two parents and the function.
    assert_eq!(ast.tree.arena().len(), 7);
}

#[test]
fn dropped_trees_give_their_memory_back() {
    let pool = Pool::default();
    let symbol = b"kfun:com.example.Box#get(kotlin.Int){}kotlin.Int";
    drop(
        parse_pooled(
            symbol,
            crate::Scheme::KotlinNative.default_budget(),
            Some(&pool),
        )
        .unwrap(),
    );
    assert_eq!(pool.pooled(), 1);
    assert!(pool.scratch_room() > 0);
    // A failed parse too, and what it left does not show.
    assert!(
        parse_pooled(
            b"kfun:a#f(kotlin.Int",
            crate::Scheme::KotlinNative.default_budget(),
            Some(&pool)
        )
        .is_err()
    );
    assert_eq!(pool.pooled(), 1);
    let reused = parse_pooled(
        symbol,
        crate::Scheme::KotlinNative.default_budget(),
        Some(&pool),
    )
    .unwrap();
    assert_eq!(pool.pooled(), 0);
    let fresh =
        parse_bytes_with_budget(symbol, crate::Scheme::KotlinNative.default_budget()).unwrap();
    assert_eq!(
        alloc::format!("{:?}", reused.root()),
        alloc::format!("{:?}", fresh.root())
    );
    assert_eq!(reused.to_string(), fresh.to_string());
}

#[test]
fn depth_budget_reports_recursion() {
    // The shared cursor's depth budget is the only path to
    // `RecursedTooDeep` in this backend; nesting past `MAX_DEPTH` must not
    // fall through to a generic budget error.
    let mut symbol = String::from("ktype:kotlin.Array<");
    symbol.push_str(&"kotlin.Array<".repeat(MAX_DEPTH + 1));
    symbol.push('*');
    symbol.push_str(&">".repeat(MAX_DEPTH + 1));
    assert!(
        matches!(parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::KotlinNative.default_budget()).unwrap_err(), e if e.budget_kind() == Some(crate::BudgetKind::ParseDepth))
    );
}

#[test]
fn printer_is_bounded() {
    // Every accepted input renders, linear in its length.
    let symbol = "kfun:com.example#foo(kotlin.Int){}";
    let ast = parse_bytes_with_budget(
        symbol.as_bytes(),
        crate::Scheme::KotlinNative.default_budget(),
    )
    .unwrap();
    let mut out = String::new();
    ast.print(&mut out).unwrap();
    assert!(out.len() <= 4 * symbol.len());
}
