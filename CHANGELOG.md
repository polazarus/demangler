# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.6.4] - 2027-01-01

Fixes names that could crash a program, found by fuzzing. Update if you demangle untrusted
names. Includes the speed and memory gains of 0.6.3, which was not published.

### Fixed

- A crafted Rust v0 name could parse and then panic in `to_string()`. It is now rejected.
- Rust v0 names with many lifetimes, patterns or control characters no longer print more than
  `expansion_bytes`, and some malformed names are now rejected.
- Some crafted Microsoft C++ names also panicked in `to_string()`. They now print or are rejected.
- Microsoft C++ function types show `noexcept`, and `__unaligned` and `__restrict` are written
  where LLVM writes them: `int __unaligned *`.
- D functions inside a type or a template argument show their `const`, `immutable`, `shared`
  or `inout`, which `c++filt` can drop: `foo(foo.Bar.baz() const.S)`.

## [0.6.3] - 2027-01-01

Not published: use 0.6.4. Faster, with less memory for the results you keep.

### Changed

- Results that you keep from one `Demangler` take a third to almost half less memory.
- C names demangle six times as fast. D names take about 40% less time, and Rust v0,
  Fortran and JNI names about 20% less.
- A custom `Budget` no longer makes some names parse twice.

### Fixed

- Swift names with long non-ASCII identifiers, or ones put together from long words, are no
  longer rejected.

## [0.6.2] - 2026-12-30

Fixes completion in fish. The library is the same as in 0.6.0.

### Changed

- The `.deb` and `.rpm` packages suggest `bash-completion`, which bash needs to complete the
  command.

### Fixed

- Completion in fish, which offered nothing in 0.6.1.

## [0.6.1] - 2026-12-30

Shell completion and Linux packages for the `demangler` command. The library is the same as
in 0.6.0.

### Added

- `demangler --completions SHELL` prints a completion script for bash, zsh, fish,
  PowerShell or Elvish.
- Each GitHub release has the command ready to run on Linux, macOS and Windows, with these
  scripts from this version on.
- `.deb`, `.rpm` and `.apk` packages of the command, for x86-64 and ARM64.

## [0.6.0] - 2026-12-29

### Added

- C++ complex and imaginary types (`cpp::Kind::ComplexType`), transactional clones
  (`_ZGTt`, `cpp::Kind::TransactionClone`), and `_Float32x` and `_Float64x`.
- Go names from GCC's compiler (`archive_1tar.Header..d`), from Go before 1.20
  (`type.*T`, `go.itab.*T,I`), and the types that the linker shortens to a hash
  (`type:.6C8muNxS`).
- Ada operators, homonyms, library subprograms, elaboration flags, names inside
  tasks and package bodies, and the subprograms GNAT makes for a type
  (`pkg__tSR` is `pkg.t'Read`; `ada::TypeSupport`), also in parts and copies that GCC
  makes of them (`.cold`).
- Free Pascal generics, checksums of long signatures, untyped parameters, and the names
  of string literals, typed constants, resource strings, interface identifiers and
  debug information. Those of a unit such as `STDCTRLS` were taken for Swift, and those
  of a unit such as `GENERICS.DEFAULTS` for Go.
- Swift parameter packs (`repeat A`), value parameters (`let A: Swift.Int`), `Self`,
  a class with protocols (`C & P`), boxes and the sugared types of debug information.
- Fortran submodules, and the helpers for types of `iso_c_binding` and
  `iso_fortran_env`.
- D names with a suffix of GCC or LLVM (`.123`, `.cold`, `.part.0`), and GDC's thunks
  (`_DTi16_D...`).
- `Demangled::symbol()` gives a symbol's name, enclosing scope and kind
  (`SymbolInfo`, `Name`, `Scope`, `SymbolKind`) in every language, without walking
  the scheme-specific tree. It adds nothing to the tree.
