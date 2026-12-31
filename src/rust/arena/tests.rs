use alloc::string::{String, ToString};
use alloc::vec::Vec;

use super::*;
use crate::arena::{MAX_KEPT, MAX_POOLED};
use crate::rust::{Pool, parse_bytes_with_budget, parse_pooled};

const SYMBOLS: [&str; 6] = [
    "_RMC0TTTTTTpB8_EB7_EB6_EB5_EB4_EB3_E",
    "_ZN3foo17h05af221e174051e9E",
    "_RNCNCNgCs6DXkGYLi8lr_2cc5spawn00B5_",
    "_ZN8foo..bar4$LT$E",
    "_RIC0Kanb_E",
    "_RNvC3foo3bar",
];

fn parse<'a>(symbol: &'a str, pool: &Pool) -> crate::rust::Ast<'a> {
    parse_pooled(
        symbol.as_bytes(),
        crate::Scheme::RustV0.default_budget(),
        Some(pool),
    )
    .unwrap()
}

fn expected(symbol: &str) -> String {
    parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::RustV0.default_budget())
        .unwrap()
        .to_string()
}

#[test]
fn live_trees_never_share_memory() {
    let pool = Pool::default();
    let mut live = Vec::new();
    // Drop from the front, the middle and the back while others are alive.
    for round in 0..200 {
        let symbol = SYMBOLS[round % SYMBOLS.len()];
        live.push((symbol, parse(symbol, &pool)));
        if live.len() > 7 {
            drop(live.remove(round * 5 % live.len()));
        }
        for (symbol, ast) in &live {
            assert_eq!(ast.to_string(), expected(symbol));
        }
    }
}

#[test]
fn the_pool_keeps_a_few_arenas_only() {
    let pool = Pool::default();
    let trees: Vec<_> = (0..50).map(|_| parse(SYMBOLS[0], &pool)).collect();
    // The latest ones are copies, whose memory was given back for the next symbol.
    assert_eq!(pool.pooled(), 1);
    drop(trees);
    assert_eq!(pool.pooled(), MAX_POOLED);
}

#[test]
fn a_failed_parse_returns_its_arena() {
    let pool = Pool::default();
    for symbol in ["_RNvC3foo3ba", "_ZN3foo3ba", "_RIC0B_E", "plain"] {
        assert!(
            parse_pooled(
                symbol.as_bytes(),
                crate::Scheme::RustV0.default_budget(),
                Some(&pool)
            )
            .is_err()
        );
        assert_eq!(pool.pooled(), 1);
    }
    assert_eq!(parse(SYMBOLS[0], &pool).to_string(), expected(SYMBOLS[0]));
}

/// One huge symbol must not leave its memory behind.
#[test]
fn oversized_memory_is_not_kept() {
    let pool = Pool::default();
    let legacy = alloc::format!("_ZN{}E", "1a".repeat(5000));
    let v0 = alloc::format!("_RIC0{}E", "m".repeat(5000));
    let escaped = alloc::format!("_ZN20000{}E", "..".repeat(10_000));
    for symbol in [&legacy, &v0, &escaped] {
        drop(parse(symbol, &pool));
        assert_eq!(pool.pooled(), 0);
        assert!(pool.scratch_room() <= MAX_KEPT);
    }
    drop(parse(SYMBOLS[0], &pool));
    assert_eq!(pool.pooled(), 1);
}

#[test]
fn a_tree_outlives_its_pool_and_its_original() {
    let pool = Pool::default();
    let ast = parse(SYMBOLS[0], &pool);
    let copy = ast.clone();
    drop(pool);
    drop(ast);
    assert_eq!(copy.to_string(), expected(SYMBOLS[0]));
}

