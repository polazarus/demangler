use crate::budget::SWIFT_DEFAULT_NODES;
use alloc::string::ToString;

use super::*;
use crate::arena::MAX_KEPT;
use crate::swift::{Ast, parse_bytes_with_budget, parse_pooled};
use crate::{Budget, Scheme};

/// Symbols of both grammars, small and large in turn, so that reused memory
/// shrinks and grows.
const SYMBOLS: &[&str] = &[
    "$s4main3fooyySiF",
    "$sSiD",
    "$s13TangentVector16_Differentiation14DifferentiablePQzAaDQy_SdAFIegnnnr_TJSdSSSpSrSUSP",
    "_TtSi",
    "_TFC3red11BaseClassEHcfzT1aSi_S0_",
    "$s4main1x_1y_WZ",
    "_TtGSqGSaC5sugar7MyClass__",
];

fn parse<'a>(symbol: &'a str, pool: &Pool) -> Ast<'a> {
    parse_pooled(
        symbol.as_bytes(),
        Scheme::SwiftStable.default_budget(),
        Some(pool),
    )
    .unwrap()
}

fn expected(symbol: &str) -> String {
    parse_bytes_with_budget(symbol.as_bytes(), Scheme::SwiftStable.default_budget())
        .unwrap()
        .to_string()
}

fn context() -> Context<'static> {
    Context::new(b"", SWIFT_DEFAULT_NODES, None)
}

fn leaf(context: &mut Context<'_>, text: &str) -> NodeId {
    let leaf = context.builder_text(Kind::Identifier, text);
    context.build(leaf)
}

