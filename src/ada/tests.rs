use crate::budget::DEFAULT_INPUT;
use alloc::string::ToString;

use super::*;

#[test]
fn parse_errors_carry_the_offset() {
    let error =
        parse_bytes_with_budget(b"foo__b!r", crate::Scheme::Ada.default_budget()).unwrap_err();
    assert_eq!(error.kind(), crate::ParseErrorKind::Invalid);
    assert_eq!(error.offset(), Some(6));
    assert_eq!(error.to_string(), "invalid mangling at byte 6");
}

#[test]
fn parses_qualified_names() {
    for (symbol, expected) in [
        (
            "ada__exceptions__triggered_by_abort",
            "ada.exceptions.triggered_by_abort",
        ),
        ("pkg__child__nested", "pkg.child.nested"),
        ("ada__foo_bar", "ada.foo_bar"),
        ("pkg__x1_y2", "pkg.x1_y2"),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            expected,
            "{symbol}"
        );
    }
}

#[test]
fn strips_protected_suffixes() {
    for (symbol, expected) in [
        ("pkg__prot__setN", "pkg.prot.set"),
        ("pkg__prot__setP", "pkg.prot.set"),
        ("pkg__prot__getN", "pkg.prot.get"),
        ("pkg__prot__getP", "pkg.prot.get"),
        ("pkg__enumN", "pkg.enum"),
        ("pkg__set2N", "pkg.set2"),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            expected,
            "{symbol}"
        );
    }
}

#[test]
fn strips_entry_suffixes() {
    for (symbol, expected) in [
        ("pkg__prot__wait_B4s", "pkg.prot.wait"),
        ("pkg__prot__wait_E3s", "pkg.prot.wait"),
        ("pkg__prot__fam_B9s", "pkg.prot.fam"),
        ("pkg__prot__fam_E8s", "pkg.prot.fam"),
        ("pkg__prot__wait_Bs", "pkg.prot.wait"),
        ("pkg__prot__wait_B04s", "pkg.prot.wait"),
        ("ada__prot__wait_B4s", "ada.prot.wait"),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            expected,
            "{symbol}"
        );
    }
}

#[test]
fn strips_task_body_suffix() {
    for (symbol, expected) in [
        ("pkg__workerTKB", "pkg.worker"),
        ("ada_probe__singletonTKB", "ada_probe.singleton"),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            expected,
            "{symbol}"
        );
    }
}

#[test]
fn prints_elaboration_suffixes() {
    for (symbol, expected) in [
        ("pkg___elabb", "pkg'Elab_Body"),
        ("pkg___elabs", "pkg'Elab_Spec"),
        ("pkg__child___elabb", "pkg.child'Elab_Body"),
        ("ada__foo___elabs", "ada.foo'Elab_Spec"),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            expected,
            "{symbol}"
        );
    }
}

#[test]
fn strips_platform_underscores() {
    for symbol in ["_ada__foo", "__ada__foo"] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .unwrap()
                .to_string(),
            "ada.foo",
            "{symbol}"
        );
    }
}

#[test]
fn strips_linker_decorations() {
    assert_eq!(
        parse_bytes_with_budget(b"ada__foo.llvm.1234", crate::Scheme::Ada.default_budget())
            .unwrap()
            .to_string(),
        "ada.foo"
    );
    assert_eq!(
        parse_bytes_with_budget(b"ada__foo@@GNAT_1", crate::Scheme::Ada.default_budget())
            .unwrap()
            .to_string(),
        "ada.foo"
    );
}

#[test]
fn reads_the_encodings_gnat_documents() {
    for (symbol, expected) in [
        ("_ada_main", "main"),
        ("_ada_foo__bar", "foo.bar"),
        ("pkg__over__2", "pkg.over"),
        ("pkg__over__2_1", "pkg.over"),
        ("pkg__bodyXb", "pkg.body"),
        ("pkg__over__2Xnb", "pkg.over"),
        ("pkg__nested__inner.2", "pkg.nested.inner"),
        ("pkg__Oeq", "pkg.\"=\""),
        ("pkg__Oconcat__3", "pkg.\"&\""),
        ("pkg__Oxor.cold", "pkg.\"xor\" (.cold)"),
        ("pkg__Oeq__is_equal__2.19", "pkg.\"=\".is_equal"),
        ("pkg___assign__2", "pkg.\":=\""),
        ("pkg___size__4", "pkg'Size"),
        ("pkg___alignment", "pkg'Alignment"),
        ("pkg___elabb__2", "pkg'Elab_Body"),
        ("pkg__workerTK__step", "pkg.worker.step"),
        ("pkg__tDA", "pkg.t.Adjust"),
        ("pkg__tDF__2Xn", "pkg.t.Finalize"),
        ("pkg__tSR__2", "pkg.t'Read"),
        ("pkg__recIP", "pkg.rec'Init_Proc"),
        ("pkg__recEQ.part.0", "pkg.rec'Composite_Equality (.part.0)"),
        ("pkg__child_E", "pkg.child'Elaborated"),
        ("pkg___master", "pkg._master"),
        (
            "pkg__run___finalizer__2.11.cold",
            "pkg.run._finalizer (.11.cold)",
        ),
    ] {
        assert_eq!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .map(|ast| ast.to_string())
                .as_deref(),
            Ok(expected),
            "{symbol}"
        );
    }
}

