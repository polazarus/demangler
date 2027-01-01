pub mod msvc_table;

pub use msvc_table::is_msvc_name;

/// The programming language that a mangled symbol belongs to.
///
/// A language groups one or more [`Scheme`]s: [`Language::Cpp`] covers the six
/// C++ ABIs and dialects, [`Language::Rust`] the two rustc encodings and
/// [`Language::Swift`] the two Swift manglings. [`Scheme::detect`] reports the
/// precise scheme; [`Scheme::language`] and [`Language::schemes`] convert
/// between the two views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Language {
    /// Plain C (no mangling).
    C,
    /// C++: Itanium, MSVC and the legacy GNU v2, ARM, EDG and HP aCC dialects.
    Cpp,
    /// Objective-C (Apple/Mach-O and GNUstep runtime metadata).
    ObjC,
    /// Rust (rustc mangling).
    Rust,
    /// Swift (Swift mangling).
    Swift,
    /// Go linker names.
    Go,
    /// Kotlin/Native linker symbols.
    KotlinNative,
    /// D (DMD/LDC/GDC ABI).
    D,
    /// Java Native Interface (JNI) native-method names.
    Java,
    /// Ada (GNAT external names).
    Ada,
    /// Fortran external names.
    Fortran,
    /// Delphi/Object Pascal external names.
    Delphi,
    /// OCaml external names.
    OCaml,
    /// Unknown language.
    Unknown,
}

impl Language {
    /// Human-readable language name.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::C => "C",
            Self::Cpp => "C++",
            Self::ObjC => "Objective-C",
            Self::Rust => "Rust",
            Self::Swift => "Swift",
            Self::Go => "Go",
            Self::KotlinNative => "Kotlin/Native",
            Self::D => "D",
            Self::Java => "Java",
            Self::Ada => "Ada",
            Self::Fortran => "Fortran",
            Self::Delphi => "Delphi/Object Pascal",
            Self::OCaml => "OCaml",
            Self::Unknown => "Unknown",
        }
    }

    /// Every scheme of this language, in canonical order.
    ///
    /// The C++ group is ordered Itanium, MSVC, GNU v2, ARM, EDG and HP aCC.
    /// Schemes whose backend feature is disabled stay in the group: their
    /// candidates simply fail and the caller falls through to the next one.
    #[must_use]
    pub const fn schemes(&self) -> &'static [Scheme] {
        match self {
            Self::C => &[Scheme::C],
            Self::Cpp => &[
                Scheme::CppItanium,
                Scheme::CppMsvc,
                Scheme::CppGnuV2,
                Scheme::CppArm,
                Scheme::CppEdg,
                Scheme::CppHp,
            ],
            Self::ObjC => &[Scheme::ObjC],
            Self::Rust => &[Scheme::RustLegacy, Scheme::RustV0],
            Self::Swift => &[Scheme::SwiftStable, Scheme::SwiftLegacy],
            Self::Go => &[Scheme::Go],
            Self::KotlinNative => &[Scheme::KotlinNative],
            Self::D => &[Scheme::D],
            Self::Java => &[Scheme::Jni],
            Self::Ada => &[Scheme::Ada],
            Self::Fortran => &[Scheme::Fortran],
            Self::Delphi => &[Scheme::Delphi],
            Self::OCaml => &[Scheme::OCaml],
            Self::Unknown => &[Scheme::Unknown],
        }
    }
}

/// The symbol mangling scheme.
///
/// A scheme is one grammar or encoding, not one source language: the six C++
/// dialects, the two rustc encodings and the two Swift manglings are separate
/// schemes. [`Language`] groups them.
///
/// Objective-C and Go stay one scheme each: Apple and GNUstep metadata share
/// one backend contract, and Go names are a linker-name layout rather than a
/// family of manglings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[non_exhaustive]
pub enum Scheme {
    /// Plain C (no mangling).
    C,
    /// Itanium C++ ABI (`_Z...`), GCC/Clang.
    CppItanium,
    /// Microsoft C++ (`?...`).
    CppMsvc,
    /// Legacy GNU v2 C++ (`foo__Fiv`).
    CppGnuV2,
    /// ARM C++ (`__ct__3fooFv`, `__vtbl__3foo`, `__sti__foo`).
    CppArm,
    /// EDG C++ (`foo__Fi_v`, `foo__tm__2_i`).
    CppEdg,
    /// HP aCC C++ (`foo__XSP5_Fv`, `foo__Fi_1`).
    CppHp,
    /// Legacy rustc encoding (`_ZN...17h<hash>E`).
    RustLegacy,
    /// rustc v0 encoding (`_R...`).
    RustV0,
    /// Stable Swift mangling (`$s`, `$S`, `_$s`, `_$S`, `_T0`).
    SwiftStable,
    /// Pre-stable Swift mangling (`_T...` without the `_T0` version marker).
    SwiftLegacy,
    /// Objective-C runtime metadata and method display forms.
    ObjC,
    /// Go linker names.
    Go,
    /// Kotlin/Native linker symbols (`kfun:`, `ktype:`, `kclass:`, …).
    KotlinNative,
    /// D (DMD/LDC/GDC ABI).
    D,
    /// Java Native Interface native-method names.
    Jni,
    /// Ada/GNAT external names.
    Ada,
    /// Fortran external names.
    Fortran,
    /// Delphi/Object Pascal external names.
    Delphi,
    /// OCaml external names.
    OCaml,
    /// Unknown or unsupported scheme.
    Unknown,
}