- Every language's tree is read in the same way: `Ast::root()` gives a `NodeRef` with
  `kind()`, `text()`, `data()`, `children()`, `child()`, `child_count()` and
  `is_leaf()`. The trees of D, Ada, Fortran, Delphi and OCaml could not be inspected
  before.
- The `Node` trait lets one function walk the tree of any language.
- `rust::NodeRef` has `child()`, `child_count()` and `is_leaf()`, and `swift::Kind` is
  `Hash`.
- The `Ast` of Fortran, Delphi, JNI, Objective-C, Kotlin/Native and OCaml has
  `suffix()`: what GCC or LLVM added to the name of a copy or part of a function
  (`.cold`, `.part.0`).
- `rust::PatternKind` is exported.
- The tables and functions that Microsoft's compiler makes for exceptions:
  `$unwind$?f@@YAXXZ` is `unwind info for void __cdecl f(void)`, and `_TI1?AUerror@@` is
  `throw info for struct error` (`cpp::Kind::ExceptionTable`, `cpp::Kind::ThrowInfo`).
- `Demangled::write_parts` gives the demangled text in parts, each with its `Role`:
  the symbol's name, a scope, a type, a qualifier or a suffix.
- `Demangled::without_parameters` prints a function as its name alone.
- `Demangled::without_hash`, and `--no-hash` of the command, omit the hash of Rust names.
- `demangler filter` replaces the names in any text. It takes the options of `c++filt`,
  except `-t`.
- The command has `--scheme` (or `--format`) to choose languages and schemes
  (`c++,rust`, `gnu-v3`), `-p` to omit parameters and `-_` to ignore an underscore.
- `demangler --null` (`-0`) reads and writes names that end with NUL.
- `demangler explain` shows what each piece of a name means, or where a name goes wrong.
- The command prints colors in a terminal (`--color`, `NO_COLOR`).
- `demangler --help` and `demangler --version`.
- `Demangled` and every `Ast` are `Send`, `Sync` and `UnwindSafe`, also for C++, Rust
  and Swift.

### Changed

- **Breaking:** the `demangle` command is now `demangler`, in a crate of its own: install
  it with `cargo install demangler-cli` instead of `cargo install demangler`. An argument
  that starts with `-` and is not an option is an error, unless it is an Objective-C
  method (`-[Foo bar]`), and `demangle` (the default), `filter` and `explain` are
  subcommands: put `--` before such a symbol.
- **Breaking:** Rust 1.100 is needed to build, instead of 1.88.
- **Breaking:** a `Demangler` reuses the memory of dropped C++, Rust, Swift,
  Kotlin/Native and D results, so a warm one demangles their symbols without
  allocating, except to check that some Itanium templates print, for function names inside legacy Swift
  specializations, and for Swift text that needs escapes. `Demangler` and
  `Selection` are no longer `Copy`: clone them. `Demangler::selection` is no longer
  `const`.
- **Breaking:** `rust::NodeRef` is a `Copy` handle that borrows its `rust::Ast` and
  replaces `rust::Node`. `children()` returns `rust::Children`, `data()` returns
  `NodeData` by value, and `NodeData::Function::abi` is a plain slice.
- **Breaking:** `cpp::NodeRef` is a `Copy` handle that borrows its `cpp::Ast` and
  replaces `cpp::Node`. `children()` returns `cpp::Children`, whose items are handles
  and not references. Cloning a `cpp::Ast` copies its nodes.
- **Breaking:** `swift::NodeRef` is a `Copy` handle that borrows its `swift::Ast` and
  replaces the reference-counted `swift::Node`. `children()` returns
  `swift::Children` and `data()` returns `NodeData` by value. Cloning a `swift::Ast`
  copies its nodes.
- **Breaking:** the typed trees of `go`, `objc`, `kotlin_native` and `jni` are replaced
  by nodes: `Ast::root()` replaces `go::Ast::name`, `objc::Ast::item`,
  `kotlin_native::Ast::symbol` and `jni::Ast::descriptor`, and the types they
  returned are gone, as are `metadata`, `method` and `block_descriptor` of `objc::Ast`
  and `kotlin_native::Variance::Invariant`. `jni::Ast::class` and `method` return a
  `String`, and `go::Ast::version` a `&str`.