#[test]
fn rejects_unsupported_suffixes() {
    for symbol in [
        "pkg__workerTB",
        "pkg__workerVIP",
        "pkg__workerZ",
        "pkg__workerTKE",
        "pkg__workerTKVIP",
        "pkg__workerTKZ",
        "pkg__workerT1",
        "pkg__protVIP",
        "pkg__protA",
        "pkg__prot__wait_B4",
        "pkg__prot__wait_Bx4s",
        "pkg__prot__wait_B4S",
        "pkg__prot__wait_B4s__2",
        "pkg__prot__waitN_B4s",
        "pkg__prot__wait_B4s.2",
        "pkg__objP2sIP",
        "pkg__enumS",
        "pkg__setN__2",
        "pkg__workerTKB__2",
        "pkg__recE12s",
        "pkg__Oeqx",
        "pkg___unknown",
        "pkg__foo.cold2",
        "pkg__foo.",
        "pkg__foo__2_",
        "pkg__foo__2__bar",
        "pkg__setNP",
        "pkg__setN___elabb",
        "pkg__workerTKB___elabb",
        "DW.ref.__gnat_personality_v0",
    ] {
        assert!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .is_err(),
            "{symbol} should be rejected"
        );
    }
}

#[test]
fn rejects_malformed_names() {
    for symbol in [
        "",
        "ada__",
        "ada__Foo",
        "ada__9foo",
        "ada__foo_",
        "ada__foo__",
        "ada__foo___elabx",
        "ada__foo-bar",
        "ada__foo bar",
    ] {
        assert!(
            parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
                .is_err(),
            "{symbol:?} should be rejected"
        );
    }
}

#[test]
fn budgets_are_enforced() {
    let long = "a".repeat(DEFAULT_INPUT + 1);
    assert!(
        matches!(parse_bytes_with_budget(long.as_bytes(), crate::Scheme::Ada.default_budget()), Err(e) if e.budget_kind().is_some())
    );

    // The segment list is bounded by the input budget alone.
    let many = alloc::format!("a{}", "__a".repeat(4096));
    assert_eq!(
        parse_bytes_with_budget(many.as_bytes(), crate::Scheme::Ada.default_budget())
            .expect("many segments parse")
            .to_string()
            .len(),
        8193
    );
}

#[test]
fn detection_is_precision_only() {
    for symbol in [
        "ada__foo",
        "ada__exceptions__triggered_by_abort",
        "system__foo",
        "gnat__foo",
        "_ada__foo",
        "__ada__foo",
        "ada__",
        "ada__workerTB",
        "ada__foo__2",
        "system__workerTB",
    ] {
        assert!(is_ada(symbol.as_bytes()), "{symbol} should be Ada");
    }
    for symbol in ["foo__bar", "pkg__hello", "a__b__c", "_ada_main"] {
        assert!(!is_ada(symbol.as_bytes()), "{symbol} should not be Ada");
    }
}

#[test]
fn the_tree_can_be_inspected() {
    // The last has more identifiers than are stored inline.
    for (symbol, data, names) in [
        ("pkg", NodeData::None, &["pkg"][..]),
        (
            "pkg__prot__wait_B4s",
            NodeData::Suffix(Suffix::EntryBarrier),
            &["pkg", "prot", "wait"],
        ),
        (
            "a__b__c__d__e_1__f___elabb",
            NodeData::Suffix(Suffix::ElabBody),
            &["a", "b", "c", "d", "e_1", "f"],
        ),
    ] {
        let ast = parse_bytes_with_budget(symbol.as_bytes(), crate::Scheme::Ada.default_budget())
            .unwrap();
        let root = ast.root();
        assert_eq!(
            (root.kind(), root.data(), root.text()),
            (Kind::Name, data, None)
        );
        assert!(
            root.children()
                .iter()
                .all(|part| part.kind() == Kind::Identifier)
        );
        let found = root.children().iter().map(|part| part.text().unwrap());
        assert!(
            found.eq(names.iter().map(|name| name.as_bytes())),
            "{symbol}"
        );
    }
}
