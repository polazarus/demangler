# Validation strategy

The project treats a wrong demangling as worse than a rejection. Validation is
therefore organised around three rules:

1. **Exact output where there is a contract.** A corpus row either demangles to
   the pinned expected text or is explicitly classified as unsupported.
2. **No guessing.** An unrecognised production is rejected, never approximated
   or passed off as another language.
3. **Bounds are part of correctness.** Untrusted input must terminate inside
   the parser's input, depth, work, node and expansion limits; printers have
   no caps of their own.

The corpus floors only rise. A change that lowers a floor or turns an exact row
into a mismatch fails review.

## Test layers

| Layer | What it checks |
|---|---|
| Unit tests | Cursor, budgets, escaping, display contracts, individual productions. |
| Integration tests | Public text/byte APIs, exact forced schemes, scheme/language selection, scheme detection, COFF decoration, encoding. |
| Corpus tests | Pinned symbol/expected-output pairs from real toolchains and specifications. |
| Oracle tests | Comparison with `cpp_demangle`, `rustc-demangle`, `msvc-demangler` or `c++filt` where an independent implementation exists. |
| Robustness tests | Oversized, malformed and recursive inputs terminate without panic or unbounded output. |
| Adversarial corpora | Deterministic symbol bombs: deep nesting, exponential DAGs, long escapes, huge lengths. |
| Fuzzing | Names built from the grammar of each scheme, and raw bytes (`fuzz/`). |
| Build matrix | All features, no features, every language feature alone, `no_std` and bare metal. |

Corpus files live under `refs/`, which is excluded from the published crate.
Corpus tests skip with a message when `refs/` is unavailable, so a packaged
tarball runs the remaining suite.

## Fuzzing

`fuzz/` is a separate crate, run on demand with nightly Rust and `cargo-fuzz`:

```sh
cargo +nightly fuzz run --target x86_64-unknown-linux-gnu msvc
cd fuzz && cargo test --release --lib      # every grammar with a fixed seed, any Rust
```

| Target | Names |
|---|---|
| `rust_v0`, `swift`, `itanium`, `msvc`, `d`, `kotlin` | The scheme of that name. |
| `legacy_cpp` | GNU v2, ARM, EDG and HP C++. |
| `legacy_swift` | Swift before its stable ABI. |
| `small` | Legacy Rust, Objective-C, Go, JNI, Ada, Fortran, Delphi and OCaml. |
| `bytes` | Any bytes, for every scheme. |

All but the last write whole names from a grammar, with back references to places that
exist. Each name must give the same text from a new and a reused `Demangler`, never fail
to print, and never print more than `expansion_bytes`, or 32 times its length where that
budget does not apply. Rust names are also compared with `rustc-demangle`, and at most
one legacy C++ dialect may take a name. A finding becomes a unit test of its backend.

The `Fuzz` workflow runs each target for 20 minutes twice a week, or for a chosen time when
started by hand, and keeps its corpus between runs. A failed run has the input as an
artifact: `cargo +nightly fuzz fmt <target> <file>` shows it, and `fuzz run` replays it.

## Scheme and language selection

`Scheme` names the exact grammar/encoding and `Language` groups the schemes of
one source language, so selection has its own exactness rules:

- `demangle`/`demangle_bytes` return a precise scheme, and a detected C++
  candidate that fails may still be retagged `RustLegacy`/`RustV0` by the
  Rust fallback.
- `demangle_with_scheme` and `Selection` are exact: a result parsed by another
  dialect or encoding is `Error::Parse` for the requested scheme, never
  retagged, and the fallback does not run.
- One allowed candidate fails with `Error::Parse`; several allowed candidates
  that all fail return `NoMatchingScheme`.
- An empty `Selection` behaves exactly like `demangle`; `C` and `Unknown` are
  pass-through and do not parse; a feature-disabled scheme fails its candidate
  and the next candidate is tried.
- Preferred schemes run before the remaining allowed schemes, and `C`/`Unknown`
  run last unless they are explicitly preferred.

`tests/forced_scheme.rs` pins the forced-scheme and fallback rules; the scheme
unit tests pin the precise detection results (`_Z3foov` -> `CppItanium`,
`?x@@3HA` -> `CppMsvc`, `foo__Fiv` -> `CppGnuV2`, `__ct__3fooFv` -> `CppArm`,
`foo__Fi_v` -> `CppEdg`, `foo__XSP5_Fv` -> `CppHp`, `_RN…` -> `RustV0`,
`_ZN…17h…E` -> `RustLegacy`, `$s…` -> `SwiftStable`, `_TtSi` ->
`SwiftLegacy`). Selection only chooses which candidate is tried; it does not
change what a backend accepts, so the corpus floors in
[coverage](coverage.md) are unaffected.