- **Breaking:** `fortran::Ast` is no longer `Copy`: clone it.
- **Breaking:** the numeric values of `cpp::Kind`, `swift::Kind` and
  `kotlin_native::Variance` changed (`kind as u8`).
- Demangle Go, JNI, Ada and Delphi symbols without allocating, unless they have a
  long list of parts.
- Print the suffix of a copy or part of a function in every language
  (`foo() (.cold)`). Microsoft C++ and OCaml names lost it, a Delphi name took it for a
  part of a type, and Fortran, JNI, Objective-C, Kotlin/Native and legacy C++ names with
  one were rejected.
- A scheme whose backend is not compiled in fails with the new `Error::NotCompiled`,
  not with "invalid mangling".
- A name without the prefix or shape of the scheme asked for is always
  `ParseErrorKind::NotThisScheme`; Ada, Fortran, Delphi, OCaml, Objective-C and forced
  C++, Rust and Swift schemes could say `Invalid`. Go and Ada names have no prefix, so
  that a bad character is still `Invalid`.
- The body of a C++ or D lambda is a `SymbolKind::Closure`, as in Rust and Swift.
- Rename `demangle_bytes_with_scheme` and `demangle_bytes_with_language` to
  `demangle_with_scheme_bytes` and `demangle_with_language_bytes`, like every other
  method for bytes. The former names are deprecated.
- `rust::parse`, `objc::parse` and `jni::parse` ignore linker suffixes as `Demangler`
  does.
- `Scheme`, `Language` and `BudgetKind` can be padded (`{scheme:<12}`), and the `Debug`
  text of a `ParseError` without an offset says so.
- Speed up Swift parsing: about twice as fast with a reused `Demangler`.

### Fixed

- Read the names of members from OCaml 4: `camlStdlib__List__map_11` is
  `Stdlib__List.map`. They were taken for a unit of that name.
- Back references in the names of catch blocks and destructor calls that Microsoft's
  compiler makes (`?dtor$0@?0?...@4HA`) are those of the function: a type could be printed
  as `dtor$0::Foo`.
- C functions with a suffix of GCC or LLVM, such as `main.cold` or `foo.isra.0`, are C
  and no longer Go. Legacy Rust names with one are Rust and no longer C++.
- `demangle` (the command) no longer stops, without an error, at the first line of its
  input that is not UTF-8.
- A legacy C++ name that exceeds a configured budget says so when its scheme is
  detected, as it did when forced; `budget_kind()` was `None`.
- An Itanium call expression without a callee (`clE`) is rejected; it parsed and then
  failed to print.
- MSVC back references after a template's arguments or a repeated parameter type named
  the wrong type. MSVC names with thread-safe statics (`$TSS0`), initializers of static
  members (`??x$initializer$@`) and short or cut wide strings are read, and `vbtable`
  and RTTI locators print the base that they are for.
- LLVM's private constants on macOS (`l_.str.4`) are no longer taken for Go.
- `_ZSTD_compress2`, zstd's C name on macOS, is no longer an error of C++.
- C and Ada names such as `gdk__pixbuf__fill` or `a__b__c` are no longer taken for GNU
  v2 C++ functions; `demangle_with_scheme` still reads them.
- C names that start like Rust's, such as `__RML_close_factory`, are C and not a Rust
  error.
- A Swift signature with a parameter pack no longer takes the next type for a
  requirement (`A == B`), and one that compares the shapes of packs says so.
- **Security:** a repeat count of a Swift standard type (`$sS4000000000i`) is charged
  as work. A symbol of a few bytes could use all memory; every earlier version is
  affected.
- Go names with letters outside ASCII, and methods from another package on a generic
  type, are no longer rejected.
