//! Private detection result shared by scheme detection and dispatch.
//!
//! Public [`Scheme::detect`](crate::Scheme::detect) keeps its current result;
//! `Demangler` can additionally reuse the parsed legacy tree instead of
//! parsing the same symbol again.

use crate::budget::Budget;
#[cfg(any(
    feature = "d",
    feature = "swift",
    feature = "delphi",
    feature = "ocaml",
    feature = "jni",
    feature = "cpp-gnu-v2",
    feature = "ada",
    feature = "fortran"
))]
use crate::budget::EffectiveBudget;
use crate::parse::split_clone_suffix;
use crate::pools::Pools;
use crate::scheme::{Scheme, is_plain_c_name, strip_decorations_bytes};

#[cfg(feature = "cpp-gnu-v2")]
use crate::scheme::scheme_for_cpp_dialect;

/// A tree parsed while detecting a scheme, when that parse is also the one the
/// backend would perform.
#[allow(
    clippy::large_enum_variant,
    reason = "one flat tree next to small variants, in some feature sets; it is moved out at once"
)]
pub enum Parsed<'a> {
    /// A legacy C++ tree; Itanium and MSVC detection is prefix-only.
    #[cfg(feature = "cpp-gnu-v2")]
    Cpp(crate::cpp::Ast<'a>),
    #[cfg(feature = "swift")]
    Swift(crate::swift::Ast<'a>),
    #[cfg(feature = "d")]
    D(crate::d::Ast<'a>),
    #[cfg(feature = "ocaml")]
    OCaml(crate::ocaml::Ast<'a>),
    #[cfg(feature = "delphi")]
    Delphi(crate::delphi::Ast<'a>),
    #[cfg(feature = "jni")]
    Jni(crate::jni::Ast<'a>),
    /// Keeps the lifetime valid in builds with neither C++ nor Swift.
    #[doc(hidden)]
    #[allow(
        dead_code,
        reason = "never constructed; only newer rustc reports it, so `expect` fails on the MSRV"
    )]
    __Phantom(core::marker::PhantomData<&'a ()>),
}

/// The result of one detection pass.
pub struct Detection<'a> {
    /// The precise scheme.
    pub(crate) scheme: Scheme,
    /// Post-COFF, pre-version/ThinLTO dispatch spelling.
    pub(crate) symbol: &'a [u8],
    /// The stripped view detection parses and the C++ fallback uses.
    pub(crate) parse_symbol: &'a [u8],
    /// A legacy C++/Swift tree parsed during detection, when available.
    pub(crate) parsed: Option<Parsed<'a>>,
    /// The outermost COFF decoration, when the input was decorated.
    #[cfg(feature = "coff")]
    pub(crate) decoration: Option<crate::coff::Decoration<'a>>,
}

/// Detect the precise scheme and retain an AST when detection already parsed it.
pub fn detect(name: &[u8]) -> Detection<'_> {
    detect_with(name, Budget::default(), &Pools::new())
}

/// Detect the precise scheme with one configured budget.
///
/// Parse-based prefilters receive the effective limits for the scheme they
/// probe; shape-only prefixes need no budget. Public `Scheme::detect` keeps
/// [`detect`], so its result and limits stay unchanged. A retained tree is in
/// memory from `pools`.
#[expect(clippy::too_many_lines, reason = "one ordered prefilter per scheme")]
pub fn detect_with<'a>(name: &'a [u8], budget: Budget, pools: &Pools) -> Detection<'a> {
    // Shape-only and prefix-only builds never consult a parse prefilter.
    #[cfg(not(any(
        feature = "d",
        feature = "swift",
        feature = "delphi",
        feature = "ocaml",
        feature = "jni",
        feature = "cpp-gnu-v2",
        feature = "ada",
        feature = "fortran"
    )))]
    let _ = budget;
    #[cfg(not(feature = "cpp-gnu-v2"))]
    let _ = pools;

    if name.is_empty() {
        return plain(Scheme::Unknown, name, name);
    }
    // COFF decorations are orthogonal and may contain `@`, so they must be
    // decoded before the GNU version-suffix stripper sees the name.
    #[cfg(feature = "coff")]
    if let Some(decoration) = crate::coff::parse(name) {
        let mut inner = detect_with(decoration.symbol(), budget, pools);
        inner.decoration = Some(decoration);
        return inner;
    }
    #[cfg(feature = "go")]
    let decorated = name;
    let parse_symbol = strip_decorations_bytes(name);
    if parse_symbol.is_empty() {
        return plain(Scheme::Unknown, name, parse_symbol);
    }

    #[cfg(feature = "rust")]
    if crate::rust::is_v0_prefix_bytes(parse_symbol) {
        return plain(Scheme::RustV0, name, parse_symbol);
    }

    #[cfg(feature = "rust")]
    if crate::rust::is_legacy_hash_bytes(parse_symbol) {
        return plain(Scheme::RustLegacy, name, parse_symbol);
    }

    #[cfg(feature = "d")]
    if crate::d::has_prefix(parse_symbol)
        && let Some(ast) = probe(
            budget.effective(Scheme::D),
            crate::d::DEFAULT_BUDGET,
            |limits| crate::d::parse_pooled(parse_symbol, limits, pools.d.get().as_ref()).ok(),
        )
    {
        return with_parsed(plain(Scheme::D, name, parse_symbol), Parsed::D(ast));
    }

    #[cfg(feature = "cpp-itanium")]
    if crate::cpp::is_alloc_token_bytes(parse_symbol) || crate::cpp::is_itanium(parse_symbol) {
        return plain(Scheme::CppItanium, name, parse_symbol);
    }

    #[cfg(all(feature = "rust", not(feature = "cpp-itanium")))]
    if is_rust_legacy_prefix_bytes(parse_symbol) {
        return plain(Scheme::RustLegacy, name, parse_symbol);
    }

    // `_$S`, which starts a Swift 4.2 name, also starts data of a unit named `S...`.
    #[cfg(feature = "delphi")]
    if crate::delphi::is_local_data(parse_symbol) {
        return plain(Scheme::Delphi, name, parse_symbol);
    }

    #[cfg(feature = "swift")]
    if let Some((scheme, parsed)) = swift_scheme_bytes(parse_symbol, budget, pools) {
        let detection = plain(scheme, name, parse_symbol);
        return match parsed {
            Some(parsed) => with_parsed(detection, parsed),
            None => detection,
        };
    }

    #[cfg(feature = "cpp-msvc")]
    if crate::cpp::is_msvc(parse_symbol) {
        return plain(Scheme::CppMsvc, name, parse_symbol);
    }

    #[cfg(feature = "objc")]
    if crate::objc::is_objc(parse_symbol) {
        return plain(Scheme::ObjC, name, parse_symbol);
    }

    #[cfg(feature = "objc")]
    if has_objc_namespace_bytes(parse_symbol) {
        return plain(Scheme::Unknown, name, parse_symbol);
    }

    #[cfg(feature = "kotlin-native")]
    if crate::kotlin_native::is_kotlin_native(parse_symbol) {
        return plain(Scheme::KotlinNative, name, parse_symbol);
    }

    #[cfg(feature = "delphi")]
    if let Some(ast) = probe(
        budget.effective(Scheme::Delphi),
        crate::delphi::DEFAULT_BUDGET,
        |limits| crate::delphi::parse_bytes_with_budget(parse_symbol, limits).ok(),
    ) {
        let mut detection = plain(Scheme::Delphi, name, parse_symbol);
        // Dispatch parses the decorated spelling; only reuse the tree when
        // detection parsed exactly those bytes.
        if name == parse_symbol {
            detection.parsed = Some(Parsed::Delphi(ast));
        }
        return detection;
    }

    #[cfg(feature = "ocaml")]
    if let Some(ast) = probe(
        budget.effective(Scheme::OCaml),
        crate::ocaml::DEFAULT_BUDGET,
        |limits| crate::ocaml::parse_bytes_with_budget(parse_symbol, limits).ok(),
    ) {
        let mut detection = plain(Scheme::OCaml, name, parse_symbol);
        if name == parse_symbol {
            detection.parsed = Some(Parsed::OCaml(ast));
        }
        return detection;
    }

    #[cfg(feature = "go")]
    if crate::go::is_go(decorated) {
        return plain(Scheme::Go, name, parse_symbol);
    }

    #[cfg(feature = "jni")]
    if let Some(ast) = probe(
        budget.effective(Scheme::Jni),
        crate::jni::DEFAULT_BUDGET,
        |limits| crate::jni::parse_bytes_with_budget(parse_symbol, limits).ok(),
    ) {
        return with_parsed(plain(Scheme::Jni, name, parse_symbol), Parsed::Jni(ast));
    }

    #[cfg(feature = "ada")]
    if probe(
        budget.effective(Scheme::Ada),
        crate::ada::DEFAULT_BUDGET,
        |limits| crate::ada::is_ada_with_budget(parse_symbol, limits).then_some(()),
    )
    .is_some()
    {
        return plain(Scheme::Ada, name, parse_symbol);
    }

    #[cfg(feature = "fortran")]
    if probe(
        budget.effective(Scheme::Fortran),
        crate::fortran::DEFAULT_BUDGET,
        |limits| crate::fortran::is_fortran_with_budget(parse_symbol, limits).then_some(()),
    )
    .is_some()
    {
        return plain(Scheme::Fortran, name, parse_symbol);
    }

    #[cfg(feature = "cpp-gnu-v2")]
    if let Some(ast) = probe(
        budget.effective(Scheme::CppGnuV2),
        Budget::default().effective(Scheme::CppGnuV2),
        |limits| {
            crate::cpp::legacy::parse_if_legacy_with(parse_symbol, limits, pools.cpp.get().as_ref())
        },
    ) {
        let scheme = scheme_for_cpp_dialect(ast.dialect());
        return with_parsed(plain(scheme, name, parse_symbol), Parsed::Cpp(ast));
    }

    // A part or a copy of a C function (`main.cold`) is as much C as the function.
    if is_plain_c_name(split_clone_suffix(parse_symbol).0) {
        return plain(Scheme::C, name, parse_symbol);
    }

    plain(Scheme::Unknown, name, parse_symbol)
}

