use crate::budget::{
    HARD_DEPTH_RUST, HARD_EXPANSION_BYTES, HARD_EXPANSION_VISITS, HARD_INPUT_RUST_V0, HARD_NODES,
    HARD_WORK, ParseLimits, RUST_DEFAULT_NODES,
};
use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::rust::parse_pooled;

/// The default nesting depth.
const MAX_DEPTH: usize = 500;

#[test]
fn print_envelope_counts_shared_references() {
    // The two elements of the tuple are one node.
    let ast = parse_pooled(b"_RMC0TTmmEB3_E", crate::Budget::new(), None).unwrap();
    let tuple = ast.root().children().get(1).unwrap();
    let elements = tuple.children();
    assert_eq!(elements.first(), elements.last());
    let envelope = ast.envelope();
    // Impl, crate, tuple, then a tuple of two leaves twice.
    assert_eq!(envelope.visits, 3 + 2 * 3);
    assert_eq!(envelope.depth, 4);
    let leaf = "u32".len() * ESCAPED_BYTE_FACTOR + syntax_bytes(Kind::BasicType);
    let inner = 2 * leaf + syntax_bytes(Kind::Tuple);
    assert_eq!(
        envelope.bytes,
        2 * inner
            + syntax_bytes(Kind::Tuple)
            + syntax_bytes(Kind::Impl)
            + syntax_bytes(Kind::CrateRoot)
    );
}

/// The charge of each kind has room for a separator too: in a long list of the shortest
/// nodes, nothing else can make up for one byte that is not counted.
#[test]
fn print_bytes_cover_long_lists() {
    for (start, item, end) in [
        ("_RMC0WaO", "N", "E"),
        ("_RMC0WaO", "Rh1_h2_", "E"),
        ("_RMC0T", "TuE", "E"),
        ("_RMC0T", "TE", "E"),
        ("_RMC0T", "Su", "E"),
        ("_RMC0T", "Aup", "E"),
        ("_RMC0T", "Ou", "E"),
        ("_RMC0T", "Pu", "E"),
        ("_RMC0T", "Qu", "E"),
        ("_RMC0T", "QL_u", "E"),
        ("_RMC0T", "WuN", "E"),
        ("_RMC0T", "wu", "E"),
        ("_RMC0T", "FUKCEu", "E"),
        ("_RMC0T", "FUKCEh", "E"),
        ("_RMC0T", "DEL_", "E"),
        ("_RMC0T", "DC0EL_", "E"),
        ("_RMC0T", "MC0u", "E"),
        ("_RMC0T", "YuC0", "E"),
        ("_RMC0T", "Cszzzzzzzzz_0", "E"),
        ("_RMC0T", "NCC0szzzzzzzzz_0", "E"),
        ("_RMC0T", "IC0E", "E"),
        ("_RMC0DC0", "p0u", "EL_"),
        ("_RMC0DC0", "p0Kb0_", "EL_"),
        ("_RMC0D", "C0", "EL_"),
        ("_RMC0D", "C0p0u", "EL_"),
        ("_RIC0", "L_", "E"),
        ("_RIC0", "Kp", "E"),
        ("_RIC0", "Kb0_", "E"),
        ("_RIC0", "Kan0_", "E"),
        ("_RIC0", "Ke_", "E"),
        ("_RIC0", "KRe_", "E"),
        ("_RIC0", "KQp", "E"),
        ("_RIC0", "KAE", "E"),
        ("_RIC0", "KTE", "E"),
        ("_RIC0", "KTpE", "E"),
        ("_RIC0", "KVC0U", "E"),
        ("_RIC0", "KVC0TE", "E"),
        ("_RIC0", "KVC0SE", "E"),
        ("_RIC0KVC0S", "0p", "EE"),
    ] {
        let symbol = alloc::format!("{start}{}{end}", item.repeat(100));
        let Ok(ast) = parse_pooled(symbol.as_bytes(), crate::Budget::new(), None) else {
            panic!("{start}{item}..{end}: rejected");
        };
        for text in [alloc::format!("{ast}"), alloc::format!("{ast:#}")] {
            assert!(
                text.len() <= ast.envelope().bytes,
                "{start}{item}..{end}: {} bytes rendered, envelope {}",
                text.len(),
                ast.envelope().bytes
            );
        }
    }
}

/// The byte counter is an upper bound: rendering a parser-built tree never
/// writes more than its root's charge.
#[test]
fn print_bytes_cover_rendered_bytes() {
    for symbol in [
        "_RCs_3foo",
        "_RIC0hKj4_E",
        "_RNCNCNgCs6DXkGYLi8lr_2cc5spawn00B5_",
        "_RMC0TTTTTTpB8_EB7_EB6_EB5_EB4_EB3_E",
        "_ZN3foo17h05af221e174051e9E",
        "_RIC0Kanb_E",
        "_RNvNtCs1234_4test3foo3bar",
        // Binders, and lifetimes past `'z`.
        "_RMC0FG_Eu",
        "_RMC0FGzz_Eu",
        // A long list of alternatives.
        "_RYWaONNNNNNNNNNNNNEC1bCs_1a",
        // A literal of control characters.
        "_RIC0Ke01010101010101010101010101010101_E",
    ] {
        let ast =
            parse_pooled(symbol.as_bytes(), crate::Budget::new(), None).unwrap_or_else(|error| {
                panic!("{symbol}: must parse at the default budget: {error:?}")
            });
        let mut out = alloc::string::String::new();
        core::fmt::Write::write_fmt(&mut out, format_args!("{ast}")).unwrap();
        assert!(
            out.len() <= ast.envelope().bytes,
            "{symbol}: {} bytes rendered, envelope {}",
            out.len(),
            ast.envelope().bytes
        );
    }
}

