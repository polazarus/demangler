//! The shape of the trees, and the memory they take.

use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::*;
use crate::arena::MAX_KEPT;

const SYMBOLS: &[&str] = &[
    "_D3foo3barFAiG5iHAyaiZi",
    "_Dmain",
    "_D3app__T3BoxTiZQh3getMFZi",
    "_D3foo3barFDFiZiZi",
    "_D4test3Foo6__initZ",
];

fn parse_in<'a>(symbol: &'a str, pool: &Pool) -> Result<Ast<'a>, crate::ParseError> {
    parse_pooled(
        symbol.as_bytes(),
        crate::Scheme::D.default_budget(),
        Some(pool),
    )
}

fn parsed(symbol: &str) -> Ast<'_> {
    parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::D.default_budget()).unwrap()
}

/// A tree as `Kind text (children)`.
fn shape(node: NodeRef<'_>, out: &mut String) {
    use core::fmt::Write as _;
    write!(out, "{:?}", node.kind()).unwrap();
    if let Some(text) = node.text() {
        write!(out, " {}", text.escape_ascii()).unwrap();
    }
    if !node.is_leaf() {
        out.push('(');
        for (index, child) in node.children().iter().enumerate() {
            if index > 0 {
                out.push_str(", ");
            }
            shape(child, out);
        }
        out.push(')');
    }
}

fn reachable(node: NodeRef<'_>) -> usize {
    1 + node.children().iter().map(reachable).sum::<usize>()
}

#[test]
fn trees_are_inspectable() {
    for (symbol, expected) in [
        ("_Dmain", "Main"),
        (
            "_D4test3Foo6__vtblZ",
            "Internal(QualifiedName(Identifier test, Identifier Foo, Vtable))",
        ),
        (
            "_D3foo3barMxFKiHaG5hYv",
            "QualifiedName(Identifier foo, Function(Identifier bar, Parameter(Primitive), \
             Parameter(AssocArray(Primitive, StaticArray 5(Primitive))), Modifier))",
        ),
        (
            "_D3app__T3BoxTiVAyaa2_6869VS3app1SS2i1eN8P1VbN1X3fooZ1xi",
            "QualifiedName(Identifier app, Template(Identifier Box, Primitive, \
             TemplateValue(StringValue 6869, DynamicArray(Immutable(Primitive))), \
             TemplateValue(Struct(Integer 1, Real N8P1), NamedType(Identifier app, Identifier S)), \
             TemplateValue(Boolean, Primitive), ExternalName foo), Identifier x)",
        ),
        (
            "_D3foo3barFDxFNaNbiZiZi",
            "QualifiedName(Identifier foo, Function(Identifier bar, Parameter(Delegate(\
             Primitive, Parameter(Primitive), Attribute, Attribute, Modifier))))",
        ),
    ] {
        let Ok(ast) = parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::D.default_budget())
        else {
            panic!("{symbol} does not parse");
        };
        let mut text = String::new();
        shape(ast.root(), &mut text);
        assert_eq!(text, expected, "{symbol}");
    }
}

#[test]
fn payloads_are_typed() {
    let ast = parsed("_D3foo3barMxUMKiYv");
    let function = ast.root().child(1).unwrap();
    assert_eq!(
        function.data(),
        NodeData::Function {
            convention: Convention::C,
            variadic: Variadic::DStyle,
        }
    );
    let parameter = function.child(1).unwrap();
    assert_eq!(
        parameter.data(),
        NodeData::Parameter {
            prefix: ParameterPrefix::Scope,
            kind: ParameterKind::Ref,
        }
    );
    assert_eq!(
        parameter.child(0).unwrap().data(),
        NodeData::Primitive(Primitive::Int)
    );
    assert_eq!(
        function.children().last().unwrap().data(),
        NodeData::Modifier(Modifier::Const)
    );
}

#[test]
fn live_trees_never_share_memory() {
    let pool = Pool::default();
    let mut live = Vec::new();
    for round in 0..200 {
        let symbol = SYMBOLS[round % SYMBOLS.len()];
        live.push((symbol, parse_in(symbol, &pool).unwrap()));
        if live.len() > 7 {
            drop(live.remove(round * 5 % live.len()));
        }
        for (symbol, ast) in &live {
            assert_eq!(ast.to_string(), parsed(symbol).to_string());
        }
    }
}

#[test]
fn a_failed_parse_returns_its_memory_clean() {
    let pool = Pool::default();
    for symbol in [
        "_D3foo3barFAiG5iHAyai",
        "_D3app__T3BoxTiVi",
        "_D3foo3barFDFiZiZ",
        "_D3app__T3BoxS213foo3bar",
    ] {
        assert!(parse_in(symbol, &pool).is_err(), "{symbol}");
        assert_eq!(pool.pooled(), 1);
        for symbol in SYMBOLS {
            let ast = parse_in(symbol, &pool).unwrap();
            assert_eq!(ast.to_string(), parsed(symbol).to_string());
        }
    }
}

#[test]
fn oversized_memory_is_not_kept() {
    let pool = Pool::default();
    let symbol = alloc::format!("_D3foo3barF{}Zv", "i".repeat(5000));
    drop(parse_in(&symbol, &pool).unwrap());
    assert_eq!(pool.pooled(), 0);
    assert!(pool.scratch_room() <= MAX_KEPT);
}

/// The parser checks the type of a symbol and tries each split of a length whose
/// digits may belong to the name it counts. Neither may stay in memory.
#[test]
fn what_is_given_up_is_not_stored() {
    let types = "i".repeat(300);
    for symbol in [
        alloc::format!("_D3foo3barB300{types}"),
        alloc::format!("_D3foo3barPF{types}Zv"),
        String::from("_D3app__T3BoxS83foo3barZ1xi"),
        alloc::format!("_D3app__T3BoxS3103foo3barF{types}ZZ1xi"),
    ] {
        let ast = parsed(&symbol);
        assert_eq!(ast.tree.arena().len(), reachable(ast.root()), "{symbol}");
    }
}

/// Over the corpus, too, only the few nodes of a back-referenced function type
/// that a name leaves out are stored and not reached.
#[test]
fn corpus_trees_have_no_waste() {
    let base = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("refs/d");
    let Ok(rows) = std::fs::read_to_string(base.join("libphobos-2.110.0.tsv")) else {
        std::eprintln!("refs/d is absent; skipping");
        return;
    };
    let (mut stored, mut reached) = (0, 0);
    for symbol in rows.split(['\t', '\n']) {
        if let Ok(ast) =
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::D.default_budget())
        {
            stored += ast.tree.arena().len();
            reached += reachable(ast.root());
        }
    }
    assert!(reached > 10_000);
    assert!(stored - reached < reached / 50, "{stored} for {reached}");
}
