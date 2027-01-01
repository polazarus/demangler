//! Names built from the grammar of each scheme, and what must hold for each.
//!
//! A `Symbol` of a grammar module is a tree of productions that `arbitrary`
//! fills from the bytes of the fuzzer. Writing the tree gives a name that is
//! nearly always well formed, with back references to places that exist, so the
//! fuzzer explores the printers and not only the first error of the parsers.

pub mod d;
pub mod itanium;
pub mod kotlin;
pub mod legacy_cpp;
pub mod legacy_swift;
pub mod msvc;
pub mod rust_v0;
pub mod small;
pub mod swift;

#[cfg(test)]
mod tests;

use demangler::{Budget, Demangler, Scheme};
use std::fmt::Display;

/// One of `choices`.
fn pick<'a>(choices: &[&'a str], choice: u8) -> &'a str {
    choices[usize::from(choice) % choices.len()]
}

/// The text of `symbol`, after the checks that hold for every name.
///
/// `slack` is how many bytes can print outside of the expansion budget.
///
/// # Panics
///
/// When a check fails: the fuzzer reports the input.
fn check(scheme: Scheme, symbol: &[u8], slack: usize) -> Option<String> {
    thread_local! {
        /// Reused by every run, like in a program that reads a symbol table.
        static REUSED: Demangler = const { Demangler::new() };
    }
    let name = symbol.escape_ascii();
    let fresh = Demangler::new();
    let result = fresh.demangle_with_scheme_bytes(scheme, symbol);
    let text = result.as_ref().ok().map(ToString::to_string);
    let again = REUSED.with(|reused| {
        let result = reused.demangle_with_scheme_bytes(scheme, symbol);
        result.ok().map(|demangled| demangled.to_string())
    });
    assert_eq!(text, again, "a reused `Demangler` differs: {name}");

    let demangled = result.ok()?;
    let text = text?;
    assert_eq!(demangled.scheme(), scheme, "{name}");
    let mut joined = String::new();
    demangled
        .write_parts(&mut |_, part| {
            joined.push_str(part);
            Ok(())
        })
        .expect("a `String` takes every part");
    assert_eq!(text, joined, "the parts are not the text: {name}");
    let _ = demangled.symbol().map(|symbol| format!("{symbol:?}"));
    let _ = demangled.without_parameters().without_hash().to_string();

    // The printers have no cap: the parser must refuse what would print more
    // than `expansion_bytes`, where there is a budget for it.
    let length = symbol.len();
    let Some(short) = text.len().checked_sub(1 + slack) else {
        return Some(text);
    };
    if scheme.default_budget().expansion_bytes.is_none() {
        // Each node prints once.
        assert!(text.len() <= 32 * length, "{} bytes: {name}", text.len());
        return Some(text);
    }
    let short = if scheme == Scheme::D {
        // The budget of D counts the bytes that are read again.
        match (text.len() / 32).checked_sub(1 + length) {
            Some(short) => short,
            None => return Some(text),
        }
    } else {
        short
    };
    let limited = Demangler::with_budget(Budget::new().with_expansion_bytes(short));
    assert!(
        limited.demangle_with_scheme_bytes(scheme, symbol).is_err(),
        "{} bytes printed with a limit of {short}: {name}",
        text.len(),
    );
    Some(text)
}

/// Check a Rust v0 name, also against `rustc-demangle`.
pub fn check_rust_v0(symbol: &rust_v0::Symbol) -> Option<String> {
    let symbol = symbol.to_string();
    let ours = check(Scheme::RustV0, symbol.as_bytes(), 0);
    if let Some(reason) = differs_from_rustc(&symbol, ours.as_deref()) {
        panic!("{reason}: {symbol}");
    }
    ours
}