- **Security:** the text that Itanium template parameters expand to counts against
  `expansion_visits` and `expansion_bytes`. A symbol of 155 bytes gave 5.6 MB, and
  nine times more with every 26 bytes; every earlier version is affected.
- C++ names from GCC that were rejected: an expression that names a type's member
  (`_Z1fIiEvPN1BIXsrSt1CIT_E5valueEE1tE`), an inheriting constructor, and an argument
  pack in the form of GCC's ABI before version 6.
- C++ names whose template parameter is shared by two templates print the argument of
  the template that uses it. They could print another type, or be rejected.
- Destructors of lambdas and unnamed types, and conversion operators to a nested
  template, are no longer rejected.
- `_Float16`, `_Float128` and the like are not C++ substitutions: the names after one
  could print a wrong type.
- A C++ constructor template with an ABI tag prints no return type and all its
  parameters.
- C++ names full of substitutions are measured by the text they print, not by an
  estimate, so long real names no longer exceed the expansion budgets.
- C++ templates called with a generic lambda (`_Z1fIZ4mainEUlT_E_Evv`,
  `f([](auto x) {})`) print the lambda's parameter as `auto`. They overflowed the
  stack, which ends the process, or printed another template argument in its place.
- C++ names with a constructor or destructor but no class to name it after (`_ZC1`,
  `??0@QEAA@XZ`), and Microsoft dynamic initializers that are member functions
  (`??__Fa@@QEAAXXZ`), are rejected. They gave a result whose `to_string()` panicked,
  and `demangle` itself panicked on one inside an HP aCC template argument.

## [0.5.1] - 2026-12-24

### Changed

- Speed up Microsoft C++ parsing by comparing back-reference entries directly
  instead of rendering them to text.
- Reduce allocations in the C++, Rust and Swift parsers by storing up to two
  children inline in each AST node.
- Speed up Rust v0 parsing by replacing the per-byte checkpoint and node tables
  with one compact index.
- Speed up scheme detection by running each failed parse prefilter once when no
  budget is configured.

### Fixed

- Microsoft C++ types that differ only in a function pointer's parameters or
  calling convention, an enclosing function or a template's symbol argument
  take separate back-reference slots (`?f@@YAXP6AXH@ZP6AXN@Z1@Z`); the second
  one was dropped, so a later reference failed or named the wrong type.

## [0.5.0] - 2026-12-01

### Added

- `Demangled::thin_lto_suffix()` and `Demangled::version_suffix()` return the
  ThinLTO `.llvm.<hex>` ending and the GNU `@`/`@@` symbol version stripped
  before demangling.

### Fixed

- A ThinLTO `.llvm.<hex>` suffix followed by a named symbol version
  (`.llvm.1234@@GLIBCXX_3.4`) is stripped before demangling; the ThinLTO
  part was kept, and C++ printed it as a `(.llvm.<hex>)` clone suffix.

## [0.4.0] - 2026-11-30

### Added

- `rust::is_rust`, the Rust backend's predicate: a v0 `_R` prefix or a legacy
  `_ZN` path ending in the crate hash.
- `Demangled::ast()` returns an `AstRef` borrowing the parsed tree, and
  `Demangled::as_cpp()`, `as_rust()`, `as_swift()`, ... return one backend's
  tree.
- `Display` for `Language` and `BudgetKind`, `Hash` for `BudgetKind`,
  `Clone` for `Demangled` and every backend `Ast`, and `PartialEq`/`Eq` for
  `Selection`.

### Changed

- **Breaking:** the `budget`, `demangler`, `encoding`, `error`, `result`,
  `scheme` and `selection` modules are private; import their types from the
  crate root (`demangler::Budget`, `demangler::Demangler`, ...), where they were
  already re-exported. The module documentation moved onto `Budget`,
  `Encoding` and `Selection`.
- **Breaking:** remove `Demangler::demangle_with_schemes`,
  `demangle_with_languages` and their `_bytes` twins; use
  `demangler.selection().prefer_schemes(..)` / `prefer_languages(..)`.