/// Run one parse prefilter with the configured limits, then with the default
/// ones.
///
/// The second run classifies a name whose configured budget is too small, so
/// dispatch can report the exhausted budget. It is skipped when both budgets
/// are equal: the same parse would fail the same way.
#[cfg(any(
    feature = "d",
    feature = "swift",
    feature = "delphi",
    feature = "ocaml",
    feature = "jni",
    feature = "cpp-gnu-v2",
    feature = "ada",
    feature = "fortran"
))]
fn probe<T>(
    configured: EffectiveBudget,
    default: EffectiveBudget,
    parse: impl Fn(EffectiveBudget) -> Option<T>,
) -> Option<T> {
    parse(configured).or_else(|| {
        if configured == default {
            None
        } else {
            parse(default)
        }
    })
}

const fn plain<'a>(scheme: Scheme, symbol: &'a [u8], parse_symbol: &'a [u8]) -> Detection<'a> {
    Detection {
        scheme,
        symbol,
        parse_symbol,
        parsed: None,
        #[cfg(feature = "coff")]
        decoration: None,
    }
}

#[cfg(any(
    feature = "cpp-gnu-v2",
    feature = "swift",
    feature = "d",
    feature = "jni"
))]
fn with_parsed<'a>(mut detection: Detection<'a>, parsed: Parsed<'a>) -> Detection<'a> {
    detection.parsed = Some(parsed);
    detection
}