## Corpus gates

The detailed grammar and counts are in [coverage](coverage.md). The main gates:

| Backend | Pinned evidence |
|---|---|
| C++ Itanium | 29,929/29,933 exact, zero wrong, zero printer refusals; four bare type manglings excluded by name. |
| C++ MSVC | 1,219 lit symbols, 975 exact against the pinned oracle with 122 documented spelling differences; 59,248 real PE exports read, 59,237 token-equivalent to the oracle and 11 where the oracle is wrong; zero parse/print errors; 533 names of exception tables. |
| C++ legacy | 1,610 GNU v2 pairs, 45 ARM, 14 EDG, 99 HP aCC rows (82 accepted, 17 documented rejections). |
| Rust | 115 upstream pairs plus 6,958 legacy/v0 symbols from Rust 1.75 and 1.100; zero wrong. |
| Swift | 524/524 stable, 248/248 legacy `_T`, 23,975/23,975 toolchain symbols. |
| Go | 79 compiler-object names, 3,326 binary names, 12,626 archive names; plus rejection and idempotence checks. |
| Objective-C | Apple/GNUstep metadata, method display forms, ELF/COFF ABI-2 names and 18,931 Mattermost app names. |
| Kotlin/Native | 8,917 toolchain symbols plus a 33-name hand corpus for the remaining markers. |
| D | 10,927 rows, 45 of them with nested `const` that `c++filt` drops, zero oracle gaps, two documented unsupported productions. |
| Java JNI | 42 JDK-generated rows, 16 hand rows, 35 rejections, 1,037 real native names. |
| Ada/GNAT | 51 exact, 46 unsupported, 12 oracle gaps; GNAT 14.2 fixture. |
| Fortran | 57 exact, 41 unsupported; gfortran 14.2 fixture. |
| Delphi | 113 exact, 30 unsupported; FPC 3.2.2 fixture. |
| OCaml | 9,843 accepted, 4 unsupported; OCaml 5.3.0 fixture and archives of 4.11.1, 4.13.1 and 5.3.0. |
| All | 4,298 names chosen from the packages of Debian and conda-forge (`refs/field.md`); for 2,609 of them another tool gives the same text. |
| PE/COFF | 58 symbols and 68 target-aware rows. |

Corpus provenance, pinned commits, retrieval dates and licenses are recorded in
`refs/<scheme>.md` and indexed by `refs/README.md`.

## Adversarial and robustness

`refs/adversarial/generate.py` produces deterministic stress corpora for every
backend. `tests/adversarial_corpus.rs` requires each input to:

- terminate within two seconds;
- not panic;
- emit at most 8 MiB.

The inputs include deep pointer/nesting chains, oversized names, repeated split
markers, malformed lengths, exponential back-reference expansions and invalid
UTF-8. A backend may reject the symbol; it may not loop, overflow the stack or
allocate without a bound.

The attack model is untrusted symbol text or bytes entering `Demangler` or a
backend `parse` entry point. ASTs assembled by callers are outside it:
the AST and node constructors are crate-private today, but a caller-built tree
is trusted and is not checked for cycles, missing children, budget overruns or
printer failure. A failing `fmt::Write` sink is also outside the model; the
crate only promises that parser-produced ASTs stay within their declared
budgets.

Focused robustness suites cover the language-specific risks:

- `swift_robustness.rs`, `objc_robustness.rs`,
  `kotlin_native_robustness.rs`, `new_backend_robustness.rs`;
- `robustness.rs` for the shared cursor/budget/escape layer.

## Parse-time expansion gates