- **Breaking:** remove `Demangler::demangle_bytes_to_string_with_encoding`;
  use `demangle_bytes(..)?.to_string_with_encoding(..)`.
- **Breaking:** remove `Error::Unsupported`, which was never produced.
- **Breaking:** `Scheme`, `Language` and `Encoding` are `#[non_exhaustive]`, so
  a new scheme is no longer a breaking change; `Scheme::ALL` is a slice and
  `Scheme::COUNT` is gone (use `Scheme::ALL.len()`).
- **Breaking:** rename `Language::ObjectiveC` to `Language::ObjC`, matching
  `Scheme::ObjC` and the `objc` feature.
- **Breaking:** `Scheme::default_budget` returns an `EffectiveBudget`, like
  `Scheme::hard_budget`, with `Limit::Unbounded` for an uncapped dimension;
  `Budget::effective` is removed in favour of `Demangler::effective_budget`.
- **Breaking:** the backend `MAX_INPUT_LEN`, `MAX_DEPTH`, `MAX_WORK` and
  `MAX_NODES` constants are private; read `Scheme::default_budget()`.
- **Breaking:** remove `cpp::prefix_len` and `swift::prefix_len`, detection
  internals; use `cpp::is_itanium` / `swift::is_swift`.
- **Breaking:** remove `cpp::parse_msvc`, `cpp::print_msvc`,
  `cpp::PrintError` and `cpp::PrintErrorKind`. `cpp::parse` now also accepts
  the `.?` RTTI type descriptor name form, an MSVC `cpp::Ast` prints through
  `Display`, and `Demangler::demangle_with_scheme(Scheme::CppMsvc, ..)` forces
  the dialect.
- **Breaking:** remove `cpp::ParseErrorKind::NotMsvc`, which no public entry
  point can produce any more.
- **Breaking:** `swift::parse` returns the new `swift::ParseError` (not
  Swift, symbolic reference, invalid, or a budget with its `BudgetKind`)
  instead of `fmt::Error`; `swift::Ast` implements `Display`; `swift::print`
  is removed.
- A Swift symbol rejected by a budget is now `Error::Budget { scheme, kind }`,
  like every other backend, instead of `Error::InvalidSymbol`.
- **Breaking:** every backend `Ast` has `scheme() -> Scheme`; `cpp::Dialect`,
  `rust::Encoding`, `swift::Encoding` and the `cpp::Ast::dialect`,
  `rust::Ast::encoding` and `swift::Ast::encoding` accessors are removed. The
  two `Encoding` enums collided with the crate's text `Encoding`.
- **Breaking:** every backend `parse` takes `&[u8]`. Text input is a
  crate-root facility (`Demangler::demangle`, `Scheme::detect`); pass
  `symbol.as_bytes()` to a backend.
- **Breaking:** COFF takes bytes only: `coff::parse` and `coff::parse_for`
  replace `parse`/`parse_bytes` and `parse_for`/`parse_bytes_for`;
  `parse_leading_underscore` and its `_bytes` twin are removed in favour of
  the `LeadingUnderscore` result of `coff::parse_for(.., Target::X86)`.
- **Breaking:** every backend `parse` takes a `Budget` and returns the shared
  `demangler::ParseError` (`kind()`, `offset()`, `budget_kind()`) with a
  `ParseErrorKind` of `NotThisScheme`, `UnexpectedEnd`, `Invalid`,
  `Unsupported` or `Budget(BudgetKind)`. The per-backend `ParseError` types
  and `cpp::ParseErrorKind` are removed.
- Every backend reports the byte offset where parsing stopped
  (`ParseError::offset()`), and an error "at byte N" in its message. An
  error no single byte causes (no prefix, too long, outside an expansion gate,
  or a Fortran shape mismatch) has no offset.
- Budget errors name their exact dimension in every backend: input, parse
  depth, work, nodes, expansion visits or expansion bytes.
