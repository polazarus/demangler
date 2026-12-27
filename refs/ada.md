# Ada/GNAT references

GNAT does not use a C++-style mangling for Ada declarations. It builds an
*external name* from the fully-qualified Ada name by replacing every `.` with
`__` and lowercasing the identifier, then appends compiler suffixes for
protected operations, entry barriers and bodies, task bodies, elaboration
procedures and runtime helpers. The in-tree backend implements the user-level
spelling and the suffixes whose reading is unambiguous; everything else is
rejected rather than guessed.

No upstream source or compiler binary is vendored. The fixture is authored for
this repository, and GNU `c++filt -s gnat` is used only as a generation-time
oracle. The backend never invokes it.

## Toolchain snapshot

| Field | Value |
|-------|-------|
| Compiler | `GNAT 14.2.0` (`gcc (Debian 14.2.0-19) 14.2.0`) |
| Distribution | Debian `gnat-14` / `gnat-14-x86-64-linux-gnu` / `libgnat-14` `14.2.0-19` |
| Target | `x86_64-linux-gnu` |
| Oracle | `GNU c++filt (GNU Binutils for Debian) 2.44` |
| Retrieved | 2026-11-23 |
| License | Fixture: MIT OR Apache-2.0, same as this crate. GNAT/GCC and Binutils are used as installed tools, not redistributed. |

Upstream documentation used as behavioural reference (not vendored):

- GCC 14.2 `gcc/ada/exp_dbug.ads`, the GNAT external-name encoding:
  <https://gcc.gnu.org/git/?p=gcc.git;a=blob;f=gcc/ada/exp_dbug.ads;hb=refs/tags/releases/gcc-14.2.0>
- GNU Binutils `libiberty` Ada demangler (`cplus-dem.c`, `ada_demangle`),
  consulted read-only as an oracle implementation:
  <https://sourceware.org/git/?p=binutils-gdb.git;a=blob;f=libiberty/cplus-dem.c;hb=binutils-2_44>

The Debian packages do not carry upstream VCS revision metadata, so the
installed version string is the pin. The fixture and the curated corpus are
pinned by SHA256 below.

## Fixture

The fixture is a small Ada project authored for this repository. It covers a
root package, child and grandchild packages, protected operations, a protected
entry family, a generic package instance, a generic procedure instance,
elaboration procedures, a task type, a package-level task object, a record, an
enum and overloaded/local subprograms.

| File | SHA256 |
|------|--------|
| `refs/ada/fixture/ada_probe.ads` | `e80a31022ffb81328b083c3d4573eea327c5fd918b92fbd04e2dd87224449e60` |
| `refs/ada/fixture/ada_probe.adb` | `c3216a404ed05d808883e2807002439afe5c2cca71c5a745ac9b43cc0adc3aa8` |
| `refs/ada/fixture/ada_probe-child.ads` | `c3ecf63a25d940f66ddb52d40235d8b31574314602fd27d793db038218359ab7` |
| `refs/ada/fixture/ada_probe-child.adb` | `2890a157f0d5017ca3e4c5c1ef39ce04fab9c423aebfce0f1587d84b1cdd74eb` |
| `refs/ada/fixture/ada_probe-child-grandchild.ads` | `a4a87e58004e1735d25cb3dc9cec8a4088cd99fad9672fb6179683f4fcc67e8d` |
| `refs/ada/fixture/ada_probe-child-grandchild.adb` | `62676588c7552e91e19c75b77ceea8277cac9ae3dada72d425149f3776ae1564` |
| `refs/ada/fixture/main.adb` | `3c2138766de6fbd7ce3c72b41a30be34bfc8d2f811a2bdf1e9dada573bd6b3fc` |

## Extraction

```sh
refs/ada/extract-ada-symbols.sh > /tmp/ada-oracle.tsv
```

The script copies the fixture to a temporary directory, compiles it with
`gnatmake -c -q main.adb`, extracts defined global symbols with
`nm -g --defined-only`, sorts them with `LC_ALL=C sort -u`, and records
`c++filt -s gnat` output for each. It does not write into `refs/`.

The curated corpus is derived from that output by reviewing each symbol against
the documented contract. It is not regenerated automatically, because
`c++filt` is not the contract and several GNAT suffixes are deliberately
unsupported.

## Corpus

`refs/ada/corpus/gnat-14.2-linux-x86_64.tsv` is a tab-separated table:

```text
symbol<TAB>source<TAB>class<TAB>expected<TAB>oracle
```

- `source`: `generated` (from the fixture) or `hand` (hand-authored detection
  and suffix cases).
- `class`:
  - `exact`: `ada::parse` prints `expected`, and `c++filt` agrees.
  - `unsupported`: `ada::parse` must reject; `expected` is empty.
  - `oracle-gap`: `ada::parse` prints `expected`, but `c++filt` echoes the
    input or prints a `<...>` placeholder.
- `oracle`: recorded `c++filt -s gnat` output, for review only.

SHA256: `d2a45232a74db1cc20ce73b9c4513b1d6176d399d638c486deb8c1fd46dd3fb1`.

