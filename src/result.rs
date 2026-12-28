#[cfg(feature = "encoding")]
use alloc::string::String;
use core::fmt;

#[cfg(feature = "encoding")]
use crate::encoding::{Encoding, EncodingError};
#[cfg(feature = "encoding")]
use crate::error::Error;
use crate::role::{NameOnly, Parts, Role, Sink};
use crate::scheme::{Language, Scheme};

/// The demangled text of a symbol.
///
/// Implements [`fmt::Display`] so it can be written to any sink. Every backend
/// retains its parsed tree and renders lazily; `Demangled::ast` borrows it.
///
/// # Alternate form
///
/// `{:#}` asks for a backend's compact form where it has one. Only Rust has
/// one: it omits the crate hash, as `rustc-demangle` does
/// (`main::main::h0123456789abcdef` becomes `main::main`). Every other
/// backend prints the same text for `{}` and `{:#}`.
///
/// # Rendering cost
///
/// A retained AST is rendered again on every [`fmt::Display`] call; the crate
/// does not cache the text. Store a `to_string()` result, or use a caller-owned
/// cache (for example an LRU), if the same value is printed repeatedly.
///
/// # Thread safety
///
/// `Demangled` is `Send + Sync`. Any thread may drop it: its memory still goes
/// back to the [`Demangler`](crate::Demangler) that made it.
#[derive(Debug, Clone)]
pub struct Demangled<'a> {
    scheme: Scheme,
    text: Text<'a>,
    #[cfg(feature = "coff")]
    coff_decoration: Option<crate::coff::Decoration<'a>>,
    thin_lto_suffix: Option<&'a str>,
    version_suffix: Option<&'a [u8]>,
    /// True to print a function without its signature.
    name_only: bool,
    #[allow(dead_code, reason = "only Rust names have a hash to omit")]
    no_hash: bool,
}

