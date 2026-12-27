//! The tables and functions that Microsoft's compiler makes for exceptions.

#![cfg(feature = "cpp-msvc")]

use demangler::cpp::Kind;
use demangler::{Budget, BudgetKind, Demangler, Scheme, SymbolKind};

const TABLES: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/refs/cpp/msvc/exception-tables.tsv"
);

fn render(symbol: &str) -> String {
    let demangled = Demangler::new()
        .demangle(symbol)
        .unwrap_or_else(|error| panic!("{symbol}: {error}"));
    assert_eq!(demangled.scheme(), Scheme::CppMsvc, "{symbol}");
    demangled.to_string()
}

#[test]
fn names_of_packages_are_printed() {
    let Ok(text) = std::fs::read_to_string(TABLES) else {
        eprintln!("skipping: {TABLES} not found");
        return;
    };
    let mut rows = 0;
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split('\t');
        let (Some(symbol), Some(expected)) = (fields.next(), fields.next()) else {
            panic!("malformed row: {line}");
        };
        assert_eq!(render(symbol), expected, "{symbol}");
        rows += 1;
    }
    assert_eq!(rows, 533);
}

#[test]
fn every_prefix_says_what_the_name_is() {
    for (symbol, expected) in [
        ("$unwind$?f@@YAXXZ", "unwind info for void __cdecl f(void)"),
        (
            "$unwind$2$?f@@YAXXZ",
            "unwind info 2 for void __cdecl f(void)",
        ),
        (
            "$pdata$?f@@YAXXZ",
            "function table entry for void __cdecl f(void)",
        ),
        (
            "$chain$0$?f@@YAXXZ",
            "chained unwind info 0 for void __cdecl f(void)",
        ),
        (
            "$cppxdata$?f@@YAXXZ",
            "exception data for void __cdecl f(void)",
        ),
        (
            "$ip2state$?f@@YAXXZ",
            "IP-to-state map for void __cdecl f(void)",
        ),
        (
            "$stateUnwindMap$?f@@YAXXZ",
            "unwind map for void __cdecl f(void)",
        ),
        (
            "$tryMap$?f@@YAXXZ",
            "try block map for void __cdecl f(void)",
        ),
        (
            "$handlerMap$1$?f@@YAXXZ",
            "handler map 1 for void __cdecl f(void)",
        ),
        (
            "__ehhandler$?f@@YAXXZ",
            "exception handler for void __cdecl f(void)",
        ),
        (
            "__ehfuncinfo$?f@@YAXXZ",
            "exception data for void __cdecl f(void)",
        ),
        (
            "__unwindtable$?f@@YAXXZ",
            "unwind map for void __cdecl f(void)",
        ),
        (
            "__tryblocktable$?f@@YAXXZ",
            "try block map for void __cdecl f(void)",
        ),
        (
            "__sehtable$?f@@YAXXZ",
            "SEH scope table for void __cdecl f(void)",
        ),
        (
            "__catchsym$?f@@YAXXZ$3",
            "handler map 3 for void __cdecl f(void)",
        ),
        (
            "__catch$?f@@YAXXZ$0",
            "catch block 0 for void __cdecl f(void)",
        ),
        (
            "__unwindfunclet$?f@@YAXXZ$12",
            "unwind funclet 12 for void __cdecl f(void)",
        ),
        ("_TI3?AUerror@@", "throw info for struct error"),
        ("__TI3?AUerror@@", "throw info for struct error"),
        ("_TIC1?AUerror@@", "const throw info for struct error"),
        ("_CTA3?AUerror@@", "catchable type array for struct error"),
        ("_CT??_R0H@84", "catchable type for int"),
        ("_CT??_R0PEAX@88", "catchable type for void *"),
        (
            "_CT??_R0?AUerror@@@8??0error@@QEAA@AEBU0@@Z24",
            "catchable type for struct error, copied by \
             public: __cdecl error::error(struct error const &)",
        ),
        (
            "$unwind$?f@@YAXXZ.cold",
            "unwind info for void __cdecl f(void) (.cold)",
        ),
    ] {
        assert_eq!(render(symbol), expected, "{symbol}");
    }
}

#[test]
fn a_table_has_the_name_of_its_function() {
    let demangler = Demangler::new();
    for (symbol, name) in [
        ("$pdata$?f@ns@@YAXXZ", "f"),
        ("__catch$?f@ns@@YAXXZ$0", "f"),
        ("_TI1?AUf@ns@@", "f"),
    ] {
        let result = demangler.demangle(symbol).unwrap();
        let info = result.symbol().unwrap();
        assert_eq!(info.kind(), SymbolKind::CompilerGenerated, "{symbol}");
        assert_eq!(info.name().unwrap().as_str(), Some(name), "{symbol}");
        assert_eq!(info.scope().next().unwrap().as_str(), Some("ns"));
    }
    let ast = demangler::cpp::parse(b"$unwind$2$?f@@YAXXZ", Budget::default()).unwrap();
    let table = ast.root().child(0).unwrap();
    assert_eq!(table.kind(), Kind::ExceptionTable);
    assert_eq!(table.text(), Some("unwind info 2"));
}