/// How `ours` differs from the text of `rustc-demangle`, but for what is
/// known: its limits, and errors that it prints or does not look for.
pub fn differs_from_rustc(symbol: &str, ours: Option<&str>) -> Option<String> {
    let oracle = rustc_demangle::try_demangle(symbol).ok().map(|demangled| {
        // The spelling of its later versions, which this crate follows.
        let text = demangled
            .to_string()
            .replace("#[splat] ", "#[rustc_splat] ");
        // Control characters are escaped here, and printed there.
        let mut escaped = String::new();
        for character in text.chars() {
            if character.is_control() {
                let mut utf8 = [0; 4];
                for byte in character.encode_utf8(&mut utf8).bytes() {
                    escaped.push_str(&format!("\\x{byte:02x}"));
                }
            } else {
                escaped.push(character);
            }
        }
        escaped
    });
    match (ours, oracle.as_deref()) {
        (_, Some(text)) if text.contains(" limit reached}") => None,
        // It follows a back reference only to print it: a wrong one is part of
        // the text, or not seen in an `impl` path.
        (None, Some(_)) if symbol.contains('B') => None,
        (ours, oracle) if ours == oracle => None,
        (ours, oracle) => Some(format!("{ours:?} is {oracle:?} in `rustc-demangle`")),
    }
}

/// Check a name of `scheme`, also when it has to be detected.
fn check_as(scheme: Scheme, symbol: &impl Display) -> Option<String> {
    let symbol = symbol.to_string();
    let forced = check(scheme, symbol.as_bytes(), 0);
    if let Ok(detected) = Demangler::new().demangle(&symbol)
        && detected.scheme() == scheme
    {
        assert_eq!(forced, Some(detected.to_string()), "detected: {symbol}");
    }
    forced
}

/// Check a Swift name.
pub fn check_swift(symbol: &swift::Symbol) -> Option<String> {
    check_as(Scheme::SwiftStable, symbol)
}

/// Check a Swift name from before the stable ABI.
pub fn check_legacy_swift(symbol: &legacy_swift::Symbol) -> Option<String> {
    check_as(Scheme::SwiftLegacy, symbol)
}

/// Check an Itanium C++ name.
pub fn check_itanium(symbol: &itanium::Symbol) -> Option<String> {
    check_as(Scheme::CppItanium, symbol)
}

/// Check a Microsoft C++ name.
pub fn check_msvc(symbol: &msvc::Symbol) -> Option<String> {
    check_as(Scheme::CppMsvc, symbol)
}

/// Check a name of one of the older C++ dialects: only one may take it.
pub fn check_legacy_cpp(symbol: &legacy_cpp::Symbol) -> Option<String> {
    let mut texts = [
        Scheme::CppGnuV2,
        Scheme::CppArm,
        Scheme::CppEdg,
        Scheme::CppHp,
    ]
    .into_iter()
    .filter_map(|scheme| check_as(scheme, symbol));
    let text = texts.next();
    assert_eq!(texts.next(), None, "of two dialects: {symbol}");
    text
}

/// Check a D name.
pub fn check_d(symbol: &d::Symbol) -> Option<String> {
    check_as(Scheme::D, symbol)
}

/// Check a Kotlin/Native name.
pub fn check_kotlin(symbol: &kotlin::Symbol) -> Option<String> {
    check_as(Scheme::KotlinNative, symbol)
}

/// Check a name of the languages with no nested grammar. Older Rust names are
/// also compared with `rustc-demangle`.
pub fn check_small(symbol: &small::Symbol) -> Option<String> {
    let ours = check_as(symbol.scheme(), symbol);
    if symbol.scheme() == Scheme::RustLegacy {
        let symbol = symbol.to_string();
        if let Some(reason) = differs_from_rustc(&symbol, ours.as_deref()) {
            panic!("{reason}: {symbol}");
        }
    }
    ours
}

/// Check any bytes: with detection, then as the scheme it finds.
pub fn check_bytes(symbol: &[u8]) {
    let demangler = Demangler::new();
    if let Ok(demangled) = demangler.demangle_bytes(symbol) {
        let _ = demangled.to_string();
        if !matches!(demangled.scheme(), Scheme::C | Scheme::Unknown) {
            // Suffixes, escapes and the names of linear schemes print in
            // proportion to the input.
            let _ = check(demangled.scheme(), symbol, 16 * symbol.len());
        }
    }
}
