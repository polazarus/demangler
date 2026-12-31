use alloc::string::ToString;

use super::*;
use crate::arena::MAX_KEPT;
use crate::cpp::{Ast, DEFAULT_BUDGET, parse_bytes_with_budget, parse_pooled};

/// Symbols of every dialect, small and large in turn, so that reused memory
/// shrinks and grows.
const SYMBOLS: &[&str] = &[
    #[cfg(feature = "cpp-itanium")]
    "_ZNSt6vectorIiSaIiEE9push_backERKi",
    #[cfg(feature = "cpp-itanium")]
    "_Z1fv",
    #[cfg(feature = "cpp-itanium")]
    "_Z1fI1AEvT_S1_",
    #[cfg(feature = "cpp-msvc")]
    "?method@?$klass@H@ns@@QEBAIPEAY02$$CBHAEBV12@@Z",
    #[cfg(feature = "cpp-msvc")]
    "?x@@3HA",
    #[cfg(feature = "cpp-gnu-v2")]
    "insert__t4list1ZiPiT1",
    #[cfg(feature = "cpp-gnu-v2")]
    "foo__XA9bar__3baz_Fv",
];

fn parse<'a>(symbol: &'a str, pool: &Pool) -> Ast<'a> {
    parse_pooled(symbol.as_bytes(), DEFAULT_BUDGET, Some(pool)).unwrap()
}

fn expected(symbol: &str) -> String {
    parse_bytes_with_budget(symbol.as_bytes(), DEFAULT_BUDGET)
        .unwrap()
        .to_string()
}

fn leaf(graph: &mut Graph<'_>, text: &str) -> NodeId {
    graph.push(Kind::Identifier, Some(Text::Plain(text)), None, [])
}

