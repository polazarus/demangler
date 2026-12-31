# Usage

Library:

```rust
use demangler::{Demangler, Language, Scheme};

let demangler = Demangler::new();
let demangled = demangler.demangle("_ZN3Foo3barEv").unwrap();

assert_eq!(demangled.scheme(), Scheme::CppItanium);
assert_eq!(demangled.language(), Language::Cpp);
assert_eq!(demangled.to_string(), "Foo::bar()"); // allocates only here, in the caller

// Swift is demangled in-tree:
let swift = demangler.demangle("$s4main5helloSSyYaKF").unwrap();
assert_eq!(swift.to_string(), "main.hello() async throws -> Swift.String");

// Go names are classified and normalised in-tree:
let go = demangler.demangle("runtime.(*mLockProfile).captureStack").unwrap();
assert_eq!(go.scheme(), Scheme::Go);
assert_eq!(go.to_string(), "runtime.(*mLockProfile).captureStack");
assert_eq!(
    demangler
        .demangle("example.com/x/pkg%2ev1.Make")
        .unwrap()
        .to_string(),
    "example.com/x/pkg.v1.Make",
);

// Objective-C metadata and method display forms are rendered in-tree:
let objc = demangler.demangle("_OBJC_CLASS_$_NSString").unwrap();
assert_eq!(objc.scheme(), Scheme::ObjC);
assert_eq!(objc.to_string(), "Objective-C class NSString");
assert_eq!(
    demangler.demangle("-[Foo bar:baz:]").unwrap().to_string(),
    "-[Foo bar:baz:]",
);
```

Raw symbol bytes:

```rust
use demangler::Demangler;

let demangler = Demangler::new();
let raw = demangler.demangle_bytes(b"_ZN3Foo3barEv")?;
assert_eq!(raw.to_string(), "Foo::bar()");
```

Object-file symbol names are byte strings, not guaranteed UTF-8. `demangle`
takes `&str`; `demangle_bytes` accepts `&[u8]` and feeds every backend through
the raw-byte parser. Invalid UTF-8 in identifier text is retained and printed
as `\xNN`; a name that no backend recognizes is returned as escaped plain text
with `Scheme::Unknown`.

Explicit schemes (detection bypassed):

```rust
use demangler::{Demangler, Scheme};

let demangler = Demangler::new();

// Text form, matching `demangle`.
let ada = demangler.demangle_with_scheme(Scheme::Ada, "pkg__subp")?;
assert_eq!(ada.to_string(), "pkg.subp");

// Byte form, matching `demangle_bytes`.
let raw = demangler.demangle_with_scheme_bytes(Scheme::C, b"plain\xff")?;
assert_eq!(raw.to_string(), "plain\\xff");
```

`Scheme` names one exact grammar or encoding, so a forced scheme is exact: the
selected backend must accept the input, and the result reports that same
scheme. `CppMsvc` never demangles an Itanium name, and a forced scheme never
falls back to another language:

```rust
use demangler::{Demangler, Error, Scheme};

let demangler = Demangler::new();
let error = demangler
    .demangle_with_scheme(Scheme::CppMsvc, "_Z3foov")
    .unwrap_err();
assert!(matches!(error, Error::Parse { scheme: Scheme::CppMsvc, .. }));
```

`Scheme::C` and `Scheme::Unknown` are pass-through schemes and return the input
as text; they never parse. A scheme whose backend is not compiled into the
build fails with `Error::NotCompiled`.

## Languages and candidate lists

`Language` groups the schemes of one source language; `Scheme::language()` and
`Language::schemes()` are the exhaustive mapping between them. The group entry
points expand the language to its schemes:

```rust
use demangler::{Demangler, Language, Scheme};

let demangler = Demangler::new();

// Any C++ grammar; the precise scheme is reported on success.
let msvc = demangler.demangle_with_language(Language::Cpp, "?x@@3HA")?;
assert_eq!(msvc.scheme(), Scheme::CppMsvc);

// Ordered candidates: the first scheme that demangles wins.
let rust = demangler
    .selection()
    .prefer_schemes(&[Scheme::RustV0, Scheme::RustLegacy])
    .demangle("_RNvCs1234_4main4main")?;
assert_eq!(rust.scheme(), Scheme::RustV0);
```

