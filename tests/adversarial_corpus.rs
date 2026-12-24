//! Adversarial symbol-name corpora.
//!
//! These are stress inputs, not expected-output pairs. Each line must
//! terminate, must not panic, and must not emit unbounded text. Recursive
//! bombs are intentionally oversized; a backend may reject them, but it must
//! not overflow the stack, loop forever, or allocate without a bound.

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use demangler::{Demangled, Demangler, Scheme};

/// Each corpus with the schemes its lines are also forced through: detection
/// may classify a rejected line as plain C and never show it to the parser.
const CORPORA: &[(&str, &[Scheme])] = &[
    ("cpp-itanium.txt", &[Scheme::CppItanium]),
    ("cpp-msvc.txt", &[Scheme::CppMsvc]),
    (
        "cpp-legacy.txt",
        &[
            Scheme::CppGnuV2,
            Scheme::CppArm,
            Scheme::CppEdg,
            Scheme::CppHp,
        ],
    ),
    ("rust.txt", &[Scheme::RustLegacy, Scheme::RustV0]),
    ("swift.txt", &[Scheme::SwiftStable, Scheme::SwiftLegacy]),
    ("go.txt", &[Scheme::Go]),
    ("objc.txt", &[Scheme::ObjC]),
    ("kotlin-native.txt", &[Scheme::KotlinNative]),
    ("d.txt", &[Scheme::D]),
    ("jni.txt", &[Scheme::Jni]),
    ("ada.txt", &[Scheme::Ada]),
    ("fortran.txt", &[Scheme::Fortran]),
    ("delphi.txt", &[Scheme::Delphi]),
    ("ocaml.txt", &[Scheme::OCaml]),
    ("coff.txt", &[Scheme::C]),
    ("c-plain.txt", &[Scheme::C]),
];

/// A generous ceiling above every backend's declared print budget.
const MAX_ADVERSARIAL_OUTPUT: usize = 8 * 1024 * 1024;

/// Require that `symbol` terminates, does not panic and stays bounded, both
/// detected and forced through each of `schemes`.
fn check(name: &str, symbol: &[u8], schemes: &[Scheme]) {
    check_one(name, symbol, None);
    for scheme in schemes {
        check_one(name, symbol, Some(*scheme));
    }
}

/// Length of every name `Demangled::symbol` gives for `demangled`.
#[cfg(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "cpp-gnu-v2",
    feature = "rust",
    feature = "swift",
    feature = "d",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
))]
fn view(demangled: &Demangled<'_>) -> usize {
    demangled.symbol().map_or(0, |symbol| {
        let scope: usize = symbol.scope().map(|name| name.to_string().len()).sum();
        scope + symbol.name().map_or(0, |name| name.to_string().len())
    })
}

/// No enabled backend has a view.
#[cfg(not(any(
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "cpp-gnu-v2",
    feature = "rust",
    feature = "swift",
    feature = "d",
    feature = "go",
    feature = "objc",
    feature = "kotlin-native",
    feature = "jni",
    feature = "ada",
    feature = "fortran",
    feature = "delphi",
    feature = "ocaml"
)))]
const fn view(_: &Demangled<'_>) -> usize {
    0
}

/// [`check`] for detection (`None`) or one forced scheme.
fn check_one(name: &str, symbol: &[u8], scheme: Option<Scheme>) {
    let bytes = symbol.to_vec();
    let (tx, rx) = mpsc::channel();
    let _ = thread::spawn(move || {
        let result = catch_unwind(AssertUnwindSafe(|| {
            let demangler = Demangler::new();
            scheme
                .map_or_else(
                    || demangler.demangle_bytes(&bytes),
                    |scheme| demangler.demangle_bytes_with_scheme(scheme, &bytes),
                )
                .map_or(0, |demangled| {
                    demangled.to_string().len() + view(&demangled)
                })
        }));
        let _ = tx.send(result);
    });
    match rx.recv_timeout(Duration::from_secs(2)) {
        Ok(Ok(size)) => assert!(
            size <= MAX_ADVERSARIAL_OUTPUT,
            "{name} as {scheme:?}: rendered {size} bytes"
        ),
        Ok(Err(_)) => panic!("{name} as {scheme:?}: parser or printer panicked"),
        Err(error) => panic!("{name} as {scheme:?}: did not terminate within 2s ({error})"),
    }
}

#[test]
fn adversarial_corpora_terminate_and_stay_bounded() {
    let base = format!("{}/refs/adversarial", env!("CARGO_MANIFEST_DIR"));
    let mut found = false;
    for (file, schemes) in CORPORA {
        let path = format!("{base}/{file}");
        let Ok(data) = std::fs::read_to_string(&path) else {
            eprintln!("skipping adversarial corpus {path}: not present");
            continue;
        };
        found = true;
        for (index, line) in data.lines().enumerate() {
            if line.is_empty() {
                continue;
            }
            let name = format!("{file}:{}", index + 1);
            check(&name, line.as_bytes(), schemes);
        }
    }
    if !found {
        // `refs/` is excluded from the published crate, and a packaged tarball
        // runs `cargo test` too, so an absent corpus is a skip, not a failure.
        eprintln!("no adversarial corpora found under {base}; skipping");
    }
}

/// Bytes a text corpus cannot hold, after every prefix that selects a parser.
#[test]
fn raw_hostile_bytes_terminate_and_stay_bounded() {
    const PREFIXES: &[&[u8]] = &[
        b"",
        b"_Z",
        b"_ZN5",
        b"_Z1fN",
        b"?",
        b"?f@@YAX",
        b"??_C@_0",
        b"foo__F",
        b"_R",
        b"_RNvC5",
        b"_RCu9",
        b"$s",
        b"$s5",
        b"_Tt",
        b"_D",
        b"_D5",
        b"Java_",
        b"-[",
        b"_OBJC_CLASS_$_",
        b"kfun:",
        b"caml",
        b"ada__",
        b"__m_MOD_",
        b"pkg.F[",
        b"__imp_",
    ];
    const PAYLOADS: &[&[u8]] = &[
        b"\x00",
        b"\x01\x1f",
        b"\xff",
        b"\x80\xbf",
        // Truncated, overlong and surrogate UTF-8 sequences.
        b"\xe2\x82",
        b"\xc0\xaf",
        b"\xed\xa0\x80",
        b"\xf4\x90\x80\x80",
        b"@\xff.llvm.",
        b"\n\r\t \x7f",
    ];
    for &(file, schemes) in CORPORA {
        for prefix in PREFIXES {
            for payload in PAYLOADS {
                for count in [1, 9, 400] {
                    let symbol = [*prefix, &payload.repeat(count)].concat();
                    let name = format!(
                        "{file} {}x{count}",
                        symbol[..prefix.len() + payload.len()].escape_ascii()
                    );
                    check(&name, &symbol, schemes);
                }
            }
        }
    }
}