#[test]
fn live_trees_never_share_memory() {
    let pool = Pool::default();
    let mut live = Vec::new();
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
fn a_failed_parse_returns_its_arena() {
    let pool = Pool::default();
    for symbol in ["_ZN3foo3ba", "?x@@3", "foo__", "foo__3ba", "__ct__Zq"] {
        assert!(parse_pooled(symbol.as_bytes(), DEFAULT_BUDGET, Some(&pool)).is_err());
        assert!(pool.pooled() <= 1);
    }
    for symbol in SYMBOLS {
        assert_eq!(parse(symbol, &pool).to_string(), expected(symbol));
        assert_eq!(pool.pooled(), 1);
    }
}

/// One huge symbol must not leave its memory behind.
#[test]
fn oversized_memory_is_not_kept() {
    let pool = Pool::default();
    let huge = [
        #[cfg(feature = "cpp-itanium")]
        alloc::format!("_Z1f{}", "Pi".repeat(3000)),
        #[cfg(feature = "cpp-msvc")]
        alloc::format!("?f@@YAX{}@Z", "PEAH".repeat(3000)),
        #[cfg(feature = "cpp-gnu-v2")]
        alloc::format!("{}__Fi", "\\".repeat(5000)),
    ];
    for symbol in &huge {
        drop(parse(symbol, &pool));
        assert_eq!(pool.pooled(), 0, "{} bytes", symbol.len());
        assert!(pool.scratch_room() <= MAX_KEPT);
    }
}

#[test]
fn a_tree_outlives_its_pool_and_its_original() {
    for symbol in SYMBOLS {
        let pool = Pool::default();
        let ast = parse(symbol, &pool);
        let copy = ast.clone();
        drop(pool);
        drop(ast);
        assert_eq!(copy.to_string(), expected(symbol));
    }
}

#[test]
fn the_envelope_counts_shared_references() {
    let mut graph = Graph::new(b"x", None);
    let shared = leaf(&mut graph, "x");
    let root = graph.push(Kind::Encoding, None, None, [shared, shared]);
    let (_, envelope) = graph.finish(root);
    assert_eq!((envelope.visits, envelope.depth), (3, 2));
    assert_eq!(envelope.bytes, 3 * PRINT_NODE_OVERHEAD + 2 * 4);
}

#[test]
fn a_flat_prefix_does_not_deepen() {
    let mut graph = Graph::new(b"x", None);
    graph.flat_scopes = true;
    let mut chain = leaf(&mut graph, "x");
    for _ in 0..100 {
        let name = leaf(&mut graph, "x");
        chain = graph.push(Kind::NestedName, None, None, [chain, name]);
    }
    let (_, envelope) = graph.finish(chain);
    assert_eq!((envelope.visits, envelope.depth), (201, 2));
}

#[test]
fn text_is_borrowed_or_copied() {
    let symbol = b"3foo\\";
    let mut graph = Graph::new(symbol, None);
    for (text, stored, place) in [
        (Text::Bytes(&symbol[1..4]), "foo", Place::symbol(1, 3)),
        (Text::Bytes(&symbol[4..]), "\\\\", Place::generated(0, 2)),
        (Text::Plain("static"), "static", Place::generated(2, 6)),
        (
            Text::Join(["a", "", "b", "c"]),
            "abc",
            Place::generated(8, 3),
        ),
        (Text::Plain(""), "", Place::generated(11, 0)),
    ] {
        let id = graph.push(Kind::Identifier, Some(text), None, []);
        assert_eq!(graph.node(id).text(), Some(stored));
        assert_eq!(graph.node(id).stored().text, place);
    }
    let number = 7;
    let id = graph.push(
        Kind::Literal,
        Some(Text::Format(format_args!("-{number}"))),
        None,
        [],
    );
    assert_eq!(graph.node(id).text(), Some("-7"));
}

/// A symbol that is not UTF-8 has no `str` to borrow from.
#[test]
fn text_of_a_symbol_that_is_not_utf8_is_copied() {
    let symbol = b"3foo\xff";
    let mut graph = Graph::new(symbol, None);
    let id = graph.push(Kind::Identifier, Some(Text::Bytes(&symbol[1..4])), None, []);
    assert_eq!(graph.node(id).text(), Some("foo"));
    assert_eq!(graph.node(id).stored().text, Place::generated(0, 3));
}

/// Lists grow independently of each other, and a copy keeps its length.
#[test]
fn lists_keep_their_order() {
    let mut graph = Graph::new(b"", None);
    let ids = ["a", "b", "c", "d"].map(|text| leaf(&mut graph, text));
    let (mut left, mut right) = (List::new(), List::new());
    graph.append(&mut left, ids[0]);
    graph.append(&mut right, ids[1]);
    graph.append(&mut left, ids[2]);
    let shorter = left;
    graph.append(&mut left, ids[3]);
    for (list, expected) in [(left, "acd"), (right, "b"), (shorter, "ac")] {
        let node = graph.push(Kind::Encoding, None, None, list);
        let text: String = graph
            .node(node)
            .children()
            .iter()
            .filter_map(NodeRef::text)
            .collect();
        assert_eq!(text, expected);
    }
}

/// Child lists whose length takes one byte, and two.
#[test]
fn children_are_those_given() {
    let mut graph = Graph::new(b"", None);
    let ids: Vec<_> = (0..300).map(|_| leaf(&mut graph, "a")).collect();
    let mut parents = Vec::new();
    for len in [0, 1, 254, 255, 2, 256, 0, 300, 3] {
        let mut list = List::new();
        for &id in &ids[..len] {
            graph.append(&mut list, id);
        }
        parents.push((len, graph.push(Kind::TemplateArgs, None, None, list)));
    }
    for (len, parent) in parents {
        let children = graph.node(parent).children();
        assert_eq!(children.len(), len);
        assert!(
            children
                .iter()
                .map(|child| child.id)
                .eq(ids[..len].iter().copied())
        );
        assert_eq!(graph.node(parent).child(len), None);
    }
}

/// The Microsoft parser asks for the depth of nodes while it goes on storing others.
#[cfg(feature = "cpp-msvc")]
#[test]
fn a_cost_asked_for_early_changes_nothing() {
    let costs = [false, true].map(|early| {
        let mut graph = Graph::new(b"x", None);
        graph.flat_scopes = true;
        let mut chain = leaf(&mut graph, "x");
        let mut depth = 1;
        for round in 0..20 {
            let (first, first_depth) = (chain, depth);
            let name = leaf(&mut graph, "name");
            // Only the first child of a nested name is not a level deeper.
            let kind = [Kind::NestedName, Kind::PointerType][round % 2];
            depth = if kind == Kind::NestedName {
                depth.max(2)
            } else {
                depth + 1
            };
            chain = graph.push(kind, None, None, [chain, name]);
            if early && round % 3 == 0 {
                assert_eq!(graph.print_depth(chain), depth);
                assert_eq!(graph.print_depth(first), first_depth);
            }
        }
        let (_, cost) = graph.finish(chain);
        (cost.visits, cost.depth, cost.bytes)
    });
    assert_eq!(costs[0], costs[1]);
}