#[test]
fn accessors_read_the_payload() {
    let ast = parse_pooled(b"_RNvC3foo3bar", crate::Budget::new(), None).unwrap();
    let root = ast.root();
    assert_eq!(root.kind(), Kind::Nested);
    assert_eq!(root.namespace(), Some(Namespace::Internal));
    assert_eq!(root.text(), None);
    assert_eq!(root.disambiguator(), None);

    let ident = root.children().get(1).unwrap();
    assert_eq!(ident.kind(), Kind::Ident);
    assert_eq!(ident.text(), Some(&b"bar"[..]));
    assert_eq!(ident.disambiguator(), Some(0));
    assert!(ident.children().is_empty());
}

#[test]
fn span_helpers() {
    let span = Span { start: 3, end: 7 };
    assert_eq!(span.len(), 4);
    assert!(!span.is_empty());
    assert!(Span { start: 3, end: 3 }.is_empty());
}

#[test]
fn namespace_tags_round_trip() {
    assert_eq!(Namespace::Closure.tag(), 'C');
    assert_eq!(Namespace::Shim.tag(), 'S');
    assert_eq!(Namespace::Other('X').tag(), 'X');
    assert_eq!(Namespace::Internal.tag(), 'a');
}

#[test]
fn lifetime_index_is_exposed() {
    let ast = parse_pooled(b"_RIC0L_E", crate::Budget::new(), None).unwrap();
    let lifetime = ast.root().children().get(1).unwrap();
    assert_eq!(lifetime.kind(), Kind::Lifetime);
    assert_eq!(lifetime.lifetime_index(), Some(0));
}

/// Spans stay inside the input, and a depth-first walk terminates: a node
/// is never its own ancestor. Repeated nodes are DAG sharing, not a cycle.
#[test]
fn graph_invariants() {
    for symbol in [
        "_ZN3foo3barE",
        "_RC3foo",
        "_RMC0TTTTTTpB8_EB7_EB6_EB5_EB4_EB3_E",
        "_RNCNCNgCs6DXkGYLi8lr_2cc5spawn00B5_",
        "_RIC0hKj4_E",
    ] {
        let ast = parse_pooled(symbol.as_bytes(), crate::Budget::new(), None).unwrap();
        let mut on_path: Vec<NodeRef<'_>> = Vec::new();
        let mut stack = vec![(ast.root(), 0_usize)];
        let mut entered = 0_usize;
        while let Some(top) = stack.last_mut() {
            let node = top.0;
            let index = top.1;
            if index == 0 {
                assert!(
                    !on_path.contains(&node),
                    "{symbol}: node is its own ancestor"
                );
                on_path.push(node);
                entered += 1;
                assert!(entered < 100_000, "{symbol}: walk did not terminate");
                if let Some(span) = node.span() {
                    assert!(span.start <= span.end, "{symbol}: inverted span");
                    assert!(
                        span.end as usize <= symbol.len(),
                        "{symbol}: span past the input"
                    );
                }
            }
            if let Some(child) = node.children().get(index) {
                top.1 += 1;
                stack.push((child, 0));
            } else {
                let _ = on_path.pop();
                let _ = stack.pop();
            }
        }
        assert!(entered > 0, "{symbol}: empty graph");
    }
}

// At the defaults the node budget fires before the work budget for
// node-only growth, and the fixed printability limit sits above the v0
// parse depth so the parser depth caps first.
const _: () = assert!(RUST_DEFAULT_NODES < 200_000);
const _: () = assert!(MAX_DEPTH <= MAX_PRINT_DEPTH);

#[test]
fn builder_charges_the_resolved_limits() {
    let limits = ParseLimits {
        work: 2,
        nodes: 1,
        ..crate::Budget::new().limits(crate::Scheme::RustV0)
    };
    let (mut arena, mut stack) = (Arena::default(), Vec::new());
    let mut builder = Builder::new(limits, &mut arena, &mut stack);
    let _ = builder
        .node(Kind::Ident, Text::NONE, None, NodeData::None, &[])
        .expect("first node");
    assert!(matches!(builder
            .node(Kind::Ident, Text::NONE, None, NodeData::None, &[])
            .unwrap_err(), e if e.budget_kind().is_some()));
}

#[test]
fn over_hard_values_are_clamped_to_the_ceilings() {
    let budget = crate::Budget::new()
        .with_input_bytes(usize::MAX)
        .with_parse_depth(usize::MAX)
        .with_work(usize::MAX)
        .with_nodes(usize::MAX)
        .with_expansion_visits(usize::MAX)
        .with_expansion_bytes(usize::MAX);
    let limits = budget.limits(crate::Scheme::RustV0);
    assert_eq!(limits.input, HARD_INPUT_RUST_V0);
    assert_eq!(limits.depth, HARD_DEPTH_RUST);
    assert_eq!(limits.work, HARD_WORK);
    assert_eq!(limits.nodes, HARD_NODES);
    assert_eq!(limits.expansion_visits, HARD_EXPANSION_VISITS);
    assert_eq!(limits.expansion_bytes, HARD_EXPANSION_BYTES);
}