- **Breaking:** remove `BudgetKind::Other`, which no backend reports any more.
- A malformed symbol that ends mid-production is `ParseErrorKind::UnexpectedEnd`
  in every backend, and a missing JNI, Kotlin/Native, D or Rust prefix is
  `NotThisScheme`. An empty Swift body is `UnexpectedEnd` rather than
  `Unsupported`.
- A Kotlin/Native index past `u32::MAX` is `Invalid`, not a budget error.
- **Breaking:** `Error::InvalidSymbol` and `Error::Budget` are replaced by
  `Error::Parse { scheme, error }`, which carries the backend's `ParseError`;
  `Error::budget_kind()` still reports a budget failure, the new
  `Error::parse_error()` returns the detail, and `Error::scheme()` returns
  `Option<Scheme>` (`None` for `NoMatchingScheme`).
- **Breaking:** every backend predicate takes `&[u8]`: `cpp::is_itanium`,
  `cpp::is_msvc`, `swift::is_swift`, `objc::is_objc`, `go::is_go` and
  `kotlin_native::is_kotlin_native` now match `d`, `jni`, `ada`, `fortran`,
  `delphi`, `ocaml` and `coff`; `kotlin_native::is_kotlin_native_bytes` is
  folded into it.
- A D result keeps its parsed tree and renders on each `Display`, like every
  other backend, instead of storing the rendered text.

### Fixed

- `cpp::parse` applies the same print-envelope and render checks as
  `Demangler`, so every tree it returns prints (`_Z1fIiEvT0_` is now
  rejected instead of failing in `Display`).
- C++: a symbol at the parser's depth limit is no longer rejected by the
  printer depth cap, which now allows for the wrapper levels above the
  deepest production; the Microsoft scope-chain prefix, printed in a loop, no
  longer counts toward it.
- `cpp::parse` strips a ThinLTO `.llvm.<hex>` ending and a GNU `@`/`@@`
  symbol version (outside Microsoft names), and `swift::parse` and
  `kotlin_native::parse` strip a ThinLTO ending, as `Demangler` does before
  dispatching to them. `cpp::parse` no longer prints the ThinLTO ending as a
  `(.llvm.<hex>)` clone suffix.

## [0.3.1] - 2026-11-27

### Fixed

- `Demangler` no longer returns an Itanium C++ symbol that names a template
  parameter with no argument (`_Z1fIiEvT0_`); printing such a result used to
  fail, so `to_string()` panicked.
- Itanium C++: a template parameter declaration in a template argument list
  must be followed by the argument it qualifies.
- MSVC C++: a `$1` template argument must name a symbol.
- Itanium C++: print `pp_`/`mm_` as prefix `++x`/`--x` and give postfix
  increments postfix precedence.
- Itanium C++: parse the operand of `tw` (throw) as an expression, not a type.
- Itanium C++: print `ix` array subscript expressions instead of failing.
- Swift: demangle `Xo`, `Xu` and `Xw` as `unowned`, `unowned(unsafe)` and
  `weak` instead of `__owned` and `__shared`.
- Swift: spell the observer accessors `willset` and `didset`, as Swift does.
- Swift: print an escaping autoclosure as `@autoclosure`, without `@escaping`.
- Swift: parse `WZ`/`Wz` as a context and a variable list and print
  `one-time initialization function for x`; name a vtable thunk's base method
  first; use Swift's texts for the dynamically replaceable variable, key and
  thunk.
- Swift: print `.Protocol` for the metatype of an existential (including
  `Any`) and `.Type` for a bare protocol or an existential metatype, and
  parenthesize multi-protocol compositions under a metatype or optional.
- Swift: label an unnamed parameter `_:` in an old-style (`_T0`) function
  type whose other parameters are labeled.
- Swift: print a function or initializer whose type is not a plain function
  type as Swift does: `name @convention(c) ...` for a C function pointer and
  `name : type` otherwise, instead of an invented `() -> ()`.
- Swift: demangle the conformance witness tables (`Wa`, `Wp`, `WG`, `WI`,
  `Wr`) and the lazy witness table accessor and cache (`Wl`, `WL`) from a
  protocol conformance instead of printing stray fragments.
