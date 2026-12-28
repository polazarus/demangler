use crate::budget::{DEFAULT_EXPANSION_BYTES, SWIFT_DEFAULT_EXPANSION_VISITS};
use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use std::vec::Vec;

use super::*;

#[test]
fn ast_is_inspectable() {
    let ast = parse_bytes_with_budget(
        b"$s4main3fooyySiF",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .unwrap();
    assert_eq!(ast.root().kind(), Kind::TopLevel);

    let mut stack = std::vec![ast.root()];
    let mut texts = Vec::new();
    while let Some(node) = stack.pop() {
        assert_eq!(node.child_count(), node.children().len());
        if let Some(text) = node.text() {
            texts.push(text.to_owned());
        }
        stack.extend(node.children());
        assert_eq!(node.is_leaf(), node.child_count() == 0);
    }

    assert!(texts.iter().any(|text| text == "main"));
    assert!(texts.iter().any(|text| text == "foo"));
}

#[test]
fn envelope_bounds_rendered_bytes() {
    // `IndexSubset` text is the one kind whose printer writes more than its
    // own text: each `S` byte becomes an index. A maximal subset keeps the
    // byte estimate an upper bound.
    let base = "$s13TangentVector16_Differentiation14DifferentiablePQzAaDQy_SdAFIegnnnr_TJSd";
    let long_subset = format!("{base}{}pSrSUSP", "S".repeat(64));
    for symbol in [
        "$s4main3fooyySiF",
        "_TtSi",
        "_TtGSqGSaC5sugar7MyClass__",
        long_subset.as_str(),
    ] {
        let ast = parse_bytes_with_budget(
            symbol.as_bytes(),
            crate::Scheme::SwiftStable.default_budget(),
        )
        .unwrap();
        let mut out = String::new();
        ast.print(&mut out).unwrap();
        assert!(
            out.len() <= ast.envelope.bytes,
            "{symbol}: {} bytes rendered, envelope {}",
            out.len(),
            ast.envelope.bytes
        );
    }
}

#[test]
fn corpus_print_envelope_holds() {
    let base = env!("CARGO_MANIFEST_DIR");
    if !std::path::Path::new(base).join("refs/swift").is_dir() {
        std::eprintln!("refs/swift is absent; skipping the Swift envelope corpus check");
        return;
    }
    let mut compared = 0_usize;
    for file in [
        "refs/swift/manglings.txt",
        "refs/swift/toolchain-6.4.2-manglings.txt",
    ] {
        let Ok(data) = std::fs::read_to_string(format!("{base}/{file}")) else {
            continue;
        };
        for line in data.lines() {
            let symbol = line.split(" ---> ").next().unwrap_or_default();
            if symbol.is_empty() || symbol.starts_with('#') {
                continue;
            }
            let Ok(ast) = parse_bytes_with_budget(
                symbol.as_bytes(),
                crate::Scheme::SwiftStable.default_budget(),
            ) else {
                continue;
            };
            let mut out = String::new();
            let (visits, depth, bytes) = match printer::stats(&ast, &mut out) {
                Ok(stats) => stats,
                Err(error) => panic!("{symbol}: print failed after the gates: {error:?}"),
            };
            let envelope = ast.envelope;
            assert!(
                visits <= envelope.visits,
                "{symbol}: {visits} visits > {}",
                envelope.visits
            );
            assert!(
                depth <= envelope.depth,
                "{symbol}: depth {depth} > {}",
                envelope.depth
            );
            assert!(
                bytes <= envelope.bytes,
                "{symbol}: {bytes} bytes > {}",
                envelope.bytes
            );
            // The accepted tree must also fit the default expansion gates,
            // so the corpus never relies on a raised budget.
            assert!(
                envelope.visits <= SWIFT_DEFAULT_EXPANSION_VISITS,
                "{symbol}: {} visits > the default gate",
                envelope.visits
            );
            assert!(
                envelope.bytes <= DEFAULT_EXPANSION_BYTES,
                "{symbol}: {} bytes > the default gate",
                envelope.bytes
            );
            assert!(
                envelope.depth as usize <= MAX_PRINT_DEPTH,
                "{symbol}: depth {} > the printability ceiling",
                envelope.depth
            );
            compared += 1;
        }
    }
    assert!(compared > 0, "the corpus compared no symbols");
}

#[test]
fn ast_reports_the_mangling_family() {
    assert_eq!(
        parse_bytes_with_budget(
            b"$s4main3fooyySiF",
            crate::Scheme::SwiftStable.default_budget()
        )
        .unwrap()
        .encoding(),
        Encoding::Stable
    );
    assert_eq!(
        parse_bytes_with_budget(
            b"_T03foo3barC3basyAA3zimCAE_tFTo",
            crate::Scheme::SwiftStable.default_budget()
        )
        .unwrap()
        .encoding(),
        Encoding::Stable
    );
    assert_eq!(
        parse_bytes_with_budget(b"_TtSi", crate::Scheme::SwiftStable.default_budget())
            .unwrap()
            .encoding(),
        Encoding::Legacy
    );
    assert_eq!(
        parse_bytes_with_budget(
            b"_TF3foog3barSi",
            crate::Scheme::SwiftStable.default_budget()
        )
        .unwrap()
        .encoding(),
        Encoding::Legacy
    );
}

#[test]
fn a_cloned_ast_is_a_tree_of_its_own() {
    let ast = parse_bytes_with_budget(
        b"$s4main3fooyySiF",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .unwrap();
    let cloned = ast.clone();
    assert_eq!(ast.root(), ast.root());
    assert_ne!(ast.root(), cloned.root());
    let text = format!("{ast}");
    drop(ast);
    assert_eq!(format!("{cloned}"), text);
}

#[test]
fn deep_iterative_wrappers_are_rejected_without_stack_overflow() {
    let symbol = std::format!("$sSi{}", "h".repeat(0xFFFE));
    let parsed = std::thread::Builder::new()
        .stack_size(64 * 1024)
        .spawn(move || {
            parse_bytes_with_budget(
                symbol.as_bytes(),
                crate::Scheme::SwiftStable.default_budget(),
            )
            .is_err()
        })
        .expect("spawn")
        .join()
        .expect("join");
    assert!(parsed);
}

#[test]
fn node_handles_and_payloads_are_inspectable() {
    let ast = parse_bytes_with_budget(
        b"$s4main3fooyySiFyyXEfU_TA.1",
        crate::Scheme::SwiftStable.default_budget(),
    )
    .unwrap();
    let root = ast.root();
    assert_eq!(root.kind(), Kind::TopLevel);
    assert!(matches!(root.data(), NodeData::None));
    let first = root.child(0).expect("top-level child");
    assert_eq!(Some(first), root.children().first());
    assert_eq!(first.child_count(), first.children().len());

    let mut stack = std::vec![root];
    let mut saw_global = false;
    while let Some(node) = stack.pop() {
        if let NodeData::Global { code, operand } = node.data() {
            assert_eq!(node.global_code(), Some(code));
            assert_eq!(node.global_operand(), operand);
            saw_global = true;
        }
        stack.extend(node.children());
    }
    assert!(saw_global, "expected a global wrapper");
}