/// Number of [`Scheme`] variants, including [`Scheme::Unknown`].
pub const SCHEME_COUNT: usize = 21;

impl Scheme {
    /// Every scheme in taxonomy order, which is also the declaration order.
    ///
    /// A slice, not an array, so adding a scheme does not change its type.
    pub const ALL: &'static [Self] = &Self::ALL_ARRAY;

    /// [`Self::ALL`] as a fixed-size array for the crate's tables.
    const ALL_ARRAY: [Self; SCHEME_COUNT] = [
        Self::C,
        Self::CppItanium,
        Self::CppMsvc,
        Self::CppGnuV2,
        Self::CppArm,
        Self::CppEdg,
        Self::CppHp,
        Self::RustLegacy,
        Self::RustV0,
        Self::SwiftStable,
        Self::SwiftLegacy,
        Self::ObjC,
        Self::Go,
        Self::KotlinNative,
        Self::D,
        Self::Jni,
        Self::Ada,
        Self::Fortran,
        Self::Delphi,
        Self::OCaml,
        Self::Unknown,
    ];

    /// Human-readable scheme label.
    ///
    /// The label is precise: it names the C++ dialect, the rustc encoding and
    /// the Swift mangling family. [`Language::as_str`] returns the group name
    /// instead.
    #[must_use]
    pub const fn as_str(&self) -> &'static str {
        match self {
            Self::C => "C",
            Self::CppItanium => "C++ (Itanium)",
            Self::CppMsvc => "C++ (MSVC)",
            Self::CppGnuV2 => "C++ (GNU v2)",
            Self::CppArm => "C++ (ARM)",
            Self::CppEdg => "C++ (EDG)",
            Self::CppHp => "C++ (HP aCC)",
            Self::RustLegacy => "Rust (legacy)",
            Self::RustV0 => "Rust (v0)",
            Self::SwiftStable => "Swift",
            Self::SwiftLegacy => "Swift (legacy)",
            Self::ObjC => "Objective-C",
            Self::Go => "Go",
            Self::KotlinNative => "Kotlin/Native",
            Self::D => "D",
            Self::Jni => "JNI",
            Self::Ada => "Ada",
            Self::Fortran => "Fortran",
            Self::Delphi => "Delphi/Object Pascal",
            Self::OCaml => "OCaml",
            Self::Unknown => "Unknown",
        }
    }

    /// Detect a raw symbol byte string.
    ///
    /// The result is the precise scheme, not a language group. Unambiguous
    /// prefixes are a cheap test; the two grammars without one — the legacy
    /// C++ dialects and pre-stable Swift — are claimed only after a bounded
    /// parse of the whole symbol.
    ///
    /// Prefix-based schemes are recognised after stripping the decorations a
    /// linker or symbol table may append: a ThinLTO `.llvm.<hex>` suffix and a
    /// GNU symbol-version `@`/`@@` suffix. Platform leading underscores are
    /// part of the prefix: `__Z` is Itanium C++ and `__R` is rustc v0, just
    /// like their single-underscore spellings.
    ///
    /// Itanium (`_Z`), Microsoft (`?`), rustc v0 (`_R`), the rustc legacy
    /// crate hash and stable Swift have unambiguous prefixes, so those checks
    /// are prefix tests. Objective-C metadata also has explicit prefixes
    /// (`_OBJC_`, `__OBJC_`, `OBJC_`, `__objc_`) and method display forms, so
    /// it is checked before Go and before the legacy C++ dialects: dotted
    /// metadata such as `_OBJC_IVAR_$_Foo._ivar` looks like a
    /// package-qualified Go name, and legacy C++ has no unambiguous prefix.
    /// Legacy GNU v2 C++ has no version prefix — `foo__Fiv` is a name plus a
    /// `__`-separated signature — so a name that could be legacy is validated
    /// with a bounded parse that also reports the winning dialect. Pre-stable
    /// Swift shares the `_T` stem with plain C names, so it needs the same kind
    /// of bounded parse. A plain C name is never reported as C++: the legacy
    /// parse has to consume the whole symbol.
    ///
    /// Detection uses byte prefixes, so non-UTF-8 identifier bytes do not
    /// prevent a recognized scheme from being returned.
    #[must_use]
    pub fn detect_bytes(name: &[u8]) -> Self {
        crate::detection::detect(name).scheme
    }

    /// Detect the mangling scheme from a UTF-8 symbol name.
    ///
    /// UTF-8 wrapper around [`Self::detect_bytes`]; the same precedence and
    /// full-parse rules apply.
    #[must_use]
    pub fn detect(name: &str) -> Self {
        Self::detect_bytes(name.as_bytes())
    }

    /// Return the language this scheme demangles.
    #[must_use]
    pub const fn language(&self) -> Language {
        match self {
            Self::C => Language::C,
            Self::CppItanium
            | Self::CppMsvc
            | Self::CppGnuV2
            | Self::CppArm
            | Self::CppEdg
            | Self::CppHp => Language::Cpp,
            Self::ObjC => Language::ObjC,
            Self::RustLegacy | Self::RustV0 => Language::Rust,
            Self::SwiftStable | Self::SwiftLegacy => Language::Swift,
            Self::Go => Language::Go,
            Self::KotlinNative => Language::KotlinNative,
            Self::D => Language::D,
            Self::Jni => Language::Java,
            Self::Ada => Language::Ada,
            Self::Fortran => Language::Fortran,
            Self::Delphi => Language::Delphi,
            Self::OCaml => Language::OCaml,
            Self::Unknown => Language::Unknown,
        }
    }
}

