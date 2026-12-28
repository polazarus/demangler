use super::*;
use crate::budget::ParseLimits;
use crate::parse::{Limits, State};

fn state() -> State {
    State::new(Limits {
        input: 64,
        depth: 4,
        work: 1024,
    })
}

fn parser<'a>(state: &mut State) -> Parser<'a, '_> {
    let cursor = Cursor::new(b"", 0, state).expect("empty input fits the budget");
    let limits = ParseLimits::new(
        crate::Scheme::SwiftStable.default_budget(),
        crate::Scheme::SwiftStable,
    );
    Parser::new(cursor, b"", false, limits, None)
}

/// Render a stable Swift symbol, or `None` when it is rejected.
fn render(symbol: &str) -> Option<std::string::String> {
    let ast = crate::swift::parse_bytes_with_budget(
        symbol.as_bytes(),
        crate::Scheme::SwiftStable.default_budget(),
    )
    .ok()?;
    Some(std::format!("{ast}"))
}

/// Find the first node of `kind` in the parsed tree.
fn find<'t>(ast: &'t crate::swift::Ast<'_>, kind: Kind) -> Option<NodeRef<'t>> {
    let mut stack = std::vec![ast.root()];
    while let Some(node) = stack.pop() {
        if node.kind() == kind {
            return Some(node);
        }
        stack.extend(node.children());
    }
    None
}

#[test]
fn macro_expansion_roles_include_preamble() {
    // `fMq` is an attached role the grammar defines; an unknown role letter
    // must reject instead of defaulting to a known one.
    let rendered = render("$s1a1b1cfMq0_").expect("preamble macro expands");
    assert!(rendered.contains("preamble macro"), "{rendered}");
    assert!(render("$s1a1b1cfMx0_").is_none());
}