/// Every payload without a number survives being stored.
#[test]
fn payloads_round_trip() {
    let symbol = "_RIC0FG_UKCmEmDG_C1TEL_KRAhj1_j2_EKVC1SS1ahj1_EKb1_KanbffffffffffffffffffE";
    for data in [
        NodeData::None,
        NodeData::Namespace(Namespace::Closure),
        NodeData::Namespace(Namespace::Shim),
        NodeData::Namespace(Namespace::Other('X')),
        NodeData::Namespace(Namespace::Internal),
        NodeData::Impl(ImplKind::TraitDef),
        NodeData::Mutability(true),
        NodeData::Hash(true),
        NodeData::Const(ConstValueKind::Ref { mutability: true }),
        NodeData::Pattern(PatternKind::Or),
    ] {
        let mut tree = Tree::new(symbol.as_bytes(), None);
        tree.arena_mut().clear();
        let id = tree
            .arena_mut()
            .push_node(Kind::Tuple, Text::NONE, None, data, &[]);
        assert_eq!(tree.node(id).data(), data);
        assert_eq!(tree.node(id).span(), None);
    }
    let mut tree = Tree::new(symbol.as_bytes(), None);
    tree.arena_mut().clear();
    let shape = |abi| NodeData::Function {
        binder: 0,
        is_unsafe: true,
        abi,
        ret_elided: true,
    };
    let abi = Text::symbol(0, 2);
    let id = tree
        .arena_mut()
        .push_node(Kind::Fn, abi, None, shape(None), &[]);
    assert_eq!(tree.node(id).data(), shape(Some(b"_R")));
    assert_eq!(tree.node(id).text(), None);
}

/// The numbers of the nodes under `node`, parents first.
fn numbers(node: NodeRef<'_>, out: &mut Vec<(Kind, u64)>) {
    match node.data() {
        NodeData::Disambiguator(number)
        | NodeData::Lifetime(number)
        | NodeData::Binder(number)
        | NodeData::Function { binder: number, .. } => out.push((node.kind(), number)),
        _ => {}
    }
    for child in node.children() {
        numbers(child, out);
    }
}

/// Numbers are read again from the symbol, wherever a tree is used from.
#[test]
fn numbers_are_those_of_the_symbol() {
    use Kind::{CrateRoot, Dyn, Fn, Ident, Lifetime};
    for (symbol, expected) in [
        ("_RNvC3foo3bar", &[(CrateRoot, 0), (Ident, 0)][..]),
        ("_RNvCs_3foos0_3bar", &[(CrateRoot, 1), (Ident, 2)]),
        (
            "_RNCNvC1a1bsZ_0",
            &[(CrateRoot, 0), (Ident, 0), (Ident, 63)],
        ),
        // The largest: one is added twice.
        ("_RCslYGhA16ahyd_1a", &[(CrateRoot, u64::MAX)]),
        (
            "_RIC1aFG0_RL1_lRL_lRL0_eEuE",
            &[
                (CrateRoot, 0),
                (Fn, 2),
                (Lifetime, 2),
                (Lifetime, 0),
                (Lifetime, 1),
            ],
        ),
        (
            "_RIC1aDG_Cs1_1bp1cuEL_E",
            &[
                (CrateRoot, 0),
                (Dyn, 1),
                (CrateRoot, 3),
                (Ident, 0),
                (Lifetime, 0),
            ],
        ),
        // The same crate again, through a back-reference.
        (
            "_RINvCs5_1a1bNtB2_1cE",
            &[(CrateRoot, 7), (Ident, 0), (CrateRoot, 7), (Ident, 0)],
        ),
    ] {
        let ast = parse(symbol, &Pool::default());
        let mut found = Vec::new();
        numbers(ast.root(), &mut found);
        assert_eq!(found, expected, "{symbol}");
    }
}

/// Decoded text and text of the symbol are told apart, empty or not.
#[test]
fn texts_are_found_where_they_are() {
    let symbol = "_ZN1a8$LT$b..c3$gt0E";
    let ast = parse(symbol, &Pool::default());
    let texts: Vec<_> = ast
        .root()
        .children()
        .into_iter()
        .map(NodeRef::text)
        .collect();
    assert_eq!(texts, [&b"a"[..], b"<b::c", b"$gt", b""].map(Some));
    assert_eq!(ast.root().text(), None);
}