/// Define all that names every backend, from one row for each: its feature, variant,
/// module, accessor, and name with and without article.
macro_rules! backends {
    ($($feature:literal $variant:ident $module:ident $accessor:ident $name:literal $a_name:literal;)*) => {
        /// Backing text representation, chosen per backend.
        ///
        /// The AST payloads are intentionally stored inline. Boxing a backend AST
        /// would save enum size only for feature subsets that expose one large parser,
        /// at the cost of an allocation on every successful demangle; all-features
        /// builds already carry several large variants.
        #[allow(
            clippy::large_enum_variant,
            reason = "fires only for feature subsets with one large AST; see above"
        )]
        #[derive(Debug, Clone)]
        pub enum Text<'a> {
            /// The symbol is already readable (C, unknown, or pass-through).
            Plain(&'a str),
            /// Non-UTF-8 bytes passed through with escaped invalid bytes.
            Bytes(&'a [u8]),
            $(
                /// A parsed tree, rendered lazily.
                #[cfg(feature = $feature)]
                $variant(crate::$module::Ast<'a>),
            )*
        }

        $(
            #[cfg(feature = $feature)]
            impl<'a> From<crate::$module::Ast<'a>> for Text<'a> {
                fn from(ast: crate::$module::Ast<'a>) -> Self {
                    Self::$variant(ast)
                }
            }
        )*

        impl Text<'_> {
            /// Write the text in its usual form.
            fn print<W: Sink + ?Sized>(&self, out: &mut W) -> fmt::Result {
                match self {
                    Self::Plain(text) => out.write_role(Role::Name, text),
                    Self::Bytes(bytes) => out.with_role(Role::Name, |out| {
                        crate::parse::write_escaped(out, bytes, crate::parse::Escape::Identifier)
                    }),
                    $(
                        #[cfg(feature = $feature)]
                        Self::$variant(ast) => ast.print(out),
                    )*
                }
            }
        }

        impl<'a> Demangled<'a> {
            /// The parsed tree, or `None` for plain C, unknown and pass-through names.
            #[cfg(feature = "_any")]
            #[must_use]
            pub const fn ast(&self) -> Option<AstRef<'_, 'a>> {
                match &self.text {
                    Text::Plain(_) | Text::Bytes(_) => None,
                    $(
                        #[cfg(feature = $feature)]
                        Text::$variant(ast) => Some(AstRef::$variant(ast)),
                    )*
                }
            }

            /// The symbol's name, scope and kind, read from the parsed tree.
            ///
            /// `None` for a name with no parsed tree: plain C, unknown and pass-through
            /// names. See [`SymbolInfo`](crate::SymbolInfo).
            #[cfg(feature = "_any")]
            #[must_use]
            pub fn symbol(&self) -> Option<crate::SymbolInfo<'_>> {
                match &self.text {
                    Text::Plain(_) | Text::Bytes(_) => None,
                    $(
                        #[cfg(feature = $feature)]
                        Text::$variant(ast) => {
                            Some(crate::SymbolInfo::new(crate::$module::names::describe(ast)))
                        }
                    )*
                }
            }

            $(
                #[doc = concat!("The ", $name, " tree, when this is a result of that language.")]
                #[cfg(feature = $feature)]
                #[must_use]
                pub const fn $accessor(&self) -> Option<&crate::$module::Ast<'a>> {
                    match &self.text {
                        Text::$variant(ast) => Some(ast),
                        _ => None,
                    }
                }
            )*
        }

        /// A borrowed view of the parsed tree behind a [`Demangled`].
        ///
        /// One variant per backend module; [`Demangled::scheme`] gives the precise
        /// scheme (C++ covers six, Rust and Swift two each). The enum is
        /// `#[non_exhaustive]`: enabling another backend feature anywhere in the build
        /// adds a variant, so a `match` needs a wildcard arm.
        ///
        /// ```
        /// # #[cfg(feature = "cpp-itanium")] {
        /// use demangler::{AstRef, Demangler};
        ///
        /// let demangled = Demangler::new().demangle("_ZN3foo3barEv").unwrap();
        /// match demangled.ast() {
        ///     Some(AstRef::Cpp(ast)) => assert_eq!(ast.to_string(), "foo::bar()"),
        ///     _ => unreachable!(),
        /// }
        /// # }
        /// ```
        #[cfg(feature = "_any")]
        #[non_exhaustive]
        #[derive(Debug, Clone, Copy)]
        pub enum AstRef<'d, 'a> {
            $(
                #[doc = concat!($a_name, " tree.")]
                #[cfg(feature = $feature)]
                $variant(&'d crate::$module::Ast<'a>),
            )*
        }
    };
}

backends! {
    "_cpp" Cpp cpp as_cpp "C++" "A C++";
    "rust" Rust rust as_rust "Rust" "A Rust";
    "swift" Swift swift as_swift "Swift" "A Swift";
    "go" Go go as_go "Go" "A Go";
    "objc" ObjC objc as_objc "Objective-C" "An Objective-C";
    "kotlin-native" KotlinNative kotlin_native as_kotlin_native "Kotlin/Native" "A Kotlin/Native";
    "d" D d as_d "D" "A D";
    "jni" Jni jni as_jni "JNI" "A JNI";
    "ada" Ada ada as_ada "Ada" "An Ada";
    "fortran" Fortran fortran as_fortran "Fortran" "A Fortran";
    "delphi" Delphi delphi as_delphi "Delphi" "A Delphi";
    "ocaml" OCaml ocaml as_ocaml "OCaml" "An OCaml";
}

impl<'a> Demangled<'a> {
    /// Build a result from its scheme and backing text representation.
    const fn with(scheme: Scheme, text: Text<'a>) -> Self {
        Self {
            scheme,
            text,
            #[cfg(feature = "coff")]
            coff_decoration: None,
            thin_lto_suffix: None,
            version_suffix: None,
            name_only: false,
            no_hash: false,
        }
    }