### Measured counts

| Source | Exact | Unsupported | Oracle gap | Total |
|--------|------:|------------:|-----------:|------:|
| Generated (GNAT 14.2 fixture) | 28 | 19 | 6 | 53 |
| Hand-authored | 23 | 27 | 6 | 56 |
| **Total** | **51** | **46** | **12** | **109** |

The generated exact names cover:

- root-package procedures and functions (`ada_probe__hello`,
  `ada_probe__add`, `ada_probe__alpha`, `ada_probe__beta`,
  `ada_probe__gamma`, `ada_probe__total`);
- child and grandchild packages (`ada_probe__child__do_child`,
  `ada_probe__child__child_value`,
  `ada_probe__child__grandchild__deep`,
  `ada_probe__child__grandchild__deep_value`);
- protected operations (`ada_probe__prot__setN`,
  `ada_probe__prot__setP`, `ada_probe__prot__getN`,
  `ada_probe__prot__getP`);
- protected entry barriers and entry bodies, including the entry family
  `Fam (Idx : Integer)` (`ada_probe__prot__wait_B7s`,
  `ada_probe__prot__wait_E6s`, `ada_probe__prot__fam_B9s`,
  `ada_probe__prot__fam_E8s`);
- the body procedure of the package-level task object
  (`ada_probe__singletonTKB`), next to the task object itself
  (`ada_probe__singleton`);
- a generic package instance (`ada_probe__int_gen__do_it`) and a generic
  procedure instance (`ada_probe__int_swap`);
- elaboration body and spec (`ada_probe___elabb`,
  `ada_probe___elabs`);
- an enum initialization helper whose `N` suffix is the same
  protected-operation suffix (`ada_probe__enumN`);
- the main subprogram (`_ada_main`) and a homonym (`ada_probe__over__2`).

The generated oracle gaps are the elaboration flags (`ada_probe_E`), the record
initialization procedure (`ada_probe__recIP`), `ada_probe___master` and
`ada_probe___chain`.

The generated unsupported names, by class:

| Class | Count | Examples |
|-------|------:|----------|
| Runtime/personality helpers | 3 | `DW.ref.__gnat_personality_v0` |
| Enum spec helper (`S`) | 1 | `ada_probe__enumS` |
| Protected-type descriptors | 6 | `ada_probe__protA`, `ada_probe__protVIP` |
| Protected-object elaboration helper (`_P<n>sIP`) | 1 | `ada_probe__P2sIP` |
| Task type body/type helpers (`E`, `TB`, `VIP`, `Z`) | 4 | `ada_probe__workerTB`, `ada_probe__workerZ` |
| Task object helpers (`T1`, `TKE`, `TKVIP`, `TKZ`) | 4 | `ada_probe__singletonTKE`, `ada_probe__singletonT1` |

The hand-authored exact cases add the detection-prefix families
(`ada__...`, `system__...`, `gnat__...`), protected `N`/`P` on a
high-confidence name, entry barrier and body suffixes (with and without a
family number), the task-body suffix, elaboration suffixes on those prefixes,
and one general `pkg__subp` name (`foo__bar`) that is valid through
`ada::parse` but is not auto-detected. The hand-authored unsupported cases
cover task suffixes, unknown uppercase suffixes, malformed `__` chains, a
protected-operation-plus-elaboration combination, malformed entry suffixes and
protected-type descriptors.

### Oracle gaps and disagreements

`c++filt -s gnat` cannot demangle the Mach-O platform-prefixed
high-confidence forms:

- `_ada__foo` -> `<_foo>`
- `__ada__foo` -> `<__ada__foo>`

The backend's documented contract prints `ada.foo` for both, so they are
classified `oracle-gap`, never `exact`.

The other gaps are names whose encoding GNAT's own sources document and
`c++filt` does not decode; see [Encodings](#encodings).

### Encodings

GNAT documents its external names in the comments of `exp_dbug.ads` (qualified
names, homonyms, operators, body nesting), `exp_tss.ads` (the subprograms made
for a type) and `bindgen.adb` (`_ada_`, `_E`), at
<https://github.com/gcc-mirror/gcc/tree/releases/gcc-14.2.0/gcc/ada> (GPL-3.0,
read on 2026-12-27, not vendored).

