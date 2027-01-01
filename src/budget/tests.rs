use super::*;

#[test]
fn a_new_budget_leaves_every_dimension_at_its_default() {
    let budget = Budget::new();
    assert_eq!(budget, Budget::default());
    assert_eq!(budget.input_bytes, None);
    assert_eq!(budget.parse_depth, None);
    assert_eq!(budget.work, None);
    assert_eq!(budget.nodes, None);
}

#[test]
fn builders_set_one_dimension_each() {
    let budget = Budget::new()
        .with_input_bytes(1024)
        .with_parse_depth(16)
        .with_work(4096)
        .with_nodes(32);
    assert_eq!(budget, policy(Some(1024), Some(16), Some(4096), Some(32)));
}

#[test]
fn expansion_builders_set_only_their_own_dimension() {
    let visits = Budget::new().with_expansion_visits(4096);
    assert_eq!(visits.expansion_visits, Some(4096));
    assert_eq!(visits.expansion_bytes, None);

    let bytes = Budget::new().with_expansion_bytes(1 << 16);
    assert_eq!(bytes.expansion_visits, None);
    assert_eq!(bytes.expansion_bytes, Some(1 << 16));

    assert_eq!(
        Budget::new()
            .with_expansion_visits(4096)
            .with_expansion_bytes(1 << 16),
        expansion(Budget::new(), 4096, 1 << 16)
    );
}

#[test]
fn every_scheme_reports_defaults_within_its_hard_caps() {
    for &scheme in Scheme::ALL {
        let default = scheme.default_overrides();
        let hard = scheme.hard_budget();
        let dimensions = [
            ("input_bytes", default.input_bytes, hard.input_bytes),
            ("parse_depth", default.parse_depth, hard.parse_depth),
            ("work", default.work, hard.work),
            ("nodes", default.nodes, hard.nodes),
            (
                "expansion_visits",
                default.expansion_visits,
                hard.expansion_visits,
            ),
            (
                "expansion_bytes",
                default.expansion_bytes,
                hard.expansion_bytes,
            ),
        ];
        for (name, default, hard) in dimensions {
            match (default, hard) {
                (None, None | Some(Limit::Unbounded)) => {}
                (Some(value), Some(Limit::Bounded(ceiling))) => {
                    assert!(
                        value <= ceiling,
                        "{scheme}: {name} default {value} exceeds its hard cap {ceiling}"
                    );
                }
                (default, hard) => panic!(
                    "{scheme}: {name} has an inconsistent default/hard pair: {default:?}/{hard:?}"
                ),
            }
        }
    }
}

#[test]
fn the_no_override_budget_reports_the_defaults() {
    for &scheme in Scheme::ALL {
        assert_eq!(
            Budget::default().effective(scheme),
            scheme.default_overrides().effective(scheme),
            "{scheme}"
        );
    }
}

/// The table of defaults is what a budget that says them resolves to.
#[cfg(feature = "_any")]
#[test]
fn the_default_limits_are_the_resolved_ones() {
    for &scheme in Scheme::ALL {
        let explicit = scheme.default_overrides();
        assert_eq!(
            Budget::new().limits(scheme),
            explicit.limits(scheme),
            "{scheme}"
        );
    }
}

#[test]
fn lowering_overrides_are_kept() {
    let budget = Budget::new()
        .with_input_bytes(1024)
        .with_parse_depth(8)
        .with_work(4096)
        .with_nodes(64)
        .with_expansion_visits(512)
        .with_expansion_bytes(8192);
    let effective = budget.effective(Scheme::RustV0);
    assert_eq!(effective.input_bytes, Some(Limit::Bounded(1024)));
    assert_eq!(effective.parse_depth, Some(Limit::Bounded(8)));
    assert_eq!(effective.work, Some(Limit::Bounded(4096)));
    assert_eq!(effective.nodes, Some(Limit::Bounded(64)));
    assert_eq!(effective.expansion_visits, Some(Limit::Bounded(512)));
    assert_eq!(effective.expansion_bytes, Some(Limit::Bounded(8192)));
}

#[test]
fn raising_overrides_are_clamped_to_the_hard_caps() {
    let budget = Budget::new()
        .with_input_bytes(usize::MAX)
        .with_parse_depth(usize::MAX)
        .with_work(usize::MAX)
        .with_nodes(usize::MAX)
        .with_expansion_visits(usize::MAX)
        .with_expansion_bytes(usize::MAX);
    let effective = budget.effective(Scheme::CppItanium);
    assert_eq!(effective.input_bytes, Some(Limit::Bounded(HARD_INPUT)));
    assert_eq!(effective.parse_depth, Some(Limit::Bounded(256)));
    assert_eq!(effective.work, Some(Limit::Bounded(HARD_WORK)));
    assert_eq!(effective.nodes, Some(Limit::Bounded(HARD_NODES)));
    assert_eq!(
        effective.expansion_visits,
        Some(Limit::Bounded(HARD_EXPANSION_VISITS))
    );
    assert_eq!(
        effective.expansion_bytes,
        Some(Limit::Bounded(HARD_EXPANSION_BYTES))
    );
}