impl Scheme {
    /// True when the backend for this scheme is compiled in.
    pub(crate) const fn is_compiled(self) -> bool {
        match self {
            Self::C | Self::Unknown => true,
            Self::RustLegacy | Self::RustV0 => cfg!(feature = "rust"),
            Self::CppItanium => cfg!(feature = "cpp-itanium"),
            Self::CppMsvc => cfg!(feature = "cpp-msvc"),
            Self::CppGnuV2 | Self::CppArm | Self::CppEdg | Self::CppHp => {
                cfg!(feature = "cpp-gnu-v2")
            }
            Self::SwiftStable | Self::SwiftLegacy => cfg!(feature = "swift"),
            Self::Go => cfg!(feature = "go"),
            Self::ObjC => cfg!(feature = "objc"),
            Self::KotlinNative => cfg!(feature = "kotlin-native"),
            Self::D => cfg!(feature = "d"),
            Self::Jni => cfg!(feature = "jni"),
            Self::Ada => cfg!(feature = "ada"),
            Self::Fortran => cfg!(feature = "fortran"),
            Self::Delphi => cfg!(feature = "delphi"),
            Self::OCaml => cfg!(feature = "ocaml"),
        }
    }
}

impl core::fmt::Display for Scheme {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.pad(self.as_str())
    }
}

impl core::fmt::Display for Language {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.pad(self.as_str())
    }
}

/// The precise scheme of one C++ [`crate::cpp::Dialect`].
#[cfg(feature = "_cpp")]
pub const fn scheme_for_cpp_dialect(dialect: crate::cpp::Dialect) -> Scheme {
    match dialect {
        crate::cpp::Dialect::Itanium => Scheme::CppItanium,
        crate::cpp::Dialect::Msvc => Scheme::CppMsvc,
        crate::cpp::Dialect::GnuV2 => Scheme::CppGnuV2,
        crate::cpp::Dialect::Arm => Scheme::CppArm,
        crate::cpp::Dialect::Edg => Scheme::CppEdg,
        crate::cpp::Dialect::Hp => Scheme::CppHp,
    }
}

/// The precise scheme of one rustc [`crate::rust::Encoding`].
#[cfg(feature = "rust")]
pub const fn scheme_for_rust_encoding(encoding: crate::rust::Encoding) -> Scheme {
    match encoding {
        crate::rust::Encoding::Legacy => Scheme::RustLegacy,
        crate::rust::Encoding::V0 => Scheme::RustV0,
    }
}

