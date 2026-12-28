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
    assert_eq!(pool.pooled(), 0);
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

/// Every payload survives being stored.
#[test]
fn payloads_round_trip() {
    let symbol = "_RIC0FG_UKCmEmDG_C1TEL_KRAhj1_j2_EKVC1SS1ahj1_EKb1_KanbffffffffffffffffffE";
    for data in [
        NodeData::None,
        NodeData::Disambiguator(u64::MAX),
        NodeData::Namespace(Namespace::Closure),
        NodeData::Namespace(Namespace::Shim),
        NodeData::Namespace(Namespace::Other('X')),
        NodeData::Namespace(Namespace::Internal),
        NodeData::Impl(ImplKind::TraitDef),
        NodeData::Mutability(true),
        NodeData::Lifetime(7),
        NodeData::Hash(true),
        NodeData::Const(ConstValueKind::Ref { mutability: true }),
        NodeData::Binder(u64::MAX),
        NodeData::Pattern(PatternKind::Or),
    ] {
        let mut tree = Tree::new(symbol.as_bytes(), None);
        tree.arena_mut().clear();
        let id = tree
            .arena_mut()
            .push_node(Kind::Tuple, Text::None, None, data, &[]);
        assert_eq!(tree.node(id).data(), data);
        assert_eq!(tree.node(id).span(), None);
    }
    let mut tree = Tree::new(symbol.as_bytes(), None);
    tree.arena_mut().clear();
    let shape = |abi| NodeData::Function {
        binder: 3,
        is_unsafe: true,
        abi,
        ret_elided: true,
    };
    let abi = Text::Symbol(Range::new(0, 2));
    let id = tree
        .arena_mut()
        .push_node(Kind::Fn, abi, None, shape(None), &[]);
    assert_eq!(tree.node(id).data(), shape(Some(b"_R")));
    assert_eq!(tree.node(id).text(), None);
}
