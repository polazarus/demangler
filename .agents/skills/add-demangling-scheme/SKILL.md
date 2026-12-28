---
name: add-demangling-scheme
description: Add, validate, and document a new demangling scheme or symbol decoration in the demangle crate. Use when adding a language/ABI backend, a new Scheme/Language variant, or an orthogonal platform decoration such as COFF.
---

# Add a demangling scheme

Use this skill for a new language/ABI backend, a new symbol decoration, or a
new public `Scheme`/`Language` interpretation. `AGENTS.md` is authoritative;
this skill is the executable checklist derived from it.

Do not use this skill for:
- fixing an existing parser or printer (use the backend's tests directly);
- adding a new corpus to an existing scheme (follow `refs/<scheme>.md`);
- adding a runtime demangler dependency (forbidden).

## 0. Settle the contract first

Write a short transient plan in `.plans/<scheme>.md` and answer:

1. **Is this a language scheme or an orthogonal decoration?**
   - Language/ABI: add `Scheme` + `Language` variants and a dispatch arm.
   - Decoration: keep the underlying `Scheme`, add metadata and an accessor.
     Follow the COFF precedent: `Scheme::C`/`Cpp` stays, and
     `Demangled::coff_decoration()` carries the decoration.
2. **What is the exact input grammar?** Pin the specification URL and the
   grammar subset you will claim. Do not implement “looks like”.
3. **What is the canonical output?** If there is no standard demangler,
   document a project contract with input/output examples.
4. **What is the evidence?** Identify:
   - a permissively licensed corpus or generated binaries;
   - a generation-time oracle, if one exists;
   - the license and provenance of every source and tool.
5. **What will be rejected?** List unsupported productions up front. A clean
   rejection is acceptable; a guessed demangling is not.

Hard invariants:

- raw bytes (`&[u8]`) parser, no UTF-8 precondition;
- `no_std` + `alloc` for language backends; decorations may be alloc-free;
- bounded input, depth, work and node budgets, exposed as defaults and hard
  caps through `Scheme::default_budget`/`Scheme::hard_budget` and configurable
  through `Demangler`/`Selection`;
- invalid identifier bytes escaped reversibly as `\xNN`;
- no partial output, no panics, no unbounded recursion;
- zero wrong output; corpus floors only rise, never fall.
- printing is not a budget: a shared-DAG printer needs a parse-time envelope; a
  linear printer is bounded by its parser budgets and gets no print fields.

## 1. Scaffold

Keep the scaffold in one commit so feature subsets compile before the parser
lands.

### Cargo

- Add a narrow feature that enables the internal `_any` (`d = ["_any"]`; a C++ dialect
  enables `_cpp`), and add it to `default` if the crate's default policy includes every
  backend. `#[cfg(feature = "_any")]` stands for "any backend": never list them all.
- Use an umbrella feature only when several dialects belong together.
- `coff`-style decorations must not require `alloc`; verify the allocator gate.

### Crate root

`src/lib.rs`:

- declare `pub mod <scheme>;` behind the feature;
- add the feature to `extern crate alloc` **only** if the backend uses
  `alloc`;
- use the shared parser layer in `src/parse/` (see §3) and add the feature to
  the `many0` gate in `src/parse/mod.rs` and `src/parse/combinator.rs` if the
  parser needs it;
- extend the supported-language docs.

### Public result and dispatch

- Add `Language::<Name>` and `Scheme::<Name>` variants if this is a language.
  Append variants; adding a non-`#[non_exhaustive]` enum variant is a breaking
  change, so use `feat!` and a `BREAKING CHANGE:` changelog note.
- Add `Language::as_str`, `Scheme::language`, `Demangled::Text` variant and
  constructor.
- Add arms for `Scheme::default_budget` and `Scheme::hard_budget` in
  `src/budget/mod.rs`. The defaults must mirror the backend constants exactly; the
  hard cap bounds any override. Add a `#[cfg(feature = "<scheme>")]` test that
  pins the mirror.
- Add a `Scheme::detect` and `Scheme::detect_bytes` check, and a
  `Demangler::demangle_bytes` arm. The forced-scheme entry points
  `Demangler::demangle_with_scheme_bytes` (bytes) and
  `Demangler::demangle_with_scheme` (text, forwards to the byte form) dispatch
  through the same private helper, so a new backend needs exactly one dispatch
  arm and no separate forced path.
- For a decoration, add the metadata field/accessor instead of a `Scheme`
  variant; apply it by consuming the inner `Demangled`; decorations ignore the
  parser budget.
- Route configured parses through the same private helper that already takes
  `Demangler::effective_budget(scheme)`; the forced-scheme, `Selection` and
  detected paths must all pass it.

### Backend API

Follow the existing shape:

```rust
pub struct Ast<'a> { /* retained parse */ }
pub enum ParseError { Invalid, RecursedTooDeep, BudgetExceeded }
pub fn parse(symbol: &str) -> Result<Ast<'_>, ParseError>;
pub(crate) fn parse_bytes(symbol: &[u8]) -> Result<Ast<'_>, ParseError>;
pub(crate) fn parse_bytes_with_budget(
    symbol: &[u8],
    budget: EffectiveBudget,
) -> Result<Ast<'_>, ParseError>;
pub fn is_<scheme>(symbol: &[u8]) -> bool;
```

`parse` and `parse_bytes` keep the compiled-in defaults. Do not add a public
per-backend `parse_with_budget` unless that is a deliberate API decision; callers
configure a `Demangler` or `Selection`. `parse_bytes_with_budget` resolves and
clamps the parser dimensions the backend has, then threads them through the
backend's own depth/work/node accounting. Keep the `MAX_*` constants as
documented defaults.

`Display` must be total for anything `parse` accepts, except for a failing
`fmt::Write` sink. Decide the printer shape explicitly:

- **linear** (each owned node visited once): no parse-time envelope. A fixed
  output cap may stay as a defensive backstop; if it is reachable for a
  parser-built AST, enlarge/remove it rather than adding AST print counters.
- **shared DAG** (reused `Rc`/back-reference nodes): compute expanded visits,
  depth and conservative output bytes while building nodes and reject an AST
  outside the fixed printer caps (see Rust, Swift and C++).

## 2. Detection

Detection is a precision problem, not a recall problem.

- Claim only after a full parse, unless the prefix uniquely identifies the
  scheme (`_R`, `_Z`, `?`, `$s`, explicit `k*:`).
- Put checks in the correct order:
  - decorations on raw input before GNU `@`/`@@` and ThinLTO stripping;
  - D before Itanium/legacy;
  - JNI before legacy C++ (long names contain `__`);
  - Objective-C/Kotlin before Go where dotted metadata can collide;
  - high-confidence Ada prefixes only; general `pkg__subp` stays C.
- Add all four tests:
  1. a positive symbol is detected;
  2. a malformed member is rejected;
  3. a nearby C/legacy name is **not** stolen;
  4. with the new feature disabled, the same symbol is not claimed.
- Test both `detect` and `detect_bytes`; keep UTF-8 and raw-byte behavior
  aligned.
- Test `Demangler::demangle_bytes` end to end, including scheme/language and
  invalid UTF-8 where the grammar allows it.
- Test the forced-scheme path in `tests/forced_scheme.rs` for both entry
  points: `demangle_with_scheme` and `demangle_with_scheme_bytes` must return
  the same `Demangled`, a malformed member must still be rejected, and the
  disabled-feature build must reject the scheme through both forms. Add the
  new symbol to `forced_text_cases` so the text/byte equivalence test covers
  it.

## 3. Implement safely

### Shared parser layer (`src/parse/`)

All byte-native backends parse through the same private layer; reuse it
instead of copying a cursor:

- `Cursor` reads a bounded `&[u8]`, tracks offsets/spans and restores position
  and depth through `Checkpoint`;
- `Limits`/`State` charge the input, depth, work and node budgets, and
  `Cursor::depth_limit` reports the resolved depth to a grammar that counts
  nesting in its own scan (balanced groups, brackets, array dimensions)
  instead of calling `enter`/`leave`;
- `Escape`/`write_escaped` render identifier or payload bytes reversibly
  (`\\` and `\xNN`);
- `Parser` plus `tag`, `decimal_length` and `many0` express the remaining
  shared productions and backtracking; `FailMode` distinguishes retryable from
  committed failures.

Parse from `&[u8]` through that cursor, or a cursor with equivalent
accounting, then budget every untrusted parser axis explicitly:

- input cap: usually 64 KiB as the default and a per-backend hard cap
  (the generic ceiling is 16 MiB; rustc v0 uses 1 MiB for memory reasons);
- depth cap for every recursive production, with a hard cap justified by stack
  measurements rather than only the generic 1024;
- work cap for quadratic/back-reference rescans;
- node cap for AST construction;
- no output/print field in `Budget`. A linear printer may keep a fixed output
  cap as a backstop; a shared-DAG printer needs an envelope instead.

`work`, `nodes`, `depth` and `input` must be read from the resolved
`EffectiveBudget`; do not branch on whether an override was set. An unset
dimension resolves to the backend default, and an override is `min(value, hard
cap)`. `0` rejects at a bounded dimension; absent or unbounded dimensions ignore the
override.

Also:

- never use recursion without `enter`/`leave` or an explicit depth check;
  prefer an iterative loop for tail recursion;
- use `Cow`/borrowed text for identifiers; only reconstruct when required;
- reject unknown productions; do not emit opaque/lossy nodes;
- keep `Drop` safe for deep ASTs: cap depth or make the drop iterative;
- add unit tests for malformed, truncated, over-budget and adversarial input.

The shared layer is stable: keep its module docs accurate, add a unit test for
every new primitive, and never add a module-wide `#![allow(dead_code)]`. The
core-only `--no-default-features` build has one narrow `cfg_attr` allowance,
and primitives used only by `src/parse/tests.rs` carry a per-item allowance
with a comment.

## 4. Build the evidence

Create `refs/<scheme>.md` and `refs/<scheme>/`:

- upstream URL, pinned commit/tag or package version, retrieval date, license;
- exact generation/extraction commands;
- SHA256 for vendored fixtures/corpora;
- a measured category breakdown;
- a refresh procedure.

Vendor only what is permissively licensed:

- symbol names and generated expected text are facts and may be stored;
- compiler binaries, JDK/GNAT/LLVM trees and GPL/LGPL test suites are not
  vendored;
- libiberty is read-only behavioural reference; never copy its test suite.

Corpus tests:

- use `#![cfg(feature = "<scheme>")]`;
- read corpora with `env!("CARGO_MANIFEST_DIR")`;
- **skip gracefully** when `refs/` is absent (the published tarball excludes
  it);
- pin measured exact counts and category coverage, not a loose `>= 500`;
- classify every row as `exact`, `documented-unsupported` or `oracle-gap`;
- never count an oracle echo (`output == input`) or `<...>` placeholder as
  exact;
- assert zero wrong output and require unsupported forms to be rejected.

Add adversarial inputs:

- `refs/adversarial/<scheme>.txt` (generated by
  `refs/adversarial/generate.py`);
- add the file to `tests/adversarial_corpus.rs` `CORPORA`;
- cover deep nesting, back-reference expansion, oversized length prefixes,
  truncation and output-expansion bombs.

## 5. Documentation

Update every surface in the same change:

- `README.md`: keep it a short overview; add only the new language to the
  supported-language sentence.
- `docs/languages.md`: language/compiler matrix and dialect notes.
- `docs/coverage.md`: per-backend forms, measured counts and gaps.
- `docs/validation.md`: validation strategy if the new corpus adds a gate.
- `src/lib.rs`: supported-language docs and feature notes.
- `src/result.rs`: `Demangled` docs if a new retained representation exists.
- `AGENTS.md`: an invariant only if the scheme changes one (detection order,
  precision-only detection, a dev-only oracle), the backend list in Layout,
  and the per-feature verification list.
- `docs/unsupported-schemes.md`: remove the implemented scheme, move its
  remaining gaps to a documented-unsupported section, and update decoration
  rows.
- `refs/README.md`: index row.
- `CHANGELOG.md`: short imperative entries under `[Unreleased]`; mark breaking
  enum/API additions.
- Module docs: supported forms, canonical output, detection, budgets
  (defaults, hard caps, linear vs shared-DAG printing), gaps.
- `src/budget/mod.rs`: the two per-scheme tables and the staged-migration docs.

Do not leave “implemented in this batch” headings or stale “not implemented”
rows.

## 6. Validate the whole matrix

Run from the repository root:

```sh
cargo test --all-features
cargo test --no-default-features
cargo test --no-default-features --features <scheme>
cargo clippy --workspace --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --all-features
cargo build --lib --no-default-features
cargo build --lib --no-default-features --features <scheme>
cargo build --lib --no-default-features --features <scheme> --target thumbv7em-none-eabi
cargo build --release
```

Also:

- run each existing feature alone to catch detection/feature-gate regressions;
- run the corpus test with and without `refs/` (use a scratch copy or rename
  `refs/` temporarily; restore it afterwards);
- `rustfmt --check` only the files you changed (the repo may have pre-existing
  formatting diffs);
- `git diff --check`;
- inspect the adversarial harness with the new corpus;
- confirm the D-like output-expansion case cannot panic through
  `Demangler::demangle(...).to_string()`;
- budget tests: default parity with the public `parse`, each dimension lowered
  just below the needed value, raised within its hard cap, over-hard clamping,
  and the same rejection through `Demangler`, `Selection` and the forced-scheme
  path;
- for a linear printer, assert the output cap is unreachable for parser-built
  ASTs or remove it; for a shared-DAG printer, run the differential envelope
  test.

## 7. Commit and clean up

- Use Conventional Commits, e.g. `feat(<scope>): add <scheme> demangling`,
  `test(<scope>): add <scheme> corpus`, `docs: document <scheme>`.
- One logical unit per commit; keep shared integration separate from the
  backend.
- Remove the `.plans/<scheme>.md` file when the work is complete; do not commit
  `.plans/`.
- Do not push, tag, or open a PR unless asked.

## Acceptance checklist

- [ ] Feature builds alone, with defaults, and without defaults.
- [ ] `coff`-style decorations remain alloc-free.
- [ ] Full-parse detection; no prefix-only claims.
- [ ] Positive, malformed, non-stealing and feature-disabled tests.
- [ ] Raw-byte and invalid-UTF-8 behavior tested.
- [ ] Input/depth/work/node budgets enforced and tested.
- [ ] `Scheme::default_budget`/`hard_budget` arms mirror the constants and are
      pinned by tests.
- [ ] `Demangler`/`Selection`/forced-scheme paths pass the effective budget.
- [ ] Printer shape declared; shared-DAG envelope or linear-printer proof.
- [ ] Printer totality proven (linear) or envelope enforced (shared DAG).
- [ ] Pinned corpus with provenance and zero wrong output.
- [ ] Corpus tests skip when `refs/` is absent.
- [ ] Adversarial corpus and harness updated.
- [ ] README, crate docs, AGENTS, docs, refs index, CHANGELOG updated.
- [ ] Full validation matrix green.
- [ ] Plan removed; no dead branches/worktrees left behind.