- Swift: use Swift's texts for `Mr` (`type metadata completion function for`)
  and for module, extension and anonymous descriptors.

## [0.3.0] - 2026-11-26

### Added

- `Budget` overrides the input, depth, work and node limits and the parse-time
  `expansion_visits`/`expansion_bytes` gates; `Demangler::with_budget`,
  `set_budget` and `effective_budget`, `Scheme::default_budget`/`hard_budget`
  and `Budget::effective` resolve it per scheme. Every backend honors it.
- `Error::Budget { scheme, kind }` and `BudgetKind` tell a capacity failure
  from a malformed symbol.
- Swift payload inspection: `Node::data()`, `NodeData` and typed payload enums
  (`Global`, `Accessor`, `LayoutCode`, ...), all `#[non_exhaustive]`.

### Changed

- **BREAKING**: `Demangler` is a struct carrying a `Budget`; `new()` and
  `Default` behave as before.
- **BREAKING**: Swift nodes are immutable `Rc<Node>` values: `Node::text()`
  returns `&str`, `Node::children()` returns `&[NodeRef]` and `Ast::root()`
  returns a `NodeRef`; the `Children` guard and `with_text` are removed.
- Backends keep no fixed limits outside `Budget`: list lengths, nesting and
  input-driven repeat counts are charged to input, work or nodes, and
  printers have no output caps.
- Grammars follow their specs, not a reference demangler's implementation
  limits: Swift prints builtin widths above 4096 and every generic parameter
  name (no `...` after 128), and Rust v0 decodes punycode names longer than
  128 chars.
- A `Selection` returns a candidate's budget error instead of
  `NoMatchingScheme`.
- Detection reuses the trees it parses, and the Itanium, MSVC and Go paths
  allocate less.

### Removed

- **BREAKING**: the fixed-limit constants `go::MAX_SUFFIXES`,
  `ada::MAX_SEGMENTS`, `ocaml::MAX_PATH_SEGMENTS`, `delphi::MAX_SCOPES`,
  `delphi::MAX_PARAMS`, the `kotlin_native::MAX_*` list caps,
  `fortran::MAX_DEPTH` and every backend's `MAX_OUTPUT_LEN`.

### Fixed

- Kotlin/Native names longer than 64 KiB are detected instead of passing
  through as plain text.
- `swift::print` applies the expansion gates, and Swift repeated
  substitutions and node copies are charged to the budget.
- Nested payloads (Swift legacy specializations, HP aCC literals) share the
  containing parse's budget and reject the symbol when it runs out instead of
  printing undemangled text.
- MSVC back-reference deduplication compares names of any depth.
- Swift accepts `fMq` preamble macro expansions, and rejects unknown layout
  letters and `Yj` codes outside `f|r|d|l`.

## [0.2.1] - 2026-11-25

### Added

- Staged single-symbol Criterion latency benchmarks for detection, backend
  parsing, full demangling, sink rendering and owned-string rendering.

### Changed

- Reuse the legacy C++/Swift tree parsed during detection for dispatch instead
  of parsing the symbol a second time, removing a full second parse from those
  paths.
- Replace the Itanium operator-name linear scan with a direct two-byte lookup,
  removing a per-name table scan while preserving every operator spelling.

### Fixed

- Reject oversized iterative Swift wrapper chains before building a graph that
  a rejected parse would have to tear down recursively.

## [0.2.0] - 2026-11-24

### Added

- Precise scheme variants: `CppItanium`, `CppMsvc`, `CppGnuV2`, `CppArm`,
  `CppEdg`, `CppHp`, `RustLegacy`, `RustV0`, `SwiftStable` and `SwiftLegacy`
  report the exact grammar or encoding that was decoded.
- Scheme and language selection: `Demangler::selection()` with a reusable `Copy`
  `Selection`, `Selector`, `allow`/`prefer` by scheme or language, and the
  `demangle_with_language(s)`/`demangle_with_schemes` entry points plus their
  byte twins.
