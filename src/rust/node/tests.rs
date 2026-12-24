use alloc::vec;
use alloc::vec::Vec;

use super::*;
use crate::rust::DEFAULT_BUDGET;
use crate::rust::parse_bytes_with_budget;

#[test]
fn print_envelope_counts_shared_references() {
    // The two elements of the tuple are one node.
    let ast = parse_bytes_with_budget(b"_RMC0TTmmEB3_E", DEFAULT_BUDGET).unwrap();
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
    ] {
        let ast =
            parse_bytes_with_budget(symbol.as_bytes(), DEFAULT_BUDGET).unwrap_or_else(|error| {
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
    let ast = parse_bytes_with_budget(b"_RNvC3foo3bar", DEFAULT_BUDGET).unwrap();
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
    let ast = parse_bytes_with_budget(b"_RIC0L_E", DEFAULT_BUDGET).unwrap();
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
        let ast = parse_bytes_with_budget(symbol.as_bytes(), DEFAULT_BUDGET).unwrap();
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
const _: () = assert!(MAX_NODES < MAX_WORK);
const _: () = assert!(MAX_DEPTH <= MAX_PRINT_DEPTH);

#[test]
fn builder_charges_the_resolved_limits() {
    let limits = ParserLimits {
        input: MAX_INPUT_LEN,
        depth: MAX_DEPTH,
        work: 2,
        nodes: 1,
        expansion_visits: DEFAULT_EXPANSION_VISITS,
        expansion_bytes: DEFAULT_EXPANSION_BYTES,
    };
    let (mut arena, mut stack) = (Arena::default(), Vec::new());
    let mut builder = Builder::new(limits, &mut arena, &mut stack);
    let _ = builder
        .node(Kind::Ident, Text::None, None, NodeData::None, &[])
        .expect("first node");
    assert!(matches!(builder
            .node(Kind::Ident, Text::None, None, NodeData::None, &[])
            .unwrap_err(), e if e.budget_kind().is_some()));
}

#[test]
fn hard_ceilings_mirror_the_budget_table() {
    use crate::budget::Limit;
    use crate::scheme::Scheme;

    let legacy = Scheme::RustLegacy.hard_budget();
    assert_eq!(legacy.input_bytes, Some(Limit::Bounded(HARD_INPUT_LEN)));
    assert_eq!(legacy.parse_depth, None);
    assert_eq!(legacy.work, Some(Limit::Bounded(HARD_WORK)));
    assert_eq!(legacy.nodes, Some(Limit::Bounded(HARD_NODES)));
    assert_eq!(
        legacy.expansion_visits,
        Some(Limit::Bounded(HARD_EXPANSION_VISITS))
    );
    assert_eq!(
        legacy.expansion_bytes,
        Some(Limit::Bounded(HARD_EXPANSION_BYTES))
    );

    let v0 = Scheme::RustV0.hard_budget();
    assert_eq!(v0.input_bytes, Some(Limit::Bounded(HARD_INPUT_LEN_V0)));
    assert_eq!(v0.parse_depth, Some(Limit::Bounded(HARD_DEPTH as usize)));
    assert_eq!(v0.work, Some(Limit::Bounded(HARD_WORK)));
    assert_eq!(v0.nodes, Some(Limit::Bounded(HARD_NODES)));
    assert_eq!(
        v0.expansion_visits,
        Some(Limit::Bounded(HARD_EXPANSION_VISITS))
    );
    assert_eq!(
        v0.expansion_bytes,
        Some(Limit::Bounded(HARD_EXPANSION_BYTES))
    );
}

/// The default expansion gates are the ones the policy table reports, so
/// the two tables cannot drift apart.
#[test]
fn default_expansion_gates_mirror_the_budget_table() {
    for scheme in [crate::Scheme::RustLegacy, crate::Scheme::RustV0] {
        let budget = scheme.default_overrides();
        assert_eq!(budget.expansion_visits, Some(DEFAULT_EXPANSION_VISITS));
        assert_eq!(budget.expansion_bytes, Some(DEFAULT_EXPANSION_BYTES));
    }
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
    let limits = ParserLimits::from_effective(budget.effective(crate::Scheme::RustV0), true);
    assert_eq!(limits.input, HARD_INPUT_LEN_V0);
    assert_eq!(limits.depth, HARD_DEPTH);
    assert_eq!(limits.work, HARD_WORK);
    assert_eq!(limits.nodes, HARD_NODES);
    assert_eq!(limits.expansion_visits, HARD_EXPANSION_VISITS);
    assert_eq!(limits.expansion_bytes, HARD_EXPANSION_BYTES);
}

#[test]
fn absent_dimensions_keep_the_compiled_in_defaults() {
    for (scheme, v0) in [
        (crate::Scheme::RustLegacy, false),
        (crate::Scheme::RustV0, true),
    ] {
        let limits = ParserLimits::from_effective(crate::Budget::new().effective(scheme), v0);
        assert_eq!(
            limits,
            ParserLimits {
                input: MAX_INPUT_LEN,
                depth: MAX_DEPTH,
                work: MAX_WORK,
                nodes: MAX_NODES,
                expansion_visits: DEFAULT_EXPANSION_VISITS,
                expansion_bytes: DEFAULT_EXPANSION_BYTES,
            },
            "{scheme}"
        );
    }
}
