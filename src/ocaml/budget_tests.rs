use crate::Limit;
use crate::budget::{DEFAULT_INPUT, DEFAULT_WORK, HARD_INPUT, HARD_WORK, ParseLimits};
use alloc::format;
use alloc::string::ToString;

use super::*;
use crate::{Budget, Demangler, Scheme};

/// Parse `symbol` with `budget` resolved for [`Scheme::OCaml`].
fn parse_with(symbol: &[u8], budget: Budget) -> Result<Ast<'_>, crate::ParseError> {
    parse_bytes_with_budget(symbol, budget.effective(Scheme::OCaml))
}

/// Whether `symbol` parses with one budget dimension set to `value`.
fn parses_with(symbol: &[u8], dimension: impl Fn(usize) -> Budget, value: usize) -> bool {
    parse_with(symbol, dimension(value)).is_ok()
}

/// Assert that `need` is the exact boundary of one dimension for `symbol`.
///
/// The dimension is the only override, so a failure one unit below the
/// boundary comes from that dimension and not from another limit.
fn assert_dimension_boundary(symbol: &str, name: &str, dimension: impl Fn(usize) -> Budget) {
    let bytes = symbol.as_bytes();
    let ceiling = bytes.len() + 64;
    let need = (0..=ceiling)
        .find(|value| parses_with(bytes, &dimension, *value))
        .unwrap_or_else(|| panic!("{symbol}: no {name} budget parses"));
    assert!(need > 0, "{symbol}: the {name} boundary is zero");
    assert!(
        parses_with(bytes, &dimension, need),
        "{symbol}: {name} budget {need} must accept"
    );
    assert!(
        !parses_with(bytes, &dimension, need - 1),
        "{symbol}: {name} budget {} must reject",
        need - 1
    );
}

/// A module record whose single path segment is `segment_len` bytes long.
fn module_with_segment_len(segment_len: usize) -> alloc::string::String {
    format!("caml{}", "A".repeat(segment_len))
}

#[test]
fn each_dimension_rejects_one_unit_below_what_the_symbol_needs() {
    for symbol in [
        "camlProbe.unit_proc_271",
        "camlStdlib__List.map_569",
        "caml_startup",
    ] {
        assert_dimension_boundary(symbol, "input", |value| {
            Budget::new().with_input_bytes(value)
        });
        assert_dimension_boundary(symbol, "work", |value| Budget::new().with_work(value));
    }
}

#[test]
fn raising_the_input_budget_accepts_a_longer_symbol() {
    // Four bytes past the default cap, in the module path.
    let symbol = module_with_segment_len(DEFAULT_INPUT);
    assert!(
        matches!(parse_with(symbol.as_bytes(), Budget::new()), Err(e) if e.budget_kind().is_some())
    );
    let raised = Budget::new().with_input_bytes(2 * DEFAULT_INPUT);
    let ast = parse_with(symbol.as_bytes(), raised).expect("raised input budget");
    // Printing drops the `caml` prefix.
    assert_eq!(ast.to_string().len(), symbol.len() - 4);
}

/// The input and work dimensions are independent: raising the input alone
/// keeps the default work allowance, so a scan that exceeds it still fails.
#[test]
fn raising_the_input_budget_does_not_raise_the_work_budget() {
    // The parser charges one work unit per byte, so this symbol needs more
    // work than the default allowance. It is not printed: the fixed output
    // cap only covers a name accepted at the default input cap.
    let symbol = module_with_segment_len(600_000);
    assert!(symbol.len() > DEFAULT_WORK);
    let work = symbol.len();

    let input_only = Budget::new().with_input_bytes(16 * DEFAULT_INPUT);
    assert!(
        matches!(parse_with(symbol.as_bytes(), input_only), Err(e) if e.budget_kind().is_some())
    );

    assert!(parse_with(symbol.as_bytes(), input_only.with_work(work)).is_ok());
}

#[test]
fn clamping_keeps_the_hard_ceilings() {
    let budget = Budget::new()
        .with_input_bytes(usize::MAX)
        .with_work(usize::MAX);
    let limits = ParseLimits::new(budget.effective(Scheme::OCaml), Scheme::OCaml);
    assert_eq!(limits.input, HARD_INPUT);
    assert_eq!(limits.work, HARD_WORK);
    assert_eq!(
        budget.effective(Scheme::OCaml).input_bytes,
        Some(Limit::Bounded(HARD_INPUT))
    );

    // A name past the hard input cap stays rejected even when the caller
    // asks for more.
    let too_long = module_with_segment_len(HARD_INPUT);
    assert!(matches!(parse_with(too_long.as_bytes(), budget), Err(e) if e.budget_kind().is_some()));
}

#[test]
fn a_zero_budget_rejects_through_every_entry_point() {
    let symbol = "camlProbe.unit_proc_271";
    assert!(Demangler::new().demangle(symbol).is_ok());
    for budget in [
        Budget::new().with_input_bytes(0),
        Budget::new().with_work(0),
    ] {
        let demangler = Demangler::with_budget(budget);
        // Detection retains the parsed tree, so this also covers the
        // re-parse a configured budget triggers.
        assert!(demangler.demangle(symbol).is_err(), "{budget:?}");
        assert!(
            demangler
                .demangle_with_scheme(Scheme::OCaml, symbol)
                .is_err(),
            "{budget:?}"
        );
        assert!(
            demangler
                .selection()
                .allow(Scheme::OCaml)
                .demangle(symbol)
                .is_err(),
            "{budget:?}"
        );
    }
}

/// Printing is not a budget: the output is linear in the input.
///
/// Printing drops the `caml` prefix, the stamp and a host-compiler fragment
/// and decodes `$XX` escapes, so the text is never longer than the input.
/// The corpus gate exercises the same bound over every symbol.
#[test]
fn the_output_is_linear_in_the_input() {
    let symbol = module_with_segment_len(DEFAULT_INPUT - 4);
    assert_eq!(symbol.len(), DEFAULT_INPUT);
    let rendered = parse_bytes_with_budget(symbol.as_bytes(), Scheme::OCaml.default_budget())
        .expect("the default input cap parses")
        .to_string();
    assert!(rendered.len() < symbol.len());
}