/// The compiler puts the finished name of a function in that of a funclet, so the back
/// references inside do not count the funclet. A variable does count.
#[test]
fn a_funclet_does_not_shift_back_references() {
    assert_eq!(
        render("?dtor$0@?0???0Api@protobuf@google@@AEAA@PEAVArena@12@@Z@4HA"),
        "int `private: __cdecl google::protobuf::Api::Api(class google::protobuf::Arena *)'\
         ::`1'::dtor$0"
    );
    assert_eq!(
        render("?x@?1??f@ns@@YAXVT@2@@Z@4HA"),
        "int `void __cdecl ns::f(class ns::T)'::`2'::x"
    );
    // A variable can have the start of such a name.
    assert_eq!(
        render("?dtor$x@?1??f@ns@@YAXVT@2@@Z@4HA"),
        "int `void __cdecl ns::f(class ns::T)'::`2'::dtor$x"
    );
}

#[test]
fn malformed_tables_are_not_accepted() {
    let demangler = Demangler::new();
    for symbol in [
        "$unwind$",
        "$unwind$?",
        "$unwind$0$",
        "$unwind$0?f@@YAXXZ",
        "$unwind$0$1$?f@@YAXXZ",
        "$unwind$$unwind$?f@@YAXXZ",
        "$unwind$.?AUerror@@",
        "$unwind$?f@@YAXXZ$0",
        "$unwind$?f@@YAXXZ junk",
        "$other$?f@@YAXXZ",
        "__catch$?f@@YAXXZ",
        "__catch$?f@@YAXXZ$",
        "__catch$?f@@YAXXZ$x",
        "__catch$?f@@YAXXZ$0x",
        "___catch$?f@@YAXXZ$0",
        "_TI?AUerror@@",
        "_TIX1?AUerror@@",
        "_TI1?AUerror@@x",
        "_TI1?f@@YAXXZ",
        "_CTA?AUerror@@",
        "_CT?AUerror@@",
        "_CT??_R0",
        "_CT??_R0H@8x",
        "_CT??_R0H@8?",
        "_CT??_R1H@84",
        "___TI1?AUerror@@",
    ] {
        assert!(
            demangler
                .demangle_with_scheme(Scheme::CppMsvc, symbol)
                .is_err(),
            "{symbol}"
        );
        // Whatever detection makes of it, it does not fail in another way.
        let _ = demangler.demangle(symbol).map(|result| result.to_string());
    }
}

#[test]
fn a_cut_or_long_table_is_bounded() {
    let demangler = Demangler::new();
    let whole = "_CT??_R0?AUerror@@@8??0error@@QEAA@AEBU0@@Z24";
    for symbol in [whole, "__catch$?f@@YAXXZ$0", "$unwind$2$?f@@YAXXZ"] {
        for end in 0..symbol.len() {
            let _ = demangler
                .demangle_with_scheme(Scheme::CppMsvc, &symbol[..end])
                .map(|result| result.to_string());
        }
    }
    let digits = "1".repeat(100_000);
    for symbol in [
        format!("$unwind${digits}$?f@@YAXXZ"),
        format!("__catch$?f@@YAXXZ${digits}"),
        format!("_TI{digits}?AUerror@@"),
        format!("{whole}{digits}"),
        "$unwind$".repeat(10_000),
        "?dtor$0@?0?".repeat(10_000),
        format!("$unwind${}", "?dtor$0@?0?".repeat(10_000)),
    ] {
        let _ = demangler
            .demangle_with_scheme(Scheme::CppMsvc, &symbol)
            .map(|result| result.to_string());
    }
    let error = Demangler::with_budget(Budget::new().with_nodes(2))
        .demangle("$unwind$?f@@YAXXZ")
        .unwrap_err();
    assert_eq!(error.budget_kind(), Some(BudgetKind::Nodes));
}

#[cfg(feature = "coff")]
#[test]
fn a_table_is_not_a_stdcall_function() {
    let demangled = Demangler::new().demangle("_CT??_R0H@84").unwrap();
    assert!(demangled.coff_decoration().is_none());
    assert!(demangler::coff::parse(b"_CT??_R0H@84").is_none());
}
