use crate::budget::{Budget, EffectiveBudget};
use crate::error::Error;
use crate::pools::Pools;
use crate::result::Demangled;
use crate::scheme::{Language, Scheme};
use crate::selection::Selection;

/// Turn the parse of a backend with one scheme into the result.
#[cfg(feature = "_any")]
fn finish<'a>(
    scheme: Scheme,
    parsed: Result<impl Into<crate::result::Text<'a>>, crate::ParseError>,
) -> Result<Demangled<'a>, Error> {
    match parsed {
        Ok(tree) => Ok(Demangled::parsed(scheme, tree)),
        Err(error) => Err(Error::Parse { scheme, error }),
    }
}

/// [`finish`] for a backend with several schemes: the tree has to be of `scheme`, and
/// an error is the backend's own only for a name that `may_be` of it.
#[cfg(any(feature = "rust", feature = "swift"))]
fn finish_exact<'a, T: Into<crate::result::Text<'a>>>(
    scheme: Scheme,
    parsed: Result<T, crate::ParseError>,
    scheme_of: impl FnOnce(&T) -> Scheme,
    may_be: impl FnOnce() -> bool,
) -> Result<Demangled<'a>, Error> {
    match parsed {
        Ok(tree) if scheme_of(&tree) != scheme => {
            Err(Error::parse(scheme, crate::ParseErrorKind::NotThisScheme))
        }
        Err(error) if error.budget_kind().is_none() && !may_be() => {
            Err(Error::parse(scheme, crate::ParseErrorKind::NotThisScheme))
        }
        parsed => finish(scheme, parsed),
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
    /// scheme's default. Every backend enforces the resolved values, and so does
    /// the detection of a scheme that takes a parse.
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
    #[cfg_attr(
        not(feature = "_any"),
        expect(clippy::needless_pass_by_value, reason = "it may hold a tree")
    )]
    fn demangle_detection<'a>(
        &self,
        detection: crate::detection::Detection<'a>,
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        let crate::detection::Detection {
            scheme,
            symbol,
            #[cfg(feature = "_any")]
            parse_symbol,
            #[cfg(feature = "_any")]
            probed,
            #[cfg(feature = "_any")]
            parsed,
            #[cfg(feature = "coff")]
            decoration,
            ..
        } = detection;
        #[cfg(not(feature = "_any"))]
        let result = self.dispatch_bytes(scheme, symbol, allow_rust_fallback)?;
        #[cfg(feature = "_any")]
        let result = if probed {
            let result = match parsed {
                Some(tree) => {
                    self.dispatch_parsed(scheme, tree, parse_symbol, allow_rust_fallback)?
                }
                None => self.dispatch_stripped(scheme, parse_symbol, allow_rust_fallback)?,
            };
            // Detection parses a symbol with both linker suffixes stripped.
            result.with_linker_split(crate::scheme::split_linker_suffixes(
                symbol,
                crate::scheme::SuffixRule::Both,
            ))
        } else {
            self.dispatch_bytes(scheme, symbol, allow_rust_fallback)?
        };
        #[cfg(feature = "coff")]
        if let Some(decoration) = decoration {
            return Ok(result.with_coff_decoration(decoration));
        }
        Ok(result)
    }

    /// Turn a tree that detection parsed with the budget of this demangler into the
    /// result for `scheme`.
    #[cfg(feature = "_any")]
    #[cfg_attr(
        not(feature = "_cpp"),
        expect(
            clippy::unused_self,
            clippy::unnecessary_wraps,
            reason = "only a C++ tree may still be rejected"
        )
    )]
    fn dispatch_parsed<'a>(
        &self,
        scheme: Scheme,
        tree: crate::result::Text<'a>,
        parse_symbol: &'a [u8],
        allow_rust_fallback: bool,
    ) -> Result<Demangled<'a>, Error> {
        #[cfg(feature = "_cpp")]
        let tree = match tree {
            crate::result::Text::Cpp(tree) => {
                return self.finish_cpp(scheme, Ok(tree), parse_symbol, allow_rust_fallback);
            }
            tree => tree,
        };
        #[cfg(not(feature = "_cpp"))]
        let _ = (parse_symbol, allow_rust_fallback);
        Ok(Demangled::parsed(scheme, tree))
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
                    Ok(()) => return finish(scheme, Ok(parsed)),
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
                Error::Parse { scheme, error }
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
        #[cfg(not(feature = "_cpp"))]
        let _ = allow_rust_fallback;
        #[cfg(feature = "_any")]
        let budget = self.effective_budget(scheme);
        match scheme {
            Scheme::C | Scheme::Unknown => core::str::from_utf8(stripped).map_or_else(
                |_| Ok(Demangled::bytes(scheme, stripped)),
                |text| Ok(Demangled::plain(scheme, text)),
            ),
            #[cfg(feature = "rust")]
            Scheme::RustLegacy | Scheme::RustV0 => finish_exact(
                scheme,
                self.parse_rust(stripped, budget),
                |tree| crate::scheme::scheme_for_rust_encoding(tree.encoding()),
                || crate::rust::may_be(stripped, scheme),
            ),
            #[cfg(feature = "_cpp")]
            Scheme::CppItanium
            | Scheme::CppMsvc
            | Scheme::CppGnuV2
            | Scheme::CppArm
            | Scheme::CppEdg
            | Scheme::CppHp => {
                let parsed =
                    crate::cpp::parse_pooled(stripped, budget, self.pools.cpp.get().as_ref());
                self.finish_cpp(scheme, parsed, stripped, allow_rust_fallback)
            }
            #[cfg(feature = "swift")]
            Scheme::SwiftStable | Scheme::SwiftLegacy => finish_exact(
                scheme,
                crate::swift::parse_pooled(stripped, budget, self.pools.swift.get().as_ref()),
                |tree| crate::scheme::scheme_for_swift_encoding(tree.encoding()),
                || crate::swift::may_be(stripped, scheme),
            ),
            #[cfg(feature = "go")]
            Scheme::Go => finish(scheme, crate::go::parse_bytes_with_budget(stripped, budget)),
            #[cfg(feature = "kotlin-native")]
            Scheme::KotlinNative => finish(
                scheme,
                crate::kotlin_native::parse_pooled(
                    stripped,
                    budget,
                    self.pools.kotlin_native.get().as_ref(),
                ),
            ),
            #[cfg(feature = "d")]
            Scheme::D => finish(
                scheme,
                crate::d::parse_pooled(stripped, budget, self.pools.d.get().as_ref()),
            ),
            #[cfg(feature = "jni")]
            Scheme::Jni => finish(
                scheme,
                crate::jni::parse_bytes_with_budget(stripped, budget),
            ),
            #[cfg(feature = "ada")]
            Scheme::Ada => finish(
                scheme,
                crate::ada::parse_bytes_with_budget(stripped, budget),
            ),
            #[cfg(feature = "fortran")]
            Scheme::Fortran => finish(
                scheme,
                crate::fortran::parse_bytes_with_budget(stripped, budget),
            ),
            #[cfg(feature = "delphi")]
            Scheme::Delphi => finish(
                scheme,
                crate::delphi::parse_bytes_with_budget(stripped, budget),
            ),
            #[cfg(feature = "ocaml")]
            Scheme::OCaml => finish(
                scheme,
                crate::ocaml::parse_bytes_with_budget(stripped, budget),
            ),
            #[cfg(feature = "objc")]
            Scheme::ObjC => finish(
                scheme,
                crate::objc::parse_bytes_with_budget(stripped, budget),
            ),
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