#[test]
fn rust_v0_clamps_its_memory_derived_input_cap() {
    let budget = Budget::new().with_input_bytes(usize::MAX);
    assert_eq!(
        budget.effective(Scheme::RustV0).input_bytes,
        Some(Limit::Bounded(HARD_INPUT_RUST_V0))
    );
    assert_eq!(
        budget.effective(Scheme::RustLegacy).input_bytes,
        Some(Limit::Bounded(HARD_INPUT))
    );
}

#[test]
fn a_zero_override_asks_for_rejection_at_that_dimension() {
    let budget = Budget::new()
        .with_input_bytes(0)
        .with_parse_depth(0)
        .with_work(0)
        .with_nodes(0)
        .with_expansion_visits(0)
        .with_expansion_bytes(0);
    let effective = budget.effective(Scheme::D);
    assert_eq!(effective.input_bytes, Some(Limit::Bounded(0)));
    assert_eq!(effective.parse_depth, Some(Limit::Bounded(0)));
    assert_eq!(effective.work, Some(Limit::Bounded(0)));
    assert_eq!(effective.nodes, Some(Limit::Bounded(0)));
    assert_eq!(effective.expansion_visits, Some(Limit::Bounded(0)));
    assert_eq!(effective.expansion_bytes, Some(Limit::Bounded(0)));
}

#[test]
fn expansion_defaults_are_per_scheme() {
    for (scheme, visits, bytes) in [
        (
            Scheme::RustLegacy,
            RUST_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::RustV0,
            RUST_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::SwiftStable,
            SWIFT_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::SwiftLegacy,
            SWIFT_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppItanium,
            CPP_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppMsvc,
            CPP_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppGnuV2,
            LEGACY_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppArm,
            LEGACY_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppEdg,
            LEGACY_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::CppHp,
            LEGACY_DEFAULT_EXPANSION_VISITS,
            DEFAULT_EXPANSION_BYTES,
        ),
        (
            Scheme::D,
            D_DEFAULT_EXPANSION_VISITS,
            D_DEFAULT_EXPANSION_BYTES,
        ),
    ] {
        let budget = scheme.default_overrides();
        assert_eq!(budget.expansion_visits, Some(visits), "{scheme}");
        assert_eq!(budget.expansion_bytes, Some(bytes), "{scheme}");
        assert_eq!(
            budget.effective(scheme).expansion_visits,
            Some(Limit::Bounded(visits)),
            "{scheme}"
        );
    }
}

#[test]
fn linear_schemes_have_no_expansion_gate() {
    for scheme in [
        Scheme::C,
        Scheme::Unknown,
        Scheme::Go,
        Scheme::ObjC,
        Scheme::KotlinNative,
        Scheme::Jni,
        Scheme::Ada,
        Scheme::Fortran,
        Scheme::Delphi,
        Scheme::OCaml,
    ] {
        let effective = Budget::new()
            .with_expansion_visits(1)
            .with_expansion_bytes(1)
            .effective(scheme);
        assert_eq!(effective.expansion_visits, None, "{scheme}");
        assert_eq!(effective.expansion_bytes, None, "{scheme}");
        assert_eq!(
            scheme.default_overrides().expansion_visits,
            None,
            "{scheme}"
        );
        assert_eq!(scheme.hard_budget().expansion_visits, None, "{scheme}");
    }
}

#[test]
fn expansion_hard_caps_are_per_scheme() {
    let budget = Budget::new()
        .with_expansion_visits(usize::MAX)
        .with_expansion_bytes(usize::MAX);
    for scheme in [
        Scheme::RustLegacy,
        Scheme::RustV0,
        Scheme::SwiftStable,
        Scheme::SwiftLegacy,
        Scheme::CppItanium,
        Scheme::CppMsvc,
        Scheme::CppGnuV2,
        Scheme::CppArm,
        Scheme::CppEdg,
        Scheme::CppHp,
    ] {
        let effective = budget.effective(scheme);
        assert_eq!(
            effective.expansion_visits,
            Some(Limit::Bounded(HARD_EXPANSION_VISITS)),
            "{scheme}"
        );
        assert_eq!(
            effective.expansion_bytes,
            Some(Limit::Bounded(HARD_EXPANSION_BYTES)),
            "{scheme}"
        );
    }
    let d = budget.effective(Scheme::D);
    assert_eq!(
        d.expansion_visits,
        Some(Limit::Bounded(D_HARD_EXPANSION_VISITS))
    );
    assert_eq!(
        d.expansion_bytes,
        Some(Limit::Bounded(HARD_EXPANSION_BYTES))
    );
}

