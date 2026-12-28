use crate::budget::{DEFAULT_INPUT, DEFAULT_WORK, HARD_DEPTH, HARD_INPUT, HARD_WORK, ParseLimits};
use alloc::format;
use alloc::string::{String, ToString};

use super::*;
use crate::budget::Limit;
use crate::{Budget, Demangler, Scheme};

/// The default nesting depth.
const MAX_DEPTH: usize = 32;

/// Parse `symbol` with `budget` resolved for [`Scheme::Go`].
fn parse_with(symbol: &[u8], budget: Budget) -> Result<Ast<'_>, crate::ParseError> {
    parse_bytes_with_budget(symbol, budget.effective(Scheme::Go))
}

/// Whether `symbol` parses with one budget dimension set to `value`.
fn parses_with(symbol: &[u8], dimension: impl Fn(usize) -> Budget, value: usize) -> bool {
    parse_with(symbol, dimension(value)).is_ok()
}

/// Assert that `need` is the exact boundary of one dimension for `symbol`.
///
/// The dimension is the only override, so a failure one unit below the
/// boundary comes from that dimension and not from another limit.
fn assert_dimension_boundary(
    symbol: &str,
    name: &str,
    ceiling: usize,
    dimension: impl Fn(usize) -> Budget,
) {
    let bytes = symbol.as_bytes();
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

#[test]
fn each_dimension_rejects_one_unit_below_what_the_symbol_needs() {
    for symbol in [
        "fmt.Println",
        "runtime.memmove.abi0",
        "type:.eq.main.Pair[string,int]",
        "pkg.F[go.shape.int]",
    ] {
        let ceiling = symbol.len() * 2 + 64;
        assert_dimension_boundary(symbol, "input", ceiling, |value| {
            Budget::new().with_input_bytes(value)
        });
    }

    // Only a construct the parser scans charges work: a balanced group, a
    // receiver, a suffix chain or an `itab` payload.
    for symbol in [
        "pkg.F[go.shape.int]",
        "runtime.(*mLockProfile).captureStack",
        "pkg.F.func1",
        "go:itab.*os.File,io.Writer",
    ] {
        let ceiling = symbol.len() * 2 + 64;
        assert_dimension_boundary(symbol, "work", ceiling, |value| {
            Budget::new().with_work(value)
        });
    }

    // A receiver or generic argument list enters the depth dimension once
    // per balanced group.
    assert_dimension_boundary("pkg.F[go.shape.int]", "depth", 8, |value| {
        Budget::new().with_parse_depth(value)
    });
}

#[test]
fn raising_the_input_budget_accepts_a_longer_symbol() {
    let mut symbol = String::from("pkg.");
    symbol.push_str(&"a".repeat(DEFAULT_INPUT));
    assert!(
        matches!(parse_with(symbol.as_bytes(), Budget::new()), Err(e) if e.budget_kind().is_some())
    );
    let raised = Budget::new().with_input_bytes(2 * DEFAULT_INPUT);
    let ast = parse_with(symbol.as_bytes(), raised).expect("raised input budget");
    assert_eq!(ast.to_string().len(), symbol.len());
}

#[test]
fn raising_the_depth_budget_accepts_a_deeper_group() {
    let mut symbol = String::from("pkg.F");
    symbol.push_str(&"[".repeat(MAX_DEPTH + 8));
    symbol.push_str(&"]".repeat(MAX_DEPTH + 8));
    assert!(
        matches!(parse_with(symbol.as_bytes(), Budget::new()), Err(e) if e.budget_kind() == Some(crate::BudgetKind::ParseDepth))
    );
    let raised = Budget::new().with_parse_depth(MAX_DEPTH + 8);
    assert!(parse_with(symbol.as_bytes(), raised).is_ok());
}

/// The input and work dimensions are independent: raising the input alone
/// keeps the default work allowance, so a scan that exceeds it still fails.
#[test]
fn raising_the_input_budget_does_not_raise_the_work_budget() {
    // A balanced group is scanned byte by byte, so this name needs more
    // work than the default allowance while staying under the raised input
    // cap.
    let symbol = format!("pkg.F[{}]", "a".repeat(600_000));
    assert!(symbol.len() > DEFAULT_WORK);
    let work = 2 * symbol.len();

    let input_only = Budget::new().with_input_bytes(HARD_INPUT);
    assert!(
        matches!(parse_with(symbol.as_bytes(), input_only), Err(e) if e.budget_kind().is_some())
    );

    assert!(parse_with(symbol.as_bytes(), input_only.with_work(work)).is_ok());
}

#[test]
fn clamping_keeps_the_hard_ceilings() {
    let budget = Budget::new()
        .with_input_bytes(usize::MAX)
        .with_parse_depth(usize::MAX)
        .with_work(usize::MAX);
    let limits = ParseLimits::new(budget.effective(Scheme::Go), Scheme::Go);
    assert_eq!(limits.input, HARD_INPUT);
    assert_eq!(limits.depth, HARD_DEPTH);
    assert_eq!(limits.work, HARD_WORK);
    assert_eq!(
        budget.effective(Scheme::Go).input_bytes,
        Some(Limit::Bounded(HARD_INPUT))
    );
    assert_eq!(
        budget.effective(Scheme::Go).parse_depth,
        Some(Limit::Bounded(HARD_DEPTH))
    );

    // A name past the hard input cap stays rejected even when the caller
    // asks for more.
    let mut too_long = String::from("pkg.");
    too_long.push_str(&"a".repeat(HARD_INPUT));
    assert!(matches!(parse_with(too_long.as_bytes(), budget), Err(e) if e.budget_kind().is_some()));
}

#[test]
fn a_zero_budget_rejects_through_every_entry_point() {
    // A balanced group charges work and enters depth, so every dimension
    // rejects this symbol.
    let symbol = "pkg.F[go.shape.int]";
    assert!(Demangler::new().demangle(symbol).is_ok());
    for budget in [
        Budget::new().with_input_bytes(0),
        Budget::new().with_work(0),
    ] {
        let demangler = Demangler::with_budget(budget);
        assert!(demangler.demangle(symbol).is_err(), "{budget:?}");
        assert!(
            demangler.demangle_with_scheme(Scheme::Go, symbol).is_err(),
            "{budget:?}"
        );
        assert!(
            demangler
                .selection()
                .allow(Scheme::Go)
                .demangle(symbol)
                .is_err(),
            "{budget:?}"
        );
    }

    // The depth dimension only rejects a name that enters a group.
    let demangler = Demangler::with_budget(Budget::new().with_parse_depth(0));
    assert!(demangler.demangle(symbol).is_err());
    assert!(demangler.demangle("fmt.Println").is_ok());
}

/// Printing is not a budget: the printer walks each node once and has no
/// writer cap, so the output is linear in the parsed name.
///
/// A byte that is not valid UTF-8 prints as `\xNN`, the widest expansion
/// the printer has, so four times the input bounds the text for any name
/// the parser accepts, including one accepted under a raised input budget.
#[test]
fn printing_stays_within_four_times_the_input() {
    let mut symbol = b"pkg.F[".to_vec();
    symbol.resize(DEFAULT_INPUT, 0xff);
    symbol.push(b']');
    let raised = Budget::new().with_input_bytes(2 * DEFAULT_INPUT);
    let rendered = parse_with(&symbol, raised)
        .expect("the raised input budget parses")
        .to_string();
    assert!(rendered.len() <= 4 * symbol.len());
}