#[test]
fn layout_constraint_codes_are_validated() {
    let ast = crate::swift::parse_bytes_with_budget(
        b"$s1a1bRlzE3_5_1c",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .expect("layout requirement parses");
    let node = find(&ast, Kind::DependentGenericLayoutRequirement).expect("layout node");
    assert_eq!(node.layout_code(), LayoutCode::TrivialExactSizeAndAlignment);
    assert_eq!(node.child_count(), 3, "subject, size and alignment");
    assert_eq!(node.child(1).map(NodeRef::number_value), Some(4));
    assert_eq!(node.child(2).map(NodeRef::number_value), Some(6));

    let ast = crate::swift::parse_bytes_with_budget(
        b"$s1a1bRlzS3_1c",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .expect("stride layout parses");
    let node = find(&ast, Kind::DependentGenericLayoutRequirement).expect("layout node");
    assert_eq!(node.layout_code(), LayoutCode::TrivialStride);
    assert_eq!(node.child_count(), 2, "subject and size");

    assert!(render("$s1a1bRlzx1c").is_none(), "unknown letters reject");
}

#[test]
fn differentiable_function_type_codes_are_validated() {
    for (symbol, code) in [
        ("$sSiyYjfc", AutoDiffCode::Forward),
        ("$sSiyYjrc", AutoDiffCode::Reverse),
        ("$sSiyYjdc", AutoDiffCode::Differential),
        ("$sSiyYjlc", AutoDiffCode::Linear),
    ] {
        let ast = crate::swift::parse_bytes_with_budget(
            symbol.as_bytes(),
            crate::Scheme::SwiftStable.default_budget(),
        )
        .expect("annotation parses");
        let node = find(&ast, Kind::DifferentiableFunctionType).expect("annotation node");
        assert_eq!(node.autodiff_code(), code);
    }
    // `p` belongs to `AutoDiffFunctionKind` only; other bytes are invalid.
    assert!(render("$sSiyYjpc").is_none());
    assert!(render("$sSiyYjXc").is_none());
}

#[test]
fn specialization_kinds_are_closed() {
    assert_eq!(
        specialization_kind(b'g'),
        Some(GenericSpecializationKind::Generic)
    );
    assert_eq!(
        specialization_kind(b'G'),
        Some(GenericSpecializationKind::NotReabstracted)
    );
    assert_eq!(
        specialization_kind(b'B'),
        Some(GenericSpecializationKind::ResilienceDomain)
    );
    assert_eq!(
        specialization_kind(b's'),
        Some(GenericSpecializationKind::Prespecialized)
    );
    assert_eq!(
        specialization_kind(b'i'),
        Some(GenericSpecializationKind::Inlined)
    );
    for code in *b"tfpPx" {
        assert_eq!(specialization_kind(code), None, "{code:?}");
    }
}

#[test]
fn representation_changed_flag_is_recorded() {
    let ast = crate::swift::parse_bytes_with_budget(
        b"$s1a1b1cSiyTgr5",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .expect("specialization parses");
    let node = find(&ast, Kind::GenericSpecialization).expect("specialization node");
    assert_eq!(
        node.generic_specialization(),
        Some((GenericSpecializationKind::Generic, true))
    );

    let ast = crate::swift::parse_bytes_with_budget(
        b"$s1a1b1cSiyTfr5",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .expect("specialization parses");
    let node = find(&ast, Kind::FunctionSignatureSpecialization).expect("spec node");
    assert!(node.function_signature_representation_changed());

    assert!(
        render("$s1a1b1cSiyTp5").is_none(),
        "partial specializations reject"
    );
}

/// The elements of `list`.
fn nodes(parser: &Parser<'_, '_>, mut list: List) -> std::vec::Vec<NodeId> {
    core::iter::from_fn(|| parser.context.pop_first(&mut list)).collect()
}

/// Push `elements` nodes below `marker`, so the loop pops them in reverse.
fn push_list(parser: &mut Parser<'_, '_>, elements: usize) {
    let bottom = parser.alloc(Kind::Identifier).unwrap();
    let marker = parser.alloc(Kind::FirstElementMarker).unwrap();
    parser.push(bottom);
    parser.push(marker);
    for _ in 1..elements {
        let node = parser.alloc(Kind::Identifier).unwrap();
        parser.push(node);
    }
}

#[test]
fn a_popped_list_is_in_logical_order() {
    let mut state = state();
    let mut parser = parser(&mut state);
    let first = parser.alloc(Kind::Identifier).unwrap();
    let marker = parser.alloc(Kind::FirstElementMarker).unwrap();
    let last = parser.alloc(Kind::Identifier).unwrap();
    parser.push(first);
    parser.push(marker);
    parser.push(last);

    let elements = parser.pop_list(Parser::pop_any).expect("well-formed list");
    assert_eq!(nodes(&parser, elements), [first, last]);
}

#[test]
fn list_length_is_bounded_by_the_node_budget_alone() {
    let mut state = state();
    let mut parser = parser(&mut state);

    push_list(&mut parser, 100);
    let elements = parser
        .pop_list(Parser::pop_any)
        .expect("a list has no length cap of its own");
    assert_eq!(nodes(&parser, elements).len(), 100);
}

#[test]
fn packs_and_rare_types_are_read() {
    // Names of the libraries of Swift 6, and types as debug information has them.
    for (symbol, expected) in [
        (
            "$s20FoundationEssentials9PredicateV4trueACyxxQp_QPGvgZ",
            "static FoundationEssentials.Predicate.true.getter : FoundationEssentials.Predicate<Pack{repeat A}>",
        ),
        (
            "$s20FoundationEssentials17PredicateBindingsVyAcA0C11ExpressionsO8VariableVy_xG_xtxQpcRvzlufC",
            "FoundationEssentials.PredicateBindings.init<each A>(repeat (FoundationEssentials.PredicateExpressions.Variable<A>, A)) -> FoundationEssentials.PredicateBindings",
        ),
        (
            "$s10Foundation12OutputStreamC8toMemoryACXDyFZ",
            "static Foundation.OutputStream.toMemory() -> Self",
        ),
        (
            "$ss7KeyPathC20FoundationEssentialsE21_unsafeAssumeSendables0G0_AByxq_GXcvg",
            "(extension in FoundationEssentials):Swift.KeyPath._unsafeAssumeSendable.getter : Swift.KeyPath<A, B> & Swift.Sendable",
        ),
        // The marker names the second parameter.
        ("$s1a1byyq_xQpRv_r0_lF", "a.b<A, each B>(repeat B) -> ()"),
        (
            "$s1a1byyx_q_txQpq_RhzRvzRv_r0_lF",
            "a.b<each A, each B where A.shape == B.shape>(repeat (A, B)) -> ()",
        ),
        ("$s1a1byyxSiRVzlF", "a.b<let A: Swift.Int>(A) -> ()"),
        ("$sSi_SSQSdD", "@direct Pack{Swift.Int, Swift.String}"),
        ("$syQSiD", "@indirect Pack{}"),
        ("$sxQe0_D", "/* level: 1 */ each A"),
        ("$sSiXbD", "@box Swift.Int"),
        ("$sXeD", "<ERROR TYPE>"),
        ("$sSiXSqD", "Swift.Int?"),
        ("$sSiycXSqXSaD", "[(() -> Swift.Int)?]"),
        ("$sSSSiXSDXSpD", "([Swift.String : Swift.Int])"),
    ] {
        assert_eq!(render(symbol).as_deref(), Some(expected), "{symbol}");
    }
    for symbol in [
        "$sxQpD",
        "$sQPD",
        "$sSi_SSQSxD",
        "$sxQeD",
        "$sXDD",
        "$sSiXcD",
        "$sSiXSxD",
        "$sSiXSDD",
    ] {
        assert!(render(symbol).is_none(), "{symbol}");
    }
}