/// The precise scheme of one Swift [`crate::swift::Encoding`].
#[cfg(feature = "swift")]
pub const fn scheme_for_swift_encoding(encoding: crate::swift::Encoding) -> Scheme {
    match encoding {
        crate::swift::Encoding::Stable => Scheme::SwiftStable,
        crate::swift::Encoding::Legacy => Scheme::SwiftLegacy,
    }
}

/// True when `name` is a plain C identifier: non-empty ASCII alphanumerics and
/// underscores that do not start with `_`, `$` or `?` and are not all digits.
///
/// Detection uses it for the C pass-through, and the Mach-O
/// leading-underscore entry point uses it to decide whether a stripped name is
/// still a C symbol.
pub fn is_plain_c_name(name: &[u8]) -> bool {
    !name.is_empty()
        && !name.starts_with(b"_")
        && !name.starts_with(b"$")
        && !name.starts_with(b"?")
        && !name.iter().all(u8::is_ascii_digit)
        && name
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

/// A set of [`Scheme`] values, stored as a bit set.
///
/// Precise schemes number fewer than 32, so one `u32` holds every one of them
/// and a selection never allocates.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SchemeSet(u32);

/// The scheme set has to fit its storage.
const _: () = assert!(SCHEME_COUNT <= 32);

impl SchemeSet {
    /// The empty set.
    pub(crate) const EMPTY: Self = Self(0);

    /// The single bit for `scheme`.
    ///
    /// The match is exhaustive, so a new [`Scheme`] variant has to be given a
    /// bit here as well.
    const fn bit(scheme: Scheme) -> u32 {
        match scheme {
            Scheme::C => 1 << 0,
            Scheme::CppItanium => 1 << 1,
            Scheme::CppMsvc => 1 << 2,
            Scheme::CppGnuV2 => 1 << 3,
            Scheme::CppArm => 1 << 4,
            Scheme::CppEdg => 1 << 5,
            Scheme::CppHp => 1 << 6,
            Scheme::RustLegacy => 1 << 7,
            Scheme::RustV0 => 1 << 8,
            Scheme::SwiftStable => 1 << 9,
            Scheme::SwiftLegacy => 1 << 10,
            Scheme::ObjC => 1 << 11,
            Scheme::Go => 1 << 12,
            Scheme::KotlinNative => 1 << 13,
            Scheme::D => 1 << 14,
            Scheme::Jni => 1 << 15,
            Scheme::Ada => 1 << 16,
            Scheme::Fortran => 1 << 17,
            Scheme::Delphi => 1 << 18,
            Scheme::OCaml => 1 << 19,
            Scheme::Unknown => 1 << 20,
        }
    }

    /// Add `scheme` to the set.
    pub(crate) const fn insert(&mut self, scheme: Scheme) {
        self.0 |= Self::bit(scheme);
    }

    /// True when `scheme` is in the set.
    pub(crate) const fn contains(self, scheme: Scheme) -> bool {
        self.0 & Self::bit(scheme) != 0
    }

    /// True when the set holds no scheme.
    pub(crate) const fn is_empty(self) -> bool {
        self.0 == 0
    }
}

/// Which linker suffixes a scheme's parser ignores.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SuffixRule {
    /// Nothing is stripped: plain text and Go names keep every byte.
    Keep,
    /// Only a ThinLTO `.llvm.<hex>` ending (with any version inside it).
    ThinLto,
    /// A ThinLTO ending, then a GNU `@`/`@@` symbol version.
    Both,
    /// As [`Self::Both`], except that a Microsoft name keeps its `@`s.
    Cpp,
    /// As [`Self::Both`], then everything from the first remaining `@`.
    ObjC,
}

impl SuffixRule {
    /// The rule [`crate::Demangler`] applies before dispatching to `scheme`.
    pub const fn for_scheme(scheme: Scheme) -> Self {
        match scheme {
            Scheme::CppItanium
            | Scheme::CppMsvc
            | Scheme::CppGnuV2
            | Scheme::CppArm
            | Scheme::CppEdg
            | Scheme::CppHp => Self::Cpp,
            Scheme::SwiftStable | Scheme::SwiftLegacy | Scheme::KotlinNative => Self::ThinLto,
            Scheme::ObjC => Self::ObjC,
            Scheme::C | Scheme::Unknown | Scheme::Go => Self::Keep,
            _ => Self::Both,
        }
    }
}

