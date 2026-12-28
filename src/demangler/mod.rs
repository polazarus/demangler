use crate::budget::{Budget, EffectiveBudget};
use crate::error::Error;
use crate::pools::Pools;
use crate::result::Demangled;
use crate::scheme::{Language, Scheme};
use crate::selection::Selection;

/// Report a backend failure for `scheme` as the crate's error.
#[cfg(feature = "_any")]
fn parse_error(scheme: Scheme, failure: impl Into<crate::ParseError>) -> Error {
    Error::Parse {
        scheme,
        error: failure.into(),
    }
}

/// Demangles symbol names of every scheme compiled in.
///
/// It detects the scheme from the name, or takes one from the caller, and
/// parses the name with the backend for it. [`Self::demangle`] is the usual entry
/// point:
///
/// ```
/// use demangler::Demangler;
///
/// let demangler = Demangler::new();
/// assert_eq!(demangler.demangle("main").unwrap().to_string(), "main");
/// # #[cfg(feature = "cpp-itanium")]
/// assert_eq!(demangler.demangle("_Z3foov").unwrap().to_string(), "foo()");
/// ```
///
/// A demangler carries one [`Budget`], which resolves the parser limits for every
/// candidate. The default budget keeps every backend's compiled-in limits; every
/// backend enforces the resolved overrides. See [`Budget`](crate::Budget) for the per-scheme defaults and
/// hard caps.
///
/// It keeps the memory of a few dropped results for the next symbols, so use
/// one `Demangler` for many symbols. Clones share that memory. Threads may
/// share it too, without waiting for each other, but each is faster with its own
/// `Demangler::new()`.
#[derive(Debug, Default, Clone)]
pub struct Demangler {
    budget: Budget,
    pools: Pools,
}

/// Two are equal when they have the same budget.
impl PartialEq for Demangler {
    fn eq(&self, other: &Self) -> bool {
        self.budget == other.budget
    }
}

impl Eq for Demangler {}

impl Demangler {
    /// Create a new [`Demangler`] with the default [`Budget`].
    #[must_use]
    pub const fn new() -> Self {
        Self::with_budget(Budget::new())
    }

    /// Create a [`Demangler`] with an explicit [`Budget`].
    ///
    /// The budget is resolved per scheme: an override is clamped to the hard
    /// cap of the scheme being demangled, and an unset dimension keeps that
    /// scheme's default. Every backend enforces the resolved values, so a
    /// configured budget is never bypassed by the detected path: a tree that
    /// detection kept is parsed again unless the budget is the default one.
    #[must_use]
    pub const fn with_budget(budget: Budget) -> Self {
        Self {
            budget,
            pools: Pools::new(),
        }
    }

    /// The configured [`Budget`].
    #[must_use]
    pub const fn budget(&self) -> Budget {
        self.budget
    }

    /// Replace the configured [`Budget`].
    pub const fn set_budget(&mut self, budget: Budget) {
        self.budget = budget;
    }

    /// The limits this demangler resolves for `scheme`.
    ///
    /// Each override is clamped to the scheme's [`Scheme::hard_budget`]; an
    /// unset dimension keeps [`Scheme::default_budget`].
    #[must_use]
    pub fn effective_budget(&self, scheme: Scheme) -> EffectiveBudget {
        self.budget.effective(scheme)
    }

    /// Start a [`Selection`] of candidate schemes.
    ///
    /// An empty selection behaves exactly like [`Self::demangle`]; add targets
    /// with [`Selection::allow`] or [`Selection::prefer`] to restrict or order
    /// the candidates.
    #[must_use]
    pub fn selection(&self) -> Selection {
        Selection::new(self.clone())
    }