| Form | Meaning | Printed | `c++filt` |
|---|---|---|---|
| `_ada_<name>` | library subprogram | `<name>` | same |
| `<name>__<n>[_<n>...]` | homonym | `<name>` | same |
| `<name>X[bn]*` | inside a package body | `<name>` | same |
| `<name>.<n>` | local symbol (GCC) | `<name>` | same |
| `<scope>__O<op>` | operator | `<scope>."="` | same |
| `<scope>___assign` | assignment of a tagged type | `<scope>.":="` | same |
| `<task>TK__<name>` | declared in a task | `<task>.<name>` | same |
| `<type>DA`, `DF` | controlled operations | `<type>.Adjust`, `.Finalize` | same |
| `<type>SI`, `SO`, `SR`, `SW` | stream attributes | `<type>'Input`, `'Output`, `'Read`, `'Write` | same |
| `<type>___size`, `___alignment` | attributes of a tagged type | `<type>'Size`, `'Alignment` | same |
| `<type>DI` | controlled operation | `<type>.Initialize` | `<...>` |
| `<type>PI` | attribute | `<type>'Put_Image` | `<...>` |
| `<type>IP`, `IC`, `EQ`, `FD`, `RP`, `SA` | made by the compiler | `<type>'Init_Proc`, `'CPP_Init_Proc`, `'Composite_Equality`, `'Finalize_Address`, `'Rep_To_Pos`, `'Slice_Assign` | `<...>` |
| `<unit>_E` | elaboration flag | `<unit>'Elaborated` | `<...>` |
| `<scope>___<name>` | declared by the compiler | `<scope>._<name>` | `<...>` |
| `<name>.cold`, `.part.<n>`, `.isra.<n>`, `.constprop.<n>` | part or copy made by GCC | `<name> (.cold)` | `<...>` |

The text for a form that `c++filt` does not decode is this project's own. The
attribute-like names are those of the constants in `exp_tss.ads`; an Ada
program cannot use them. Only the `___<name>` that GNAT's `snames.ads` has are
accepted.

Checked against 109,000 names of GNAT-built Debian packages (GNAT, GNATcoll,
GtkAda, XML/Ada, Templates Parser, Log4ada): every name that `c++filt -s gnat`
decodes is decoded here with the same text, except that `c++filt` leaves out a
`.cold` or `.constprop.0` that follows some suffixes.

### Accepted generated suffixes

Two generated-subprogram suffixes are accepted because `c++filt -s gnat`
renders the entry or task name for them and GNAT 14.2 emits them for the
fixture:

| Form | Generated by | Backend |
|------|--------------|---------|
| `<entry>_B<digits>s` | entry barrier procedure | prints `<entry>` |
| `<entry>_E<digits>s` | entry body procedure | prints `<entry>` |
| `<task>TKB` | body procedure of a task object | prints `<task>` |

The digits in `_B<digits>s`/`_E<digits>s` are the entry's number (they are
absent for some entries: `pkg__prot__wait_Bs` is accepted, `pkg__prot__wait_B4`
is not). The backend does not interpret the number, so the barrier and the
body of one entry print the same name, exactly as `c++filt` does.

### Rejected classes the oracle cannot validate

Task-type bodies and runtime helpers (`TB`, `VIP`, `Z`, `T1`, `TKE`, `TKVIP`,
`TKZ`, `E`), protected-type descriptors (`A`, `F`, `VDF`, `VDI`, `VFD`, `VIP`),
the protected-object elaboration helper (`P<n>sIP`), enum spec helpers (`S`) and
objects with a serial number (`R195s`, `E37b`) stay rejected, because
`c++filt -s gnat` prints a `<...>` placeholder for every one of them and their
meaning depends on the entity:

| Symbol | `c++filt -s gnat` |
|--------|-------------------|
| `ada_probe__workerTB` | `<ada_probe__workerTB>` |
| `ada_probe__workerE` | `<ada_probe__workerE>` |
| `ada_probe__workerVIP` | `<ada_probe__workerVIP>` |
| `ada_probe__workerZ` | `<ada_probe__workerZ>` |
| `ada_probe__singletonT1` | `<ada_probe__singletonT1>` |
| `ada_probe__singletonTKE` | `<ada_probe__singletonTKE>` |
| `ada_probe__protA` | `<ada_probe__protA>` |
| `ada_probe__protVIP` | `<ada_probe__protVIP>` |
| `ada_probe__P2sIP` | `<ada_probe__P2sIP>` |
| `ada_probe__enumS` | `<ada_probe__enumS>` |

Without an oracle or a documented spelling for the generated entity, printing
one would be a guess, so these rows stay `unsupported`.

## Detection contract

Automatic detection is precision-only. `Scheme::detect` claims a name as Ada
when it starts with `ada__`, `_ada__`, `__ada__`, `system__` or `gnat__`
(including one or two Mach-O leading underscores for the `ada__` family). This
is a prefix prefilter: `ada::parse` still rejects unsupported bodies, so an
`ada__...TB` task helper is detected as Ada and then fails instead of being
guessed or silently passed through as C. General `pkg__subp` GNAT names are
valid through `ada::parse` but are indistinguishable from plain C, so they are
not claimed. This keeps `foo__bar` a C name and leaves legacy GNU v2 `a__b__Fc`
to the C++ backend.

## Refresh

1. Update the fixture sources under `refs/ada/fixture/`.
2. Run `refs/ada/extract-ada-symbols.sh > /tmp/ada-oracle.tsv`.
3. Review every symbol against the contract and update
   `refs/ada/corpus/gnat-14.2-linux-x86_64.tsv`.
4. Update the SHA256 values, counts and toolchain versions in this note.
5. Run `cargo test --all-features --test ada_corpus` and
   `cargo test --no-default-features --features ada`.