    /// Plain, non-mangled text.
    pub(crate) const fn plain(scheme: Scheme, text: &'a str) -> Self {
        Self::with(scheme, Text::Plain(text))
    }

    /// Raw non-UTF-8 bytes; rendered with invalid bytes escaped.
    pub(crate) const fn bytes(scheme: Scheme, bytes: &'a [u8]) -> Self {
        Self::with(scheme, Text::Bytes(bytes))
    }

    /// The tree that a backend parsed.
    #[cfg(feature = "_any")]
    pub(crate) fn parsed(scheme: Scheme, ast: impl Into<Text<'a>>) -> Self {
        Self::with(scheme, ast.into())
    }

    #[cfg(feature = "encoding")]
    /// Render the demangled text, decoding reversible `\xNN` identifier
    /// escapes with `encoding`.
    ///
    /// Plain C and unknown names are already Unicode and are returned
    /// unchanged. Parsed backends render their identifiers with the crate's
    /// reversible escape policy; the rendered text is then decoded by
    /// [`Encoding::decode_identifier_escapes`]. See [`Encoding`](crate::Encoding) for
    /// the supported encodings and their scope.
    ///
    /// # Errors
    ///
    /// Returns [`EncodingError::Demangle`] if a retained tree cannot be
    /// rendered, [`EncodingError::InvalidEscape`] for a malformed escape, and
    /// [`EncodingError::InvalidEncoding`] when the escaped bytes are not valid
    /// in `encoding`.
    pub fn to_string_with_encoding(&self, encoding: Encoding) -> Result<String, EncodingError> {
        if let Text::Plain(text) = &self.text {
            return Ok(String::from(*text));
        }
        let mut rendered = String::new();
        fmt::Write::write_fmt(&mut rendered, format_args!("{self}")).map_err(|_| {
            EncodingError::Demangle(Error::parse(self.scheme, crate::ParseErrorKind::Invalid))
        })?;
        encoding.decode_identifier_escapes(&rendered)
    }

    /// Print a function by its name alone: `foo::bar` for `foo::bar(int) const`.
    ///
    /// The text then has no parameters, result, qualifiers of the function, or
    /// compiler suffix. Template arguments stay. Only a symbol that is itself a
    /// function changes: a thunk or a static variable keeps the function in its text
    /// whole, as with `c++filt --no-params`.
    ///
    /// ```
    /// # #[cfg(feature = "cpp-itanium")] {
    /// use demangler::Demangler;
    ///
    /// let demangled = Demangler::new().demangle("_ZNK3foo3barIiEEvi").unwrap();
    /// assert_eq!(demangled.to_string(), "void foo::bar<int>(int) const");
    /// assert_eq!(demangled.without_parameters().to_string(), "foo::bar<int>");
    /// # }
    /// ```
    #[must_use]
    pub const fn without_parameters(mut self) -> Self {
        self.name_only = true;
        self
    }

    /// Print a Rust name without its hash: `krate::foo` for `krate[3c1c0]::foo` or
    /// `krate::foo::h0123456789abcdef`.
    ///
    /// Names of other languages have no hash that can be omitted, and do not change.
    /// The alternate form, `{:#}`, also omits the types of constants.
    ///
    /// ```
    /// # #[cfg(feature = "rust")] {
    /// use demangler::Demangler;
    ///
    /// let demangled = Demangler::new().demangle("_RNvCs1234_5krate3foo").unwrap();
    /// assert_eq!(demangled.to_string(), "krate[3c1c0]::foo");
    /// assert_eq!(demangled.without_hash().to_string(), "krate::foo");
    /// # }
    /// ```
    #[must_use]
    pub const fn without_hash(mut self) -> Self {
        self.no_hash = true;
        self
    }