#[cfg(feature = "swift")]
fn swift_scheme_bytes<'a>(
    name: &'a [u8],
    budget: Budget,
    pools: &Pools,
) -> Option<(Scheme, Option<Parsed<'a>>)> {
    let prefix = crate::swift::prefix_len_bytes(name)?;
    // Swift never writes `?`. The exception tables of Microsoft's compiler can start
    // like its names: `$stateUnwindMap$?f@@YAXXZ`, `_TI3?AUerror@@`.
    if name.contains(&b'?') {
        return None;
    }
    if prefix == 2 && name.starts_with(b"_T") {
        if let Some(ast) = probe(
            budget.effective(Scheme::SwiftLegacy),
            crate::swift::DEFAULT_BUDGET,
            |limits| crate::swift::parse_legacy_if_with(name, limits, pools.swift.get().as_ref()),
        ) {
            return Some((Scheme::SwiftLegacy, Some(Parsed::Swift(ast))));
        }
        return crate::swift::legacy_claimed_bytes(name).then_some((Scheme::SwiftLegacy, None));
    }
    Some((Scheme::SwiftStable, None))
}

#[cfg(all(feature = "rust", not(feature = "cpp-itanium")))]
fn is_rust_legacy_prefix_bytes(name: &[u8]) -> bool {
    name.len() > 3 && (name.starts_with(b"_ZN") || name.starts_with(b"__ZN"))
}

#[cfg(feature = "objc")]
fn has_objc_namespace_bytes(name: &[u8]) -> bool {
    name.starts_with(b"_OBJC_") || name.starts_with(b"__OBJC_") || name.starts_with(b"__objc_")
}

#[cfg(test)]
mod tests;