#[test]
fn one_budget_resolves_per_scheme() {
    let budget = Budget::new().with_parse_depth(100);
    assert_eq!(
        budget.effective(Scheme::CppItanium).parse_depth,
        Some(Limit::Bounded(100))
    );
    assert_eq!(
        budget.effective(Scheme::CppGnuV2).parse_depth,
        Some(Limit::Bounded(64))
    );
    assert_eq!(
        budget.effective(Scheme::ObjC).parse_depth,
        Some(Limit::Bounded(1))
    );
    assert_eq!(
        budget.effective(Scheme::SwiftStable).parse_depth,
        Some(Limit::Bounded(100))
    );
}

#[test]
fn pass_through_schemes_have_no_dimensions() {
    for scheme in [Scheme::C, Scheme::Unknown] {
        let effective = Budget::new()
            .with_input_bytes(1)
            .with_parse_depth(1)
            .with_work(1)
            .with_nodes(1)
            .with_expansion_visits(1)
            .with_expansion_bytes(1)
            .effective(scheme);
        assert_eq!(effective.input_bytes, None, "{scheme}");
        assert_eq!(effective.parse_depth, None, "{scheme}");
        assert_eq!(effective.work, None, "{scheme}");
        assert_eq!(effective.nodes, None, "{scheme}");
        assert_eq!(effective.expansion_visits, None, "{scheme}");
        assert_eq!(effective.expansion_bytes, None, "{scheme}");
    }
}

#[test]
fn uncapped_node_dimensions_stay_unbounded() {
    for scheme in [Scheme::Go, Scheme::ObjC, Scheme::KotlinNative, Scheme::Jni] {
        assert_eq!(
            Budget::new().effective(scheme).nodes,
            Some(Limit::Unbounded),
            "{scheme}"
        );
        assert_eq!(
            Budget::new().with_nodes(1).effective(scheme).nodes,
            Some(Limit::Unbounded),
            "{scheme}"
        );
    }
}

#[test]
fn flat_grammars_have_no_depth_or_node_dimension() {
    for scheme in [Scheme::Ada, Scheme::Fortran, Scheme::Delphi, Scheme::OCaml] {
        let effective = Budget::new()
            .with_parse_depth(1)
            .with_nodes(1)
            .effective(scheme);
        assert_eq!(effective.parse_depth, None, "{scheme}");
        assert_eq!(effective.nodes, None, "{scheme}");
    }
}

#[test]
fn cpp_work_default_is_the_derived_ceiling() {
    assert_eq!(CPP_DEFAULT_WORK, 2_101_248);
    for scheme in [
        Scheme::CppItanium,
        Scheme::CppMsvc,
        Scheme::CppGnuV2,
        Scheme::CppArm,
        Scheme::CppEdg,
        Scheme::CppHp,
    ] {
        assert_eq!(
            scheme.default_overrides().work,
            Some(CPP_DEFAULT_WORK),
            "{scheme}"
        );
    }
}

#[test]
fn public_default_budget_is_the_resolved_empty_budget() {
    for &scheme in Scheme::ALL {
        assert_eq!(
            scheme.default_budget(),
            Budget::new().effective(scheme),
            "{scheme}"
        );
        assert_eq!(
            crate::Demangler::new().effective_budget(scheme),
            scheme.default_budget(),
            "{scheme}"
        );
    }
}

/// The table is the only place that holds these numbers, so changing one is a
/// decision that shows here too.
#[test]
fn the_defaults_are_pinned() {
    use Scheme::{
        Ada, CppArm, CppEdg, CppGnuV2, CppHp, CppItanium, CppMsvc, D, Delphi, Fortran, Go, Jni,
        KotlinNative, OCaml, ObjC, RustLegacy, RustV0, SwiftLegacy, SwiftStable,
    };
    let rows: [(&[Scheme], _, _, _); 9] = [
        (
            &[CppItanium, CppMsvc],
            Some(256),
            2_101_248,
            Some(16 * 1024),
        ),
        (
            &[CppGnuV2, CppArm, CppEdg, CppHp],
            Some(64),
            2_101_248,
            Some(4 * 1024),
        ),
        (&[RustLegacy], None, 200_000, Some(64 * 1024)),
        (&[RustV0], Some(500), 200_000, Some(64 * 1024)),
        (
            &[SwiftStable, SwiftLegacy],
            Some(96),
            200_000,
            Some(512 * 1024),
        ),
        (&[D], Some(64), 1024 * 1024, Some(256 * 1024)),
        (&[Go, KotlinNative, Jni], Some(32), 512 * 1024, None),
        (&[ObjC], Some(1), 512 * 1024, None),
        (&[Ada, Fortran, Delphi, OCaml], None, 512 * 1024, None),
    ];
    let mut seen = 0;
    for (schemes, depth, work, nodes) in rows {
        for &scheme in schemes {
            let budget = scheme.default_overrides();
            assert_eq!(budget.input_bytes, Some(64 * 1024), "{scheme}");
            assert_eq!(budget.parse_depth, depth, "{scheme}");
            assert_eq!(budget.work, Some(work), "{scheme}");
            assert_eq!(budget.nodes, nodes, "{scheme}");
            seen += 1;
        }
    }
    // Plain C and unknown names have no parser.
    assert_eq!(seen + 2, Scheme::ALL.len());
}