    /// Give each piece of the demangled text to `write`, with what it is.
    ///
    /// The pieces together are the text of [`Display`](fmt::Display). One name or
    /// type can come in several pieces.
    ///
    /// ```
    /// # #[cfg(feature = "cpp-itanium")] {
    /// use demangler::{Demangler, Role};
    ///
    /// let demangled = Demangler::new().demangle("_ZN3foo3barEi").unwrap();
    /// let mut names = Vec::new();
    /// demangled.write_parts(&mut |role, text| {
    ///     if role == Role::Name {
    ///         names.push(text.to_string());
    ///     }
    ///     Ok(())
    /// })?;
    /// assert_eq!(names, ["bar"]);
    /// # }
    /// # Ok::<(), std::fmt::Error>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the error of `write`.
    pub fn write_parts(&self, write: &mut dyn FnMut(Role, &str) -> fmt::Result) -> fmt::Result {
        let mut parts = Parts::new(write);
        self.print(&mut parts, false)
    }

    /// Write the text into any sink, in the compact form if `alternate`.
    fn print<W: Sink + ?Sized>(&self, out: &mut W, alternate: bool) -> fmt::Result {
        if self.name_only {
            self.print_text(&mut NameOnly::new(out), alternate)
        } else {
            self.print_text(out, alternate)
        }
    }

    #[cfg_attr(
        not(feature = "rust"),
        expect(unused_variables, reason = "only Rust has a compact form")
    )]
    fn print_text<W: Sink + ?Sized>(&self, out: &mut W, alternate: bool) -> fmt::Result {
        #[cfg(feature = "rust")]
        if let Text::Rust(ast) = &self.text {
            use crate::rust::Form;
            if alternate {
                return ast.print_as(out, Form::Compact);
            }
            if self.no_hash {
                return ast.print_as(out, Form::NoHash);
            }
        }
        self.text.print(out)
    }

    /// Decoded PE/COFF decoration metadata, when the input was decorated.
    #[cfg(feature = "coff")]
    #[must_use]
    pub const fn coff_decoration(&self) -> Option<&crate::coff::Decoration<'a>> {
        self.coff_decoration.as_ref()
    }

    #[cfg(feature = "coff")]
    pub(crate) const fn with_coff_decoration(
        mut self,
        decoration: crate::coff::Decoration<'a>,
    ) -> Self {
        self.coff_decoration = Some(decoration);
        self
    }

    /// The ThinLTO `.llvm.<hex>` ending stripped before demangling, such as
    /// `.llvm.9D1C9369`.
    ///
    /// LLVM's ThinLTO appends it to promoted local symbols. It is a linker
    /// suffix, not mangling, so it is not part of the demangled text. A
    /// version written after it (`.llvm.<hex>@@V`) is reported by
    /// [`Self::version_suffix`] instead.
    #[must_use]
    pub const fn thin_lto_suffix(&self) -> Option<&'a str> {
        self.thin_lto_suffix
    }

    /// The GNU symbol version stripped before demangling, from its first `@`,
    /// such as `@GLIBC_2.2` or `@@16`.
    ///
    /// Microsoft C++ names keep their `@`s, which are grammar, and Go names
    /// keep every byte. The suffix is not part of the demangled text.
    ///
    /// The version is every byte after the `@`, so it is reported as bytes. It
    /// is valid UTF-8 whenever the input was: only the `_bytes` entry points
    /// can report one that is not.
    #[must_use]
    pub const fn version_suffix(&self) -> Option<&'a [u8]> {
        self.version_suffix
    }

    /// Record the linker suffixes stripped before the backend parsed.
    pub(crate) const fn with_linker_split(mut self, split: crate::scheme::LinkerSplit<'a>) -> Self {
        self.thin_lto_suffix = split.thin_lto;
        self.version_suffix = split.version;
        self
    }

    /// The detected mangling scheme.
    #[must_use]
    pub const fn scheme(&self) -> Scheme {
        self.scheme
    }

    /// The language associated with the detected scheme.
    #[must_use]
    pub const fn language(&self) -> Language {
        self.scheme.language()
    }
}

impl fmt::Display for Demangled<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let alternate = f.alternate();
        self.print(f, alternate)
    }
}