- `Error::NoMatchingScheme` when every candidate allowed by a selection fails.

### Changed

- **Breaking:** `Language::Cxx` is renamed to `Language::Cpp`; the C++ group
  maps to the six precise C++ schemes.
- **Breaking:** the umbrella `Scheme::Cpp`, `Scheme::Rust` and `Scheme::Swift`
  variants are replaced by the precise variants above.
- Forced schemes and `Selection` are exact: a name parsed by another dialect or
  encoding returns `Error::InvalidSymbol(requested_scheme)` instead of being
  retagged. Only the detected path keeps the C++-then-Rust fallback.
- Detection stays prefix-first; legacy C++ and legacy Swift still require one
  bounded full parse before their scheme is known.
- **Breaking:** API naming consistency: `Demangler::demangle_to_string_with_encoding`
  is now `demangle_bytes_to_string_with_encoding`, `go::is_go_name` is
  `go::is_go`, and `Encoding::Cp1252` is `Encoding::Windows1252`.

## [0.1.0] - 2026-11-24

### Added

- Pure-Rust, `no_std` + `alloc` demangler with no runtime dependencies or
  C/C++ FFI.
- In-tree backends for C, C++ (Itanium, MSVC, GNU v2, ARM, EDG, HP aCC), Rust
  (legacy and v0), Swift (stable and legacy), Go, Objective-C, Kotlin/Native,
  D, Java JNI, Ada/GNAT, Fortran, Delphi/Object Pascal and OCaml.
- PE/COFF decorations and explicit Mach-O C name handling.
- Optional decoding of UTF-8, Latin-1, Windows-1252, MacRoman and EBCDIC CP037
  identifier escapes.
- `Demangler`, `Scheme`, `Language` and `Demangled` APIs, raw-byte entry points
  and explicit-scheme dispatch.
- Inspectable AST APIs and in-tree parsers/printers for every backend.
- A `demangle` CLI for arguments and line-oriented stdin.
- Per-backend Cargo features for smaller builds, with a default all-backend
  configuration.

### Changed

- `Demangled` renders through `core::fmt::Display`; C++ and D keep validated
  text, while Rust and Swift retain their parsed trees.
- `Demangled` is `!Send + !Sync` when it retains Rust or Swift `Rc`-owned trees;
  demangle again on the target thread instead of moving the value.

### Security

- Bounded input, depth, work, node and output budgets on untrusted symbols.
- Reversible `\xNN` escaping for invalid bytes and escaped control characters
  in identifier text.
- Adversarial recursive-bomb and oversized-input corpora in CI.

### Removed

- Runtime demangler dependencies and native FFI.
- Unreleased deprecation aliases; use the named scheme entry points.

[0.6.4]: https://github.com/polazarus/demangler/releases/tag/v0.6.4
[0.6.3]: https://github.com/polazarus/demangler/tree/v0.6.3
[0.6.2]: https://github.com/polazarus/demangler/releases/tag/v0.6.2
[0.6.1]: https://github.com/polazarus/demangler/releases/tag/v0.6.1
[0.6.0]: https://github.com/polazarus/demangler/releases/tag/v0.6.0
[0.5.1]: https://github.com/polazarus/demangler/releases/tag/v0.5.1
[0.5.0]: https://github.com/polazarus/demangler/releases/tag/v0.5.0
[0.4.0]: https://github.com/polazarus/demangler/releases/tag/v0.4.0
[0.3.1]: https://github.com/polazarus/demangler/releases/tag/v0.3.1
[0.3.0]: https://github.com/polazarus/demangler/releases/tag/v0.3.0
[0.2.1]: https://github.com/polazarus/demangler/releases/tag/v0.2.1
[0.2.0]: https://github.com/polazarus/demangler/releases/tag/v0.2.0
[0.1.0]: https://github.com/polazarus/demangler/releases/tag/v0.1.0