fn parent(context: &mut Context<'_>, children: &[NodeId]) -> NodeId {
    let mut node = context.builder(Kind::Tuple);
    for &child in children {
        context.push(&mut node, child);
    }
    context.build(node)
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

/// A failed parse leaves operands, words, substitutions and unfinished entries
/// behind; none of them may reach the next symbol.
#[test]
fn a_failed_parse_returns_its_memory_clean() {
    let pool = Pool::default();
    for symbol in [
        "$s4main3fooyySiFq",
        "$sSiIegyyyyyyyy_D",
        "$s4main3fooyyFTf4ccccc_n",
        "$s4main3fooyyFTf4ccccc",
        "_TtTSiSi",
        "_TtGSaSi",
        "_TTSf4cpfr3foo_",
    ] {
        let failed = parse_pooled(
            symbol.as_bytes(),
            Scheme::SwiftStable.default_budget(),
            Some(&pool),
        );
        assert!(failed.is_err(), "{symbol}");
        assert!(pool.pooled() <= 1);
        // These name a word and a substitution the symbol does not have.
        for dangling in ["$s0A3FooyyF", "$sABD", "$s_D", "_TtS_"] {
            let failed = parse_pooled(
                dangling.as_bytes(),
                Scheme::SwiftStable.default_budget(),
                Some(&pool),
            );
            assert!(failed.is_err(), "{dangling} after {symbol}");
        }
        for symbol in SYMBOLS {
            assert_eq!(parse(symbol, &pool).to_string(), expected(symbol));
            assert_eq!(pool.pooled(), 1);
        }
    }
}

/// One huge symbol must not leave its memory behind.
#[test]
fn oversized_memory_is_not_kept() {
    let pool = Pool::default();
    let budget = Budget::new()
        .with_expansion_bytes(1 << 30)
        .with_expansion_visits(1 << 30)
        .effective(Scheme::SwiftStable);
    for symbol in [
        alloc::format!("$sSi_{}tD", "Si".repeat(5000)),
        alloc::format!("_TtT{}_", "Si".repeat(5000)),
        alloc::format!("$s4main5000{}yyF", "\\".repeat(5000)),
    ] {
        drop(parse_pooled(symbol.as_bytes(), budget, Some(&pool)).unwrap());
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
    let mut context = context();
    let shared = leaf(&mut context, "A");
    let root = parent(&mut context, &[shared, shared]);
    let (_, envelope) = context.finish(root);
    assert_eq!((envelope.visits, envelope.depth), (3, 2));
    assert_eq!(envelope.bytes, 3 * PRINT_NODE_OVERHEAD + 2);
}

/// A parameter count prints one name per counted parameter.
#[test]
fn the_envelope_counts_generic_parameters() {
    let mut context = context();
    let count = context.builder_value(Kind::DependentGenericParamCount, 1000);
    let count = context.build(count);
    let (_, envelope) = context.finish(count);
    assert_eq!(envelope.visits, 1001);
    assert_eq!(
        envelope.bytes,
        PRINT_NODE_OVERHEAD + 1000 * GENERIC_PARAM_BYTES
    );
}

/// Each node doubles the visits, so the sums overflow and must saturate.
#[test]
fn the_envelope_saturates() {
    let mut context = context();
    let mut root = leaf(&mut context, "A");
    for _ in 0..70_000 {
        root = parent(&mut context, &[root, root]);
    }
    let (_, envelope) = context.finish(root);
    assert_eq!(envelope.visits, usize::MAX);
    assert_eq!(envelope.bytes, usize::MAX);
    assert_eq!(envelope.depth, u16::MAX);
}

#[test]
fn text_is_borrowed_or_copied() {
    for (input, place) in [
        (&b"4main"[..], Place::symbol(1, 4)),
        // A symbol that is not UTF-8 has no `str` to borrow from.
        (b"4main\xff", Place::generated(0, 4)),
    ] {
        let mut context = Context::new(input, SWIFT_DEFAULT_NODES, None);
        let text = core::str::from_utf8(&input[1..5]).unwrap();
        let copy = Place::generated(if input.len() == 5 { 0 } else { 4 }, 5);
        for (text, place) in [(text, place), ("Swift", copy)] {
            let id = leaf(&mut context, text);
            assert_eq!(context.node(id).text(), Some(text));
            assert_eq!(context.node(id).stored().text(), place);
        }
        let number = 7;
        let id = context.builder_format(Kind::BuiltinTypeName, format_args!("Int{number}"));
        let id = context.build(id);
        assert_eq!(context.node(id).text(), Some("Int7"));
    }
}

#[test]
fn lists_join_in_order() {
    let mut context = context();
    let ids = ["a", "b", "c", "d", "e"].map(|text| leaf(&mut context, text));
    let (mut left, mut right, mut empty) = (List::new(), List::new(), List::new());
    context.append(&mut left, ids[1]);
    context.prepend(&mut right, ids[3]);
    context.prepend(&mut left, ids[0]);
    context.prepend(&mut right, ids[2]);
    context.join(&mut empty, left);
    context.join(&mut empty, List::new());
    context.join(&mut empty, right);
    context.append(&mut empty, ids[4]);
    let mut node = context.builder(Kind::Tuple);
    context.push_list(&mut node, empty);
    let node = context.build(node);
    let children = context.node(node).children();
    let text: String = children.iter().filter_map(NodeRef::text).collect();
    assert_eq!(text, "abcde");
}

#[test]
fn copies_preserve_payload_and_children() {
    let mut context = context();
    let child = leaf(&mut context, "A");
    let mut node = context.builder_accessor(Kind::Subscript, Accessor::Setter);
    context.push(&mut node, child);
    let node = context.build(node);

    let rebuilt = context.relabel(node, Kind::Variable);
    assert_eq!(context.kind(rebuilt), Kind::Variable);
    assert_eq!(
        context.node(rebuilt).accessor_code(),
        Some(Accessor::Setter)
    );
    assert_eq!(context.child(rebuilt, 0), Some(child));

    let extra = leaf(&mut context, "B");
    let used = context.used();
    let appended = context.append_child(node, extra);
    assert_eq!(context.used(), used + 1, "a copy is charged");
    assert_eq!(context.child_count(appended), 2);
    assert_eq!(context.child(appended, 1), Some(extra));
    assert_eq!(context.child_count(node), 1, "the source stays immutable");
}

#[test]
fn payload_accessors_read_the_data() {
    let mut context = context();

    let number = context.builder_value(Kind::Number, 7);
    let number = context.build(number);
    let number = context.node(number);
    assert_eq!(number.number_value(), 7);
    assert_eq!(number.number_len(), 0);

    let index = context.builder_index(Kind::ExplicitClosure, 4);
    let index = context.build(index);
    let index = context.node(index);
    assert_eq!(index.entity_index(), 4);

    let slot = context.builder_global(Global::FieldOffset, GlobalOperand::Directness(true));
    let slot = context.build(slot);
    let slot = context.node(slot);
    assert_eq!(slot.global_code(), Some(Global::FieldOffset));
    assert_eq!(slot.global_operand(), GlobalOperand::Directness(true));

    let accessor = context.builder_accessor(Kind::Variable, Accessor::Getter);
    let accessor = context.build(accessor);
    let accessor = context.node(accessor);
    assert_eq!(accessor.accessor_code(), Some(Accessor::Getter));

    let role = context.builder_macro_role(Kind::AttachedMacroExpansion, MacroRole::Preamble);
    let role = context.build(role);
    let role = context.node(role);
    assert_eq!(role.macro_role(), Some(MacroRole::Preamble));

    let layout = context.builder_layout(b'T').unwrap();
    let layout = context.build(layout);
    let layout = context.node(layout);
    assert_eq!(layout.layout_code(), LayoutCode::Trivial);

    assert!(LayoutCode::from_byte(b'x').is_none());
}

#[test]
fn budget_is_enforced() {
    let mut context = context();
    for _ in 0..SWIFT_DEFAULT_NODES {
        let _ = context.builder(Kind::Identifier);
    }
    assert!(!context.failed());
    let _ = context.builder(Kind::Identifier);
    assert!(context.failed());
}

#[test]
fn every_payload_family_relabels() {
    let mut context = context();
    let nodes = [
        context.builder_text(Kind::Identifier, "Foo"),
        context.builder_value(Kind::Number, 1),
        context.builder_index(Kind::ExplicitClosure, 2),
        context.builder(Kind::Tuple),
        context.builder_global(Global::TypeMetadata, GlobalOperand::None),
        context.builder_accessor(Kind::Subscript, Accessor::Getter),
        context.builder_impl(Kind::ImplConvention, b'g'),
        context.builder_macro_role(Kind::AttachedMacroExpansion, MacroRole::Peer),
        context.builder_autodiff(Kind::AutoDiffFunctionKind, AutoDiffCode::Reverse),
        context.builder_generic_specialization(GenericSpecializationKind::Inlined, false),
        context.builder_function_signature_specialization(true),
        context.builder_function_spec(true),
        context.builder_keypath(KeyPathKind::AppliedMethod),
        context.builder_layout(b'e').unwrap(),
        context.builder_deinit(DeinitializerKind::Deallocating),
        context.builder_attribute(AttributeKind::Override),
    ];
    for builder in nodes {
        let id = context.build(builder);
        let data = context.node(id).data();
        let relabelled = context.relabel(id, Kind::Tuple);
        assert_eq!(context.kind(relabelled), Kind::Tuple);
        assert_eq!(context.node(relabelled).data(), data);
    }
    let _ = core::format_args!("{context:?}");
}

/// A payload is parsed while the containing tree is unfinished, so it needs an
/// arena of its own; the pool keeps both.
#[test]
fn a_nested_payload_uses_the_pool() {
    let pool = Pool::default();
    let symbol = "_TTSf4cpfr20_TF4main6calleeFT_T__n___TF4main3fooFT_T_";
    for _ in 0..3 {
        assert_eq!(parse(symbol, &pool).to_string(), expected(symbol));
        assert_eq!(pool.pooled(), 2);
    }
    assert!(expected(symbol).contains("main.callee() -> ()"));
}

/// Numbers are stored where a text would be, and are never taken for one.
#[test]
fn numbers_are_not_a_text() {
    let mut context = context();
    let operands = [
        GlobalOperand::None,
        GlobalOperand::Index(7),
        GlobalOperand::Index(u32::MAX),
        GlobalOperand::IndexAndResume {
            index: 1 << 31,
            style: ResumeStyle::Suspend,
        },
        GlobalOperand::IndexAndResume {
            index: 0,
            style: ResumeStyle::Await,
        },
        GlobalOperand::Directness(false),
        GlobalOperand::Directness(true),
    ];
    let payloads = operands
        .map(|operand| NodeData::Global {
            code: Global::TypeMetadata,
            operand,
        })
        .into_iter()
        .chain([
            NodeData::Index(u32::MAX),
            NodeData::Index(0),
            NodeData::Number { value: 0, len: 1 },
            NodeData::Number {
                value: u32::MAX,
                len: u32::MAX,
            },
        ]);
    for data in payloads {
        let node = context.builder_with(Kind::Number, data);
        let id = context.build(node);
        assert_eq!(context.node(id).data(), data);
        assert_eq!(context.node(id).text(), None);

        let mut node = node;
        node.set_data(NodeData::Impl { code: 1 });
        let id = context.build(node);
        assert_eq!(context.node(id).data(), NodeData::Impl { code: 1 });
        assert_eq!(context.node(id).text(), None);
    }
}

/// A copy keeps its numbers, and the numbers may be set one by one.
#[test]
fn copies_keep_their_numbers() {
    let mut context = context();
    let child = leaf(&mut context, "A");
    let mut node = context.builder_value(Kind::DependentGenericParamType, 3);
    node.set_len(5);
    let data = NodeData::Number { value: 3, len: 5 };
    let id = context.build(node);
    let relabelled = context.relabel(id, Kind::Number);
    let parent = context.append_child(id, child);
    for copy in [id, relabelled, parent] {
        assert_eq!(context.node(copy).data(), data);
        assert_eq!(context.node(copy).text(), None);
    }
    assert_eq!(context.child(parent, 0), Some(child));

    // Only a pair of numbers has a second one.
    let mut node = context.builder_index(Kind::ExplicitClosure, 4);
    node.set_len(9);
    let id = context.build(node);
    assert_eq!(context.node(id).data(), NodeData::Index(4));
}

/// The payload a kind starts with is the zero of its family.
#[test]
fn a_kind_starts_with_its_payload() {
    let mut context = context();
    for (kind, data) in [
        (Kind::Tuple, NodeData::None),
        (Kind::Number, NodeData::Number { value: 0, len: 0 }),
        (Kind::ExplicitClosure, NodeData::Index(0)),
        (Kind::ImplConvention, NodeData::Impl { code: 0 }),
        (
            Kind::FuncSpecParam,
            NodeData::FunctionSpec { is_return: false },
        ),
        (Kind::Attribute, NodeData::Attribute(AttributeKind::Objc)),
    ] {
        let node = context.builder(kind);
        let id = context.build(node);
        assert_eq!(context.node(id).data(), data);
    }
}