/// A symbol split into the bytes a parser reads and the linker suffixes
/// stripped from it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LinkerSplit<'a> {
    /// The symbol without its linker suffixes.
    pub symbol: &'a [u8],
    /// The ThinLTO ending, `.llvm.<hex>`.
    /// ASCII by construction, so it is text.
    pub thin_lto: Option<&'a str>,
    /// The symbol version, starting at its first `@`.
    pub version: Option<&'a [u8]>,
}

/// Split `name` into the bytes its parser reads and the suffixes `rule`
/// strips.
///
/// A version written after the ThinLTO ending (`.llvm.<hex>@@V`) is reported
/// as the version, as is one written before it. A name with both (a
/// malformed `@A.llvm.<hex>@B`) reports the first.
pub fn split_linker_suffixes<'a>(name: &'a [u8], rule: SuffixRule) -> LinkerSplit<'a> {
    let non_empty = |bytes: &'a [u8]| (!bytes.is_empty()).then_some(bytes);
    if rule == SuffixRule::Keep {
        return LinkerSplit {
            symbol: name,
            thin_lto: None,
            version: None,
        };
    }
    let symbol = strip_thin_lto_bytes(name);
    let tail = name.get(symbol.len()..).unwrap_or_default();
    let (thin_lto, version_after) = tail
        .iter()
        .position(|byte| *byte == b'@')
        .map_or((tail, &[][..]), |at| tail.split_at(at));
    let versioned = match rule {
        SuffixRule::Keep | SuffixRule::ThinLto => symbol,
        SuffixRule::Cpp if is_msvc_name(symbol) => symbol,
        SuffixRule::Cpp | SuffixRule::Both => strip_version_suffix_bytes(symbol),
        SuffixRule::ObjC => {
            let stripped = strip_version_suffix_bytes(symbol);
            stripped
                .iter()
                .position(|byte| *byte == b'@')
                .map_or(stripped, |at| stripped.get(..at).unwrap_or(stripped))
        }
    };
    let version_before = symbol.get(versioned.len()..).unwrap_or_default();
    LinkerSplit {
        symbol: versioned,
        // `strip_thin_lto_bytes` accepts only hex digits before the first
        // `@`, so the conversion always succeeds.
        thin_lto: non_empty(thin_lto).and_then(|bytes| core::str::from_utf8(bytes).ok()),
        version: non_empty(version_before).or_else(|| non_empty(version_after)),
    }
}

/// `name` without the linker suffixes that [`crate::Demangler`] strips for
/// `scheme`, so that a backend's `parse` takes the same names.
#[allow(dead_code, reason = "only some backends use it")]
pub fn strip_linker_suffixes(name: &[u8], scheme: Scheme) -> &[u8] {
    split_linker_suffixes(name, SuffixRule::for_scheme(scheme)).symbol
}

/// Strip a trailing `.llvm.<hex>` ThinLTO suffix from a byte string.
///
/// The hex digits end at the string or at an `@`: a symbol version written
/// after the suffix (`.llvm.<hex>@@V`) is stripped with it, whatever bytes it
/// holds.
pub fn strip_thin_lto_bytes(name: &[u8]) -> &[u8] {
    const LLVM: &[u8] = b".llvm.";
    if !crate::parse::has_byte(name, b'.') {
        return name;
    }
    let Some(index) = crate::parse::find(name, LLVM) else {
        return name;
    };
    let Some(candidate) = name.get(index + LLVM.len()..) else {
        return name;
    };
    let digits = candidate
        .iter()
        .position(|byte| *byte == b'@')
        .map_or(candidate, |at| candidate.get(..at).unwrap_or(candidate));
    if !digits.is_empty()
        && digits
            .iter()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'A'..=b'F'))
    {
        name.get(..index).unwrap_or(name)
    } else {
        name
    }
}

/// Strip a GNU symbol-version `@`/`@@` suffix from a byte string.
pub fn strip_version_suffix_bytes(name: &[u8]) -> &[u8] {
    if !crate::parse::has_byte(name, b'@') {
        return name;
    }
    let Some(index) = name.iter().position(|byte| *byte == b'@') else {
        return name;
    };
    let prefix = name.get(..index).unwrap_or(name);
    if prefix.ends_with(b".") {
        return name;
    }
    prefix
}

pub fn strip_decorations_bytes(name: &[u8]) -> &[u8] {
    strip_version_suffix_bytes(strip_thin_lto_bytes(name))
}

#[cfg(test)]
mod tests;
