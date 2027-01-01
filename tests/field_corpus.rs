//! Names of real packages, from `refs/field/names.tsv`.
//!
//! Each row has a scheme, a name, the text that we give, the tool that gives the same
//! text (`-` for none) and the package. `refs/field.md` tells how they were chosen.
//! The test skips when `refs/` is absent.

#![cfg(all(
    feature = "ada",
    feature = "cpp-gnu-v2",
    feature = "cpp-itanium",
    feature = "cpp-msvc",
    feature = "d",
    feature = "delphi",
    feature = "fortran",
    feature = "go",
    feature = "jni",
    feature = "kotlin-native",
    feature = "objc",
    feature = "ocaml",
    feature = "rust",
    feature = "swift"
))]

use demangler::Demangler;

const NAMES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/refs/field/names.tsv");

/// Names in the corpus, and those of them whose text another tool confirms. Raise them
/// when it grows; never lower them.
const ROWS: usize = 4_298;
const CONFIRMED: usize = 2_609;

/// A part of the text of the tool that we write in another way, on purpose, and the number
/// of rows with it: `c++filt` drops the `const` of a D function inside a type.
const DIVERGENCE: (&str, &str, usize) = (
    "std.bitmanip.BitArray.bitsSet().__lambda1",
    "std.bitmanip.BitArray.bitsSet() const.__lambda1",
    1,
);

#[test]
fn field_names_are_detected_and_printed() {
    let Ok(text) = std::fs::read_to_string(NAMES) else {
        eprintln!("skipping the field corpus: {NAMES} not found");
        return;
    };
    let demangler = Demangler::default();
    let mut rows = 0_usize;
    let mut confirmed = 0_usize;
    let mut divergent = 0_usize;
    let mut failures = Vec::new();
    for line in text.lines().filter(|line| !line.starts_with('#')) {
        let mut fields = line.split('\t');
        let (Some(scheme), Some(name), Some(expected), Some(oracle), Some(_source), None) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        ) else {
            panic!("malformed row: {line}");
        };
        rows += 1;
        confirmed += usize::from(oracle != "-");
        match demangler.demangle(name) {
            Ok(result) => {
                let detected = format!("{:?}", result.scheme());
                let printed = result.to_string();
                let (theirs, ours, _) = DIVERGENCE;
                if scheme == "D" && expected.contains(theirs) {
                    divergent += 1;
                }
                let expected = expected.replace(theirs, ours);
                if detected != scheme || printed != expected {
                    failures.push(format!(
                        "{name}\n  expected {scheme}: {expected}\n  got {detected}: {printed}"
                    ));
                }
            }
            Err(error) => failures.push(format!("{name}: {error}")),
        }
    }
    assert!(
        failures.is_empty(),
        "{} of {rows} names differ:\n{}",
        failures.len(),
        failures
            .iter()
            .take(10)
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join("\n")
    );
    assert_eq!((rows, confirmed), (ROWS, CONFIRMED));
    assert_eq!(divergent, DIVERGENCE.2);
}