    /// Detect the scheme and demangle a UTF-8 symbol name.
    ///
    /// The returned [`Demangled`] implements [`core::fmt::Display`]. Swift
    /// retains the parsed node tree and prints it lazily; other backends
    /// borrow from `symbol` or store owned text.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when the backend cannot demangle the
    /// input.
    pub fn demangle<'a>(&self, symbol: &'a str) -> Result<Demangled<'a>, Error> {
        self.demangle_bytes(symbol.as_bytes())
    }

    /// Demangle a UTF-8 symbol name with an explicitly selected scheme.
    ///
    /// This is the text twin of [`Self::demangle`]: it bypasses
    /// [`Scheme::detect`] while still validating the selected backend:
    /// `scheme` must name a backend compiled into this build, and a name the
    /// backend rejects returns [`Error::Parse`]. The scheme is exact:
    /// a C++ dialect or a rustc/Swift encoding the parser did not produce is
    /// an [`Error::Parse`], never a fallback to another scheme.
    /// It is the integration point for names whose automatic detection is
    /// intentionally conservative: general Ada external names (`pkg__subp`),
    /// gfortran external names (`foo_`), namespaced Free Pascal units and OCaml
    /// external names.
    ///
    /// [`Scheme::C`] and [`Scheme::Unknown`] are pass-through schemes and
    /// return the input as plain text. COFF decorations recognised by
    /// `crate::coff::parse` are peeled before dispatch, exactly as in
    /// [`Self::demangle_bytes`]; target-specific forms (a bare x86 `_name`, a
    /// `name@@N` vectorcall suffix or a `.weak.` wrapper) are decoded first
    /// with `crate::coff::parse_for`, and its `Decoration::symbol` is
    /// passed here.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when the selected backend cannot demangle the
    /// input, and [`Error::NotCompiled`] when it is not compiled in.
    pub fn demangle_with_scheme<'a>(
        &self,
        scheme: Scheme,
        symbol: &'a str,
    ) -> Result<Demangled<'a>, Error> {
        self.demangle_with_scheme_bytes(scheme, symbol.as_bytes())
    }

    /// Demangle a raw symbol byte string with an explicitly selected scheme.
    ///
    /// Raw-byte twin of [`Self::demangle_with_scheme`]; see that method for
    /// the detection-bypass and error semantics. Identifier bytes that are not
    /// valid UTF-8 are retained and rendered as `\xNN`, as in
    /// [`Self::demangle_bytes`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when the selected backend cannot demangle the
    /// input, and [`Error::NotCompiled`] when it is not compiled in.
    pub fn demangle_with_scheme_bytes<'a>(
        &self,
        scheme: Scheme,
        symbol: &'a [u8],
    ) -> Result<Demangled<'a>, Error> {
        self.demangle_bytes_selected(scheme, symbol, false)
    }

    /// Demangle a UTF-8 symbol name with every scheme of one language.
    ///
    /// The group is tried in [`Language::schemes`] order, each member through
    /// the exact-scheme path.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when the language has one scheme and it
    /// rejects the symbol, and [`Error::NoMatchingScheme`] when several members
    /// were tried and all of them failed. The other errors are those of
    /// [`Selection::demangle`].
    pub fn demangle_with_language<'a>(
        &self,
        language: Language,
        symbol: &'a str,
    ) -> Result<Demangled<'a>, Error> {
        self.selection().allow(language).demangle(symbol)
    }

    /// Demangle a raw symbol byte string with every scheme of one language.
    ///
    /// Raw-byte twin of [`Self::demangle_with_language`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when the language has one scheme and it
    /// rejects the symbol, and [`Error::NoMatchingScheme`] when several members
    /// were tried and all of them failed. The other errors are those of
    /// [`Selection::demangle`].
    pub fn demangle_with_language_bytes<'a>(
        &self,
        language: Language,
        symbol: &'a [u8],
    ) -> Result<Demangled<'a>, Error> {
        self.selection().allow(language).demangle_bytes(symbol)
    }

    /// The former name of [`Self::demangle_with_scheme_bytes`].
    ///
    /// # Errors
    ///
    /// As [`Self::demangle_with_scheme_bytes`].
    #[deprecated(since = "0.6.0", note = "renamed to `demangle_with_scheme_bytes`")]
    pub fn demangle_bytes_with_scheme<'a>(
        &self,
        scheme: Scheme,
        symbol: &'a [u8],
    ) -> Result<Demangled<'a>, Error> {
        self.demangle_with_scheme_bytes(scheme, symbol)
    }

    /// The former name of [`Self::demangle_with_language_bytes`].
    ///
    /// # Errors
    ///
    /// As [`Self::demangle_with_language_bytes`].
    #[deprecated(since = "0.6.0", note = "renamed to `demangle_with_language_bytes`")]
    pub fn demangle_bytes_with_language<'a>(
        &self,
        language: Language,
        symbol: &'a [u8],
    ) -> Result<Demangled<'a>, Error> {
        self.demangle_with_language_bytes(language, symbol)
    }

    /// Peel PE/COFF decorations and dispatch to the selected backend.
    ///
    /// Both byte entry points share this path, so a decoration is decoded and
    /// reported exactly once. `allow_rust_fallback` keeps the detected path's
    /// legacy Rust fallback while a forced C++ scheme stays C++.
    fn demangle_bytes_selected<'a>(
        &self,
        scheme: Scheme,
        symbol: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        #[cfg(feature = "coff")]
        if let Some(decoration) = crate::coff::parse(symbol) {
            let inner =
                self.demangle_bytes_selected(scheme, decoration.symbol(), allow_rust_fallback)?;
            return Ok(inner.with_coff_decoration(decoration));
        }
        self.dispatch_bytes(scheme, symbol, allow_rust_fallback)
    }

    /// Demangle a symbol name read from a Mach-O symbol table.
    ///
    /// A Mach-O symbol table prefixes every external symbol with one
    /// underscore, so the C function `main` is stored as `_main`. The prefix
    /// is decoded only when no backend claims the name as written and the
    /// remainder is a plain C identifier:
    ///
    /// - `_main` is the C symbol `main`;
    /// - `__Z3foov` (Mach-O C++), `_$s...` (Mach-O Swift), `_OBJC_*` metadata
    ///   and `_RN...`/`_ZN...` Rust names keep their own scheme, because the
    ///   platform prefix is already part of their detection;
    /// - an assembly label (`_x.y`), a name whose remainder is not a plain C
    ///   identifier (`_123`, `__foo`) and a name with non-ASCII identifier
    ///   bytes are returned unchanged.
    ///
    /// [`Self::demangle`] and [`Self::demangle_bytes`] never strip the prefix,
    /// so an ordinary C name is never reclassified by accident. Linker
    /// fragment suffixes (`.cold`, `.part.N`) are not decoded here; declare a
    /// COFF target and use `crate::coff::parse_for` for those.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when a detected backend cannot
    /// demangle the name; an unclaimed name is pass-through text.
    pub fn demangle_macho_bytes<'a>(&self, symbol: &'a [u8]) -> Result<Demangled<'a>, Error> {
        let detection = crate::detection::detect_with(symbol, self.budget, &self.pools);
        if detection.scheme == Scheme::Unknown
            && let Some(rest) = symbol.strip_prefix(b"_")
            && crate::scheme::is_plain_c_name(rest)
            && let Ok(text) = core::str::from_utf8(rest)
        {
            return Ok(Demangled::plain(Scheme::C, text));
        }
        self.demangle_detection(detection, true)
    }

    /// Demangle a UTF-8 symbol name read from a Mach-O symbol table.
    ///
    /// UTF-8 wrapper around [`Self::demangle_macho_bytes`]; see that method for
    /// the decoded prefix and its limits.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when a detected backend cannot
    /// demangle the name; an unclaimed name is pass-through text.
    pub fn demangle_macho<'a>(&self, symbol: &'a str) -> Result<Demangled<'a>, Error> {
        self.demangle_macho_bytes(symbol.as_bytes())
    }

    /// Demangle a raw symbol byte string.
    ///
    /// Object-file symbol names are byte strings, not UTF-8 strings. Every
    /// backend parses bytes directly. Invalid UTF-8 in identifier text is
    /// retained and rendered as `\xNN`; compiler payload text follows its
    /// documented verifier policy. A name that no backend recognizes is
    /// returned as escaped plain text with [`Scheme::Unknown`].
    ///
    /// # Errors
    ///
    /// Returns [`Error::Parse`] when a detected backend cannot
    /// demangle the name, including when it exceeds the configured budget
    /// ([`Error::budget_kind`]); an unclaimed name is pass-through text.
    pub fn demangle_bytes<'a>(&self, symbol: &'a [u8]) -> Result<Demangled<'a>, Error> {
        let detection = crate::detection::detect_with(symbol, self.budget, &self.pools);
        self.demangle_detection(detection, true)
    }

    /// Dispatch a detection result, reusing a tree that detection parsed.
    fn demangle_detection<'a>(
        &self,
        detection: crate::detection::Detection<'a>,
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        let crate::detection::Detection {
            scheme,
            symbol,
            parse_symbol,
            parsed,
            #[cfg(feature = "coff")]
            decoration,
        } = detection;
        let result = match parsed {
            // Detection parsed the symbol with both linker suffixes stripped.
            Some(parsed) => {
                // Detection may have found this tree with the default budget, so
                // it is kept only when that is the configured one.
                let result = if self.budget == Budget::default() {
                    self.dispatch_parsed(scheme, parsed, parse_symbol, allow_rust_fallback)?
                } else {
                    self.dispatch_stripped(scheme, parse_symbol, allow_rust_fallback)?
                };
                result.with_linker_split(crate::scheme::split_linker_suffixes(
                    symbol,
                    crate::scheme::SuffixRule::Both,
                ))
            }
            None => self.dispatch_bytes(scheme, symbol, allow_rust_fallback)?,
        };
        #[cfg(feature = "coff")]
        if let Some(decoration) = decoration {
            return Ok(result.with_coff_decoration(decoration));
        }
        Ok(result)
    }

    /// Dispatch a tree that detection parsed with the budget of this demangler.
    ///
    /// The legacy C++/Swift parses and the D/OCaml/Delphi/JNI prefilters
    /// retain their trees, so the detected path parses each symbol once. Go,
    /// Objective-C and Kotlin/Native detection is shape-only and retains none.
    #[cfg_attr(
        not(feature = "cpp-gnu-v2"),
        allow(
            unused_variables,
            clippy::unused_self,
            clippy::needless_pass_by_value,
            clippy::missing_const_for_fn,
            reason = "most are for the C++ arm, and some builds keep no tree at all"
        )
    )]
    fn dispatch_parsed<'a>(
        &self,
        scheme: Scheme,
        parsed: crate::detection::Parsed<'a>,
        parse_symbol: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        match parsed {
            #[cfg(feature = "cpp-gnu-v2")]
            crate::detection::Parsed::Cpp(parsed) => {
                self.finish_cpp(scheme, Ok(parsed), parse_symbol, allow_rust_fallback)
            }
            #[cfg(feature = "swift")]
            crate::detection::Parsed::Swift(parsed) => Ok(Demangled::parsed(scheme, parsed)),
            #[cfg(feature = "d")]
            crate::detection::Parsed::D(parsed) => finish_d(parsed),
            #[cfg(feature = "ocaml")]
            crate::detection::Parsed::OCaml(parsed) => Ok(Demangled::parsed(scheme, parsed)),
            #[cfg(feature = "delphi")]
            crate::detection::Parsed::Delphi(parsed) => Ok(Demangled::parsed(scheme, parsed)),
            #[cfg(feature = "jni")]
            crate::detection::Parsed::Jni(parsed) => Ok(Demangled::parsed(scheme, parsed)),
            #[allow(
                unreachable_patterns,
                reason = "reachable when a backend feature is disabled"
            )]
            _ => Err(Error::parse(
                Scheme::Unknown,
                crate::ParseErrorKind::Invalid,
            )),
        }
    }

    /// Turn a C++ parse of `symbol` into the result for `scheme`.
    ///
    /// The tree must be the scheme's own and fit the resolved expansion gates and
    /// the printer stack bound derived from the hard depth ceiling. If not, the
    /// detected path (`allow_rust_fallback`) tries the bytes as a rustc symbol.
    #[cfg(feature = "_cpp")]
    fn finish_cpp<'a>(
        &self,
        scheme: Scheme,
        parsed: Result<crate::cpp::Ast<'a>, crate::ParseError>,
        symbol: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        #[cfg(not(feature = "rust"))]
        let _ = allow_rust_fallback;
        let cpp_error = match parsed {
            Ok(parsed) if crate::scheme::scheme_for_cpp_dialect(parsed.dialect()) == scheme => {
                match parsed.printable(self.effective_budget(scheme)) {
                    Ok(()) => return Ok(Demangled::parsed(scheme, parsed)),
                    Err(error) => Some(error),
                }
            }
            Ok(_) => None,
            Err(error) => Some(error),
        };
        #[cfg(feature = "rust")]
        if allow_rust_fallback
            && let Ok(parsed) = self.parse_rust(symbol, self.rust_fallback_budget(symbol))
        {
            let scheme = crate::scheme::scheme_for_rust_encoding(parsed.encoding());
            return Ok(Demangled::parsed(scheme, parsed));
        }
        Err(match cpp_error {
            // The parser that the prefix selects may be another scheme's.
            Some(error) if error.budget_kind().is_some() || crate::cpp::may_be(symbol, scheme) => {
                parse_error(scheme, error)
            }
            _ => Error::parse(scheme, crate::ParseErrorKind::NotThisScheme),
        })
    }

    /// The Rust budget the C++ fallback parses with.
    ///
    /// The fallback does not know the encoding before parsing, so it resolves
    /// the budget for the encoding the mangling prefix announces. That keeps
    /// v0's tighter input ceiling even when the failed candidate was C++.
    #[cfg(all(feature = "rust", feature = "_cpp"))]
    fn rust_fallback_budget(&self, symbol: &[u8]) -> EffectiveBudget {
        let scheme = if crate::rust::is_v0_prefix_bytes(symbol) {
            Scheme::RustV0
        } else {
            Scheme::RustLegacy
        };
        self.effective_budget(scheme)
    }

    /// Parse a Rust symbol in this demangler's memory.
    #[cfg(feature = "rust")]
    fn parse_rust<'a>(
        &self,
        symbol: &'a [u8],
        budget: EffectiveBudget,
    ) -> Result<crate::rust::Ast<'a>, crate::ParseError> {
        crate::rust::parse_pooled(symbol, budget, self.pools.rust.get().as_ref())
    }

    /// Dispatch an already selected scheme to its backend.
    ///
    /// A scheme is exact: a C++ dialect, rustc encoding or Swift mangling the
    /// backend did not produce is [`Error::Parse`]. The detected path
    /// (`allow_rust_fallback`) keeps the historical C++ to Rust fallback: when
    /// a C++ candidate fails, the same bytes are parsed as a rustc symbol and
    /// reported with the precise encoding that parsed. The linker suffixes the
    /// scheme ignores are stripped first and reported on the result.
    pub(crate) fn dispatch_bytes<'a>(
        &self,
        scheme: Scheme,
        symbol: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        if !scheme.is_compiled() {
            return Err(Error::NotCompiled { scheme });
        }
        let split = crate::scheme::split_linker_suffixes(
            symbol,
            crate::scheme::SuffixRule::for_scheme(scheme),
        );
        self.dispatch_stripped(scheme, split.symbol, allow_rust_fallback)
            .map(|result| result.with_linker_split(split))
    }

    /// Dispatch a symbol whose linker suffixes [`Self::dispatch_bytes`]
    /// stripped by the scheme's [`SuffixRule`](crate::scheme::SuffixRule).
    #[expect(
        clippy::too_many_lines,
        reason = "one arm per scheme the dispatch routes"
    )]
    #[cfg_attr(
        not(feature = "_any"),
        expect(clippy::unused_self, reason = "no parsing backend is compiled")
    )]
    fn dispatch_stripped<'a>(
        &self,
        scheme: Scheme,
        stripped: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        let symbol = stripped;
        #[cfg(not(all(feature = "rust", feature = "_cpp")))]
        let _ = allow_rust_fallback;
        match scheme {
            Scheme::C | Scheme::Unknown => core::str::from_utf8(symbol).map_or_else(
                |_| Ok(Demangled::bytes(scheme, symbol)),
                |text| Ok(Demangled::plain(scheme, text)),
            ),
            #[cfg(feature = "rust")]
            Scheme::RustLegacy | Scheme::RustV0 => {
                match self.parse_rust(stripped, self.effective_budget(scheme)) {
                    Ok(parsed)
                        if crate::scheme::scheme_for_rust_encoding(parsed.encoding()) == scheme =>
                    {
                        Ok(Demangled::parsed(scheme, parsed))
                    }
                    Err(error)
                        if error.budget_kind().is_some()
                            || crate::rust::may_be(stripped, scheme) =>
                    {
                        Err(parse_error(scheme, error))
                    }
                    _ => Err(Error::parse(scheme, crate::ParseErrorKind::NotThisScheme)),
                }
            }
            #[cfg(feature = "_cpp")]
            Scheme::CppItanium
            | Scheme::CppMsvc
            | Scheme::CppGnuV2
            | Scheme::CppArm
            | Scheme::CppEdg
            | Scheme::CppHp => {
                let parsed = crate::cpp::parse_pooled(
                    stripped,
                    self.effective_budget(scheme),
                    self.pools.cpp.get().as_ref(),
                );
                self.finish_cpp(scheme, parsed, stripped, allow_rust_fallback)
            }
            #[cfg(feature = "swift")]
            Scheme::SwiftStable | Scheme::SwiftLegacy => {
                match crate::swift::parse_pooled(
                    stripped,
                    self.effective_budget(scheme),
                    self.pools.swift.get().as_ref(),
                ) {
                    Ok(parsed)
                        if crate::scheme::scheme_for_swift_encoding(parsed.encoding())
                            == scheme =>
                    {
                        Ok(Demangled::parsed(scheme, parsed))
                    }
                    Err(error)
                        if error.budget_kind().is_some()
                            || crate::swift::may_be(stripped, scheme) =>
                    {
                        Err(parse_error(scheme, error))
                    }
                    _ => Err(Error::parse(scheme, crate::ParseErrorKind::NotThisScheme)),
                }
            }
            #[cfg(feature = "go")]
            Scheme::Go => crate::go::parse_bytes_with_budget(symbol, self.effective_budget(scheme))
                .map(|parsed| Demangled::parsed(scheme, parsed))
                .map_err(|error| parse_error(scheme, error)),
            #[cfg(feature = "kotlin-native")]
            Scheme::KotlinNative => crate::kotlin_native::parse_pooled(
                stripped,
                self.effective_budget(scheme),
                self.pools.kotlin_native.get().as_ref(),
            )
            .map(|parsed| Demangled::parsed(scheme, parsed))
            .map_err(|error| parse_error(scheme, error)),
            #[cfg(feature = "d")]
            Scheme::D => crate::d::parse_pooled(
                symbol,
                self.effective_budget(scheme),
                self.pools.d.get().as_ref(),
            )
            .map_err(|error| parse_error(scheme, error))
            .and_then(finish_d),
            #[cfg(feature = "jni")]
            Scheme::Jni => {
                crate::jni::parse_bytes_with_budget(stripped, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[cfg(feature = "ada")]
            Scheme::Ada => {
                crate::ada::parse_bytes_with_budget(symbol, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[cfg(feature = "fortran")]
            Scheme::Fortran => {
                crate::fortran::parse_bytes_with_budget(symbol, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[cfg(feature = "delphi")]
            Scheme::Delphi => {
                crate::delphi::parse_bytes_with_budget(symbol, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[cfg(feature = "ocaml")]
            Scheme::OCaml => {
                crate::ocaml::parse_bytes_with_budget(symbol, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[cfg(feature = "objc")]
            Scheme::ObjC => {
                crate::objc::parse_bytes_with_budget(stripped, self.effective_budget(scheme))
                    .map(|parsed| Demangled::parsed(scheme, parsed))
                    .map_err(|error| parse_error(scheme, error))
            }
            #[allow(
                unreachable_patterns,
                reason = "reachable when a backend feature is disabled"
            )]
            _ => Err(Error::NotCompiled { scheme }),
        }
    }
}

#[cfg(test)]
mod tests;

/// Turn a D tree into a result, if it renders.
///
/// The printer has no output cap (the parse already charged back-reference
/// expansion to the expansion gates); a dry render, which keeps no text, keeps the
/// "parsed => prints" guarantee.
#[cfg(feature = "d")]
fn finish_d(parsed: crate::d::Ast<'_>) -> Result<Demangled<'_>, Error> {
    /// A sink that drops its input.
    struct Discard;
    impl core::fmt::Write for Discard {
        fn write_str(&mut self, _: &str) -> core::fmt::Result {
            Ok(())
        }
    }
    if core::fmt::write(&mut Discard, format_args!("{parsed}")).is_ok() {
        Ok(Demangled::parsed(Scheme::D, parsed))
    } else {
        Err(Error::parse(Scheme::D, crate::ParseErrorKind::Invalid))
    }
}