`demangle_with_language` and a `Selection` try the allowed candidates in the
order given, each with the exact-scheme rules above. Errors:

- one allowed candidate fails: `Error::Parse { scheme, error }`, whose
  `ParseError` says why; `Error::budget_kind()` is `Some` when a parser limit
  rejected it;
- several allowed candidates all fail: `Error::NoMatchingScheme`, or the
  `Error::Parse` of one that exceeded its budget;
- no allowed candidate is compiled in: `Error::NotCompiled`;
- `Error::scheme()` is `None` for `NoMatchingScheme`.

The byte twins are `demangle_with_language_bytes` and
`Selection::demangle_bytes`.

## Reuse

Keep one `Demangler` for many symbols. It reuses the memory of dropped C++,
Rust, Swift, Kotlin/Native and D results, so once warm it demangles their symbols without
allocating, with three exceptions: some Itanium templates, to check that they
print; function names inside legacy Swift specializations; and Swift text that
needs escapes. The other languages have flat trees stored in the result, which
allocate only for a long list of parts. Results do not borrow it: they may be kept,
dropped in any order or on any thread, or outlive it. While more than a few are alive,
new ones are stored without spare memory.

Threads may share a `Demangler` or its clones. None waits for another: when the
memory is in use, a parse allocates its own. One `Demangler::new()` for each thread is
faster. Targets without atomic operations, such as Cortex-M0, have the same API and
allocate for every symbol.

## Selection

`Demangler::selection()` starts a reusable `Selection`. `allow` adds a
scheme or every scheme of a language; `prefer` also moves the expanded schemes
to the front:

```rust
use demangler::{Demangler, Language, Scheme};

// One exact grammar.
let msvc = Demangler::new()
    .selection()
    .allow(Scheme::CppMsvc)
    .demangle("?x@@3HA")?;
assert_eq!(msvc.scheme(), Scheme::CppMsvc);

// Any C++ grammar, preferring MSVC.
let preferred = Demangler::new()
    .selection()
    .allow(Language::Cpp)
    .prefer(Scheme::CppMsvc)
    .demangle("foo__Fiv")?;
assert_eq!(preferred.scheme(), Scheme::CppGnuV2);

// Language-level ambiguity: Go or C++, Go first.
let go_or_cpp = Demangler::new()
    .selection()
    .allow(Language::Go)
    .allow(Language::Cpp)
    .prefer(Language::Go)
    .demangle("fmt.Println")?;
assert_eq!(go_or_cpp.scheme(), Scheme::Go);
```

Selection semantics:

- an empty selection is exactly `Demangler::demangle`/`demangle_bytes`;
- `allow(Scheme)` adds one exact scheme; `allow(Language)` adds every scheme in
  the group; `allow_schemes`/`allow_languages` take slices;
- `prefer` adds the target and moves its schemes to the front; repeated calls
  keep call order; `prefer_schemes`/`prefer_languages` take slices;
- empty slices are no-ops and duplicate selectors are harmless;
- candidates are tried as preferred schemes in call order, then the remaining
  allowed schemes in stable detection order, with `C` and `Unknown` last;
- `prefer(Scheme::C)` or `prefer(Scheme::Unknown)` overrides that
  pass-through-last rule;
- every candidate uses the exact-scheme path, and COFF decorations are peeled
  once before the search;
- a feature-disabled scheme fails its candidate and the next one is tried;
- if the whole selection fails, the error is `Error::NoMatchingScheme`.

`Selection::demangle`/`demangle_bytes` are the text and byte entry points.

## Detected fallback

Only the detected path keeps the C++-then-Rust fallback: `demangle` and
`demangle_bytes` detect a precise scheme and, if a detected C++ candidate fails,
try the Rust parser and report `RustLegacy` or `RustV0` from the parsed
encoding. Forced schemes and `Selection` never retag a failed C++ parse as
Rust.

## Names, scopes and kinds

`Demangled::symbol()` answers the usual questions without a walk over the parsed
tree, in the same way for every scheme. It is `None` only for a name with no
parsed tree, such as a plain C one:

```rust
use demangler::{Demangler, SymbolKind};

let demangled = Demangler::new().demangle("_ZN3foo3Bar3bazEv")?;
let symbol = demangled.symbol().unwrap();
assert_eq!(symbol.kind(), SymbolKind::Function);
assert_eq!(symbol.name().unwrap().to_string(), "baz");

// Innermost first.
let scope: Vec<String> = symbol.scope().map(|name| name.to_string()).collect();
assert_eq!(scope, ["Bar", "foo"]);
```

It reports only what the mangling says:

- C++ does not tell a namespace from a class, so a scope is a list of names.
- Rust does not tell a function from a static: the kind is `Unspecified`. A
  method's scope is the path of its `Self` type; the trait is not reported.
- A legacy Rust symbol of a trait method keeps its whole `<T as Trait>` element
  as one name, as the mangling does.
- A Swift getter, setter or other accessor has the kind `Accessor` and the name
  of its property. A member of an extension has the extended type as its scope.
  A private or local name comes without its discriminator, an operator without
  `infix`, `prefix` or `postfix`.
- A Swift or D symbol the compiler made for another one (a witness table,
  metadata, an initializer) has the name of that one. When several layers apply,
  the outermost decides the kind; a specialization is still a function.
- A D thunk that adjusts `this` counts as the function it forwards to, as in the
  printed text. D prints a constructor as `this`, so that is its name. A
  template and the function of the same name in it are two names, as the
  mangling has them.
- Go, Ada, Fortran and OCaml do not tell a plain function from a variable: the
  kind is `Unspecified` unless the name says more, as a Go receiver or a GNAT
  protected-operation suffix does.
- A Go package path (`net/http`) is one name. A function literal is named as the
  compiler numbers it, `func1`, inside its function; `gowrap1`, `deferwrap1` and
  a method value (`-fm`) are thunks. A type that is not one named type, such as
  `[]int`, has no name.
- An Objective-C method's scope is its class, then its category if it has one.
  An instance variable's is its class.
- A Kotlin/Native accessor `<get-size>` is named `size` with the kind `Accessor`,
  and a bridge is a `Thunk` with the name of the function it forwards to. A
  constructor prints as `<init>`, so that is its name.
- A Delphi class constructor or destructor (`$createclass`) has the kind
  `Constructor` or `Destructor`. The mangling gives an ordinary constructor no
  mark, so it is a `Function`.
- A unit's or module's own initializers and markers (Ada elaboration, Delphi
  `init$`, OCaml `entry`, Kotlin `$init_global`) are `CompilerGenerated` and have
  the name of the unit or module.
- A vtable, type information, guard or thunk has the name and scope of the type
  or symbol it is about. Type information for `int` has no name.
- Names leave out generic arguments (`has_generic_args()` says there are some),
  a conversion operator's target type and a lambda's parameters.

`Name::as_str()` borrows a name that is one piece of text and is `None` for one
that has to be assembled, such as `~Foo`; `Display` writes them all. Nothing is
cached, so each call walks the tree again.

## Parsed trees

Every backend keeps its parsed tree. `Demangled::ast()` borrows it as an
`AstRef`, one variant per backend module, and `as_cpp()`, `as_rust()`,
`as_swift()`, ... return one backend's tree directly. Plain C, unknown and
pass-through names have no tree (`None`). `AstRef` is `#[non_exhaustive]`, so
a `match` keeps a wildcard arm.

```rust
use demangler::{AstRef, Demangler, Scheme};

let demangled = Demangler::new().demangle("_ZN3foo3barEv")?;
if let Some(AstRef::Cpp(ast)) = demangled.ast() {
    assert_eq!(ast.scheme(), Scheme::CppItanium);
    let _root = ast.root();
}
assert!(demangled.as_rust().is_none());
```

All trees are read in the same way. `root()` gives a
`NodeRef`, a small `Copy` handle with `kind()`, `text()`, `data()`, `children()`,
`child(index)`, `child_count()` and `is_leaf()`. Each language has its own `Kind`,
which documents the children of each node. `text()` is a `str` in C++ and Swift,
and bytes elsewhere, as the symbol spells them:

```rust
use demangler::{Budget, d};

let ast = d::parse(b"_D3foo3barFiZv", Budget::default())?;
let function = ast.root().children().last().unwrap();
assert_eq!(function.kind(), d::Kind::Function);
assert_eq!(function.child(0).unwrap().text(), Some(&b"bar"[..]));
assert_eq!(function.child(1).unwrap().kind(), d::Kind::Parameter);
```

The `Node` trait has what these handles share, so one function can walk every
language's tree. C++, Rust and Swift trees store a repeated part once, and a walk
visits it each time: bound a walk of symbols you do not trust.

```rust
use demangler::{Budget, Node, d, jni};

fn print<'t>(node: impl Node<'t>, depth: usize) {
    let text = node.text_bytes().map(String::from_utf8_lossy);
    println!("{:depth$}{:?} {text:?}", "", node.kind());
    for child in node.children() {
        print(child, depth + 2);
    }
}

print(d::parse(b"_D3foo3barFiZv", Budget::default())?.root(), 0);
print(jni::parse(b"Java_a_B_run__I", Budget::default())?.root(), 0);
```

The backend modules parse raw bytes directly, without detection:
`demangler::cpp::parse(b"_Z1fv", Budget::default())` returns the same `cpp::Ast`.
Every backend `parse` takes a `Budget`, resolved and clamped exactly as on a
`Demangler`, and returns the crate's one `ParseError`: a `ParseErrorKind`
(`NotThisScheme`, `UnexpectedEnd`, `Invalid`, `Unsupported` or
`Budget(BudgetKind)`) plus the byte offset where parsing stopped; a rejection
of the whole symbol, such as a missing prefix or the input budget, has none.
Every
backend `Ast` reports its `scheme()` and prints through `Display`.

`{:#}` asks for a backend's compact form where it has one. Only Rust has one:
it omits the crate hash (`main::main::h0123456789abcdef` prints as
`main::main`) and the types of constants (`3usize` prints as `3`). `without_hash` omits
the hash only. Every other backend prints the same text for `{}` and `{:#}`.

## Budgets

Every backend bounds untrusted input with compiled-in limits. `Budget` carries
caller overrides for those parser limits — input bytes, nesting depth, work
units and allocated nodes. `None` keeps the compiled-in default, and a value is
clamped to the scheme's hard cap:

```rust
use demangler::{Budget, Demangler, Limit, Scheme};

let demangler = Demangler::with_budget(Budget::new().with_input_bytes(8 * 1024));
let effective = demangler.effective_budget(Scheme::CppItanium);

assert_eq!(effective.input_bytes, Some(Limit::Bounded(8 * 1024)));
assert_eq!(
    Scheme::CppItanium.default_budget().input_bytes,
    Some(Limit::Bounded(64 * 1024))
);
```

`Scheme::default_budget` reports the compiled-in values, `Scheme::hard_budget`
the provisional ceiling an override may reach, and
`Demangler::effective_budget` resolves the demangler's budget for one scheme;
all three return an `EffectiveBudget`. Every dimension is a `usize`. `0` rejects at a
bounded dimension; a dimension a backend does not have or does not cap ignores
the override. A dimension the backend has but does not cap reports
`Limit::Unbounded`.

The Rust, Swift, C++, flat-grammar (Ada, Fortran, Delphi, OCaml), Go,
Objective-C, Kotlin/Native, JNI and D backends enforce the resolved overrides.
The flat-grammar schemes have no depth or node dimension, Go, Kotlin/Native and
JNI have no node dimension, and Objective-C's grammar has a single bracket
level, which is both its default and its ceiling. Input and work are always
independent: raising the input limit alone keeps the default work allowance, so
raise `work` too when a long symbol needs more than the default scan. The D
node allowance is independent in the same way: raising the input alone keeps
the default node count.

The hard caps are per backend. Input is 16 MiB and work is 64M units. Depth is
1024 for the recursive and counter-based grammars, except where a backend's
grammar or representation is tighter: rustc v0 keeps a checkpoint per input byte
(1 MiB input), the C++ and Swift print envelopes bound the nesting their
parsers accept, and Objective-C has one bracket level.