Only the shared-DAG backends need a gate. Rust, Swift and C++ share reused
nodes, so expanded visits can grow faster than the AST; they compute the
expansion envelope in one pass over the finished tree: expanded visits (a shared
child counts once per reference), structural depth and a conservative rendered-byte
estimate. Rust and Swift reject a tree outside the resolved
`expansion_visits`/`expansion_bytes` at parse time, and neither printer keeps a
depth, visit or output cap, so `Display` is total for a parser-built AST except
for the sink. Each also rejects a tree deeper than its hard parse-depth
ceiling (512 for Rust, 128 for Swift): that is a parser-side stack bound
derived from the budget's hard caps, not a separate limit. C++ checks the same
expansion gates in the demangler dispatch before retaining the AST, with
conservative factors (depth up to the dialect's hard parse-depth ceiling, twice
that for MSVC's declarator walk, 4x visits, 256 bytes/node) because its printer
has declarator and template-resolution traversals beyond the structural tree.
The public `cpp::parse` makes the same check. An Itanium tree with template
parameters, or outside the estimate, is printed once into a sink instead: the
visits and bytes of that trial count against the same gates, because a template
parameter's text is known only when it is resolved. C++ printers
have no depth, visit or output caps; the demangler returns an AST only within
the resolved gates.

The envelope is computed from parser-built nodes. Caller-built ASTs and failing
`fmt::Write` sinks are outside this guarantee; see the crate threat model.
The `corpus_print_envelope_holds` unit tests compare the actual printer counters
with the model over the vendored Rust, Swift and C++ corpora, and assert that
every accepted row also fits the default gates.

Go, Objective-C, Kotlin/Native, JNI, Ada, Fortran, Delphi, OCaml and D build
owned trees with no shared nodes. Their printers visit each node once, so
output is linear in the AST and the parser's input/depth/work/node budgets
already bound it. Their printers have no output caps; `parse::LimitedWriter` is
test-only and is used only to assert test output bounds.

## C++ expansion gates

C++ printing has no caps. The demangler checks the retained AST against the
resolved `expansion_visits` and `expansion_bytes` before returning it, using
the dialect factors above, and rejects with a budget error when it does not
fit. Printer counters remain test-only diagnostics.
## Build and feature matrix

Required checks:

```sh
cargo test --all-features
cargo test --no-default-features
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo clippy --workspace --all-targets --no-default-features -- -D warnings
```

Each language, dialect and encoding feature is also tested alone:

```sh
for feature in rust swift go objc kotlin-native d jni ada fortran delphi \
               ocaml coff encoding cpp-itanium cpp-msvc cpp-gnu-v2; do
  cargo test --no-default-features --features "$feature"
done
```

Core-only and bare-metal builds prove the allocator-free path:

```sh
cargo build --lib --no-default-features
cargo build --lib --no-default-features --target thumbv7em-none-eabi
cargo build --release
```

`coff`, `fortran` and `ocaml` are allocator-free. `encoding` is optional and
alloc-gated. The full feature matrix and dependency policy are in
[features](features.md).

Optional exhaustive pairwise checks use
[`cargo-all-features`](feature-matrix.md):

```sh
cargo all-features check
```

That run is useful but not mandatory because it creates a large target
directory.

## Lints and documentation

`Cargo.toml` owns the lint policy. The required checks are clippy with
`-D warnings` for all features and for the core-only build, plus rustdoc with
`RUSTDOCFLAGS="-D warnings"`:

```sh
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --no-default-features
```

Public items require documentation (`missing_docs = "deny"`). Unsafe code is
not used; any future use needs a `// SAFETY:` explanation and explicit review.

Line and region coverage is measured on every CI run by the `Coverage` job
with `cargo llvm-cov --all-features`. The job summary shows the totals and the
per-file table; the `coverage-report` artifact holds `lcov.info` and an HTML
report, and `lcov.info` is uploaded to
[Codecov](https://app.codecov.io/gh/polazarus/demangler), whose checks are
informational (`codecov.yml`). Only library sources count: unit tests live in `tests.rs` and
`*_tests.rs` files and integration tests in `tests/`, and both are excluded by
filename. To reproduce locally:

```sh
cargo llvm-cov --all-features --ignore-filename-regex '(^|/)tests(/|\.rs$)|_tests\.rs$'
```

Coverage is not a gate. Corpus exactness and adversarial robustness are the
primary quality signals.

## Oracles and reference material

- Runtime dependencies: none.
- External demanglers are dev-dependencies or test-only tools.
- GPL reference implementations are consulted read-only and never vendored.
- Vendored reference material is pinned by commit SHA with provenance in
  `refs/`.
- A corpus is never fetched from a moving branch during a test or build.

## Known limits

- Some formats have no canonical demangler (Objective-C, JNI, Kotlin/Native,
  Delphi); their printed spelling is a documented project contract.
- Some legacy C++ dialects, schemes and encodings are intentionally unsupported
  and rejected; see [unsupported schemes](unsupported-schemes.md).
- Corpus tests require `refs/`; without it they skip rather than fail.
- Adversarial checks prove termination and bounded output, not semantic
  equivalence for every malformed input.
- There is no continuous integration configuration in the repository; the
  commands above are the release checklist.