Two further dimensions, `expansion_visits` and `expansion_bytes`, are parse-time
expansion gates for the schemes whose spelling can expand: the shared-DAG
backends (Rust, Swift and C++), where one parsed node is rendered once per
reference, and D, whose back references and modifiers re-expand earlier input.
They bound the expansion of an accepted AST, not the bytes a printer writes, so
no printer cap and no `Display` behaviour depends on them. The linear backends
(Go, Objective-C, Kotlin/Native, JNI, Ada, Fortran, Delphi and OCaml) print each
node once, so they have no expansion gate and report `None` for both. The gates
resolve and clamp like the parser dimensions, and the defaults are 4M visits and
1 MiB for Rust, 131,072 visits and 1 MiB for Swift, 262,144 visits and 1 MiB for
Itanium and MSVC, 65,536 visits and 1 MiB for the legacy C++ dialects, and
262,144 visits and 262,144 bytes for D. The shared-DAG visit ceiling is 16M and
the D ceiling is 1M; the byte ceiling is 64 MiB. Every expanding backend
enforces them at parse time, including output it renders while parsing (Swift
legacy specialization payloads, HP aCC literal arguments) and output that grows
with a count read from the input (Swift generic parameter names).

No backend keeps a fixed limit outside these dimensions. List lengths
(segments, parameters, tuple elements, suffixes) are bounded by the input, work
or node budget, nested re-parses share the containing parse's budget, and
repeat counts read from the input are charged as work.

Printing is not a budget: no `Budget` field configures a printer. A shared-DAG
backend rejects a tree the parser accepts but the printer cannot render within
its fixed parse-time envelope, instead of printing it partially. A linear
printer (the flat-grammar backends, Go, Objective-C, Kotlin/Native, JNI and D)
walks each owned node once, so its parser budgets already bound the output and
it has no output cap. A D spelling is not linear in the input (an `immutable`
modifier prints ten bytes and a back reference re-parses an earlier part of the
symbol), so the D parser charges that expansion to the expansion gates.

`Scheme::detect` keeps the compiled-in budget. A `Demangler` runs a
budget-aware detection pass: parse-based prefilters try the configured limits
first, and fall back to the defaults only for classification when that parse
fails, so a too-small budget cannot silently turn a known scheme into plain C.
The dispatch then re-parses any retained tree under the configured budget, so
enforcement is exact.

## `no_std` callers

```rust
use core::fmt::Write;
use demangler::Demangler;

let demangler = Demangler::new();
let mut out = MyFixedBuffer::new();
let _ = write!(out, "{}", demangler.demangle("_ZN3Foo3barEv")?);
```

Parts of the text, to color or select them:

```rust
use demangler::{Demangler, Role};

let demangled = Demangler::new().demangle("_ZN3foo3barEi")?;
demangled.write_parts(&mut |role, text| {
    match role {
        Role::Name => print!("**{text}**"),
        _ => print!("{text}"),
    }
    Ok(())
})?;
// foo::**bar**(int)
```

The parts together are exactly the text of `Display`.

`without_parameters` prints a function as its name alone, with its template arguments but
no parameters, result, qualifiers or compiler suffix, like `c++filt -p`:

```rust
let demangled = Demangler::new().demangle("_ZNK3Foo3barEi")?;
assert_eq!(demangled.to_string(), "Foo::bar(int) const");
assert_eq!(demangled.without_parameters().to_string(), "Foo::bar");
```

## CLI

The `demangler` command is in its own crate,
[`demangler-cli`](../demangler-cli/README.md): `cargo install demangler-cli`, or a program
ready to run from the [releases](https://github.com/polazarus/demangler/releases).

```sh
# names
demangler "_ZN3Foo3barEv"

# from stdin, one per line
cat symbols.txt | demangler

# from stdin, each ending with NUL, and so is the output
demangler -0 < symbols.bin

# every name in any text
nm app | demangler filter

# what each piece of a name means
demangler explain "_ZN3Foo3barEv"

# only some languages or schemes, and no parameters
nm app | demangler filter --scheme=c++,rust -p
```
