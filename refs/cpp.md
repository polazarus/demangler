# C++ references

This snapshot covers the C++ mangling schemes the crate supports: the Itanium
C++ ABI (GCC/Clang), Microsoft Visual C++, and the legacy cfront-derived
dialects (GNU v2, ARM, EDG and HP aCC).

It is **reference material only**. The crate does not depend on `refs/` at
build time; tests may read it and must skip when the directory is absent.

## Vendored snapshot

| Field | Value |
|-------|-------|
| Upstream repo | <https://github.com/llvm/llvm-project> |
| Pinned commit | `33d006002a464a75b11b080be21aca55f622e3b3` |
| Retrieved | 2026-11-20 |
| License | Apache-2.0 WITH LLVM-exception (`refs/cpp/LICENSE.txt`) |

| Directory | Upstream path | Contents |
|-----------|---------------|----------|
| `refs/cpp/itanium/` | `libcxxabi/test/` and `llvm/unittests/Demangle/` | Itanium demangler corpus and unit test |
| `refs/cpp/msvc/` | `llvm/test/Demangle/` and `llvm/unittests/Demangle/` | MSVC demangler lit tests and unit test |
| `refs/cpp/LICENSE.txt` | `LICENSE.TXT` | LLVM project license |

### Itanium corpus

| File | Upstream path | Size | SHA256 |
|------|---------------|------|--------|
| `refs/cpp/itanium/DemangleTestCases.inc` | `libcxxabi/test/DemangleTestCases.inc` | 5,247,598 B, 29,933 pairs | `d37e20fbaa94203fac90c5a0dc6edb32eb40592ba98677f4fb871ac8db8f0b9e` |
| `refs/cpp/itanium/ItaniumDemangleTest.cpp` | `llvm/unittests/Demangle/ItaniumDemangleTest.cpp` | 3,553 B | `2996701fa63deb2bce60bb40e6e08dffe7142bb1dae851dbf4cf6da90a3067b0` |

`DemangleTestCases.inc` is the libc++abi test corpus: one
`{"<mangled>", "<expected>"}` pair per line, with comments and blank lines.
It is the closest thing to an official Itanium demangler conformance corpus.
It includes compiler/runtime extensions such as `__alloc_token_` and
pointer-authentication manglings, so it also pins pass-through behaviour.
One row keeps a ThinLTO `.llvm.<hex>` ending, which LLVM prints as a clone
suffix; `cpp::parse` strips it as a linker suffix, and
`tests/cpp_text_corpus.rs` lists the row as a documented divergence.

### MSVC corpus

| File | Upstream path | Size |
|------|---------------|------|
| `refs/cpp/msvc/MicrosoftDemangleTest.cpp` | `llvm/unittests/Demangle/MicrosoftDemangleTest.cpp` | 18,739 B |
| `refs/cpp/msvc/*.test` | `llvm/test/Demangle/*.test` | 27 files, includes `ms-basic`, `ms-mangle`, `ms-templates`, `ms-thunks`, `invalid-manglings`, `warn-trailing` |

The lit tests use `llvm-undname` with `; CHECK:` expectations. They cover
`?`-prefixed names, x86/x64/ARM conventions, RTTI, thunks, templates,
back-references, C++11/14/17/20 features, MD5 names, pointer authentication,
string literals, and malformed-input diagnostics. A `; CHECK:` line is a
substring match, so it does not pin text that precedes the matched fragment,
such as a leading access specifier.

`tests/cpp_msvc_corpus.rs` measures 1,219 valid lit symbols against
`msvc-demangler` 0.11: 975 are byte-identical, 122 are documented spelling
differences where the printer follows the lit text, 122 have no reference
because the oracle rejects them, and none fail to render. Two productions are
verified against the lit text alone, because the oracle rejects every symbol
that carries them: the `$F`/`$G`/`$H`/`$I`/`$J` pointer-to-member template
arguments (`ms-templates-memptrs.test`, `ms-templates-memptrs-2.test`,
`ms-cxx14.test`, `ms-auto-templates.test`) and the `??__E`/`??__F` dynamic
initializer signature of a static data member (`ms-operators.test`).

### Real binary export corpora

The lit tests are synthetic. These additional corpora are export tables dumped
from real, stripped Microsoft-built DLLs in the pinned PyTorch 2.5.1 Windows
wheel:

| File | Source DLL | Symbols | SHA256 |
|------|------------|---------|--------|
| `refs/cpp/msvc/real-torch-2.5.1-cpu-win64-c10.txt` | `c10.dll` | 831 | `0ce966527a6f5e0f594999fbce332a7681436ae68c64eab3be2e5ab391d4fed7` |
| `refs/cpp/msvc/real-torch-2.5.1-cpu-win64-fbgemm.txt` | `fbgemm.dll` | 941 | `4c0fd79088a8af5558c38d99bde41583e40bccdd878d66d05d9a13f753eea3ca` |
| `refs/cpp/msvc/real-torch-2.5.1-cpu-win64-torch_cpu.txt` | `torch_cpu.dll` | 57,476 | `e1ff32b8b2dd4d7a7714c3ee937c4f7103488fa578e8c17bf6e27f68cef55f73` |

| Field | Value |
|-------|-------|
| Wheel | <https://download.pytorch.org/whl/cpu/torch-2.5.1%2Bcpu-cp312-cp312-win_amd64.whl> |
| Wheel SHA256 | `a6b720410350765d3d77c01a5ce098a6c45af446284e45e87a98b8a16e7d564d` |
| DLL SHA256 | `c10.dll` `ec509ef192276bfc59b76b752263913d63a12981310d4518a9e66cc2cce7829c`; `fbgemm.dll` `078a6785613dba45c1277559b9b0a6fcea5538402134d334883f2055448004e2`; `torch_cpu.dll` `ddca75af7eaaa3f0f88d1dcb506215cfee97ccfb9c527333d935a1ce9c8c8343` |
| Retrieved | 2026-11-22 |
| License | PyTorch BSD-style; see <https://github.com/pytorch/pytorch/blob/v2.5.1/LICENSE> |
| Tooling | `refs/cpp/extract-pe-msvc-symbols.py` |

A stripped DLL has no COFF symbol table; only exported decorated names are
visible. That is the set a runtime consumer sees. The files contain only
mangled inputs, not expected text. `tests/cpp_msvc_corpus.rs` asserts that all
59,248 exported names parse into the shared AST and that the printer is
token-equivalent to `msvc-demangler` after normalizing whitespace and the
lit-test `default ctor closure` spelling, except in 11 names (9 of `fbgemm`, 2 of
`torch_cpu`). There `msvc-demangler` counts the arguments of a template among the
types that a digit can refer to. `llvm-undname` 19 counts only the parameters of
functions, as we do. In grpc's `AdaptMethod<…, R (C::*)(A, B), &C::m>` the two method
types agree only when read that way.

Regenerate:

```sh
python3 refs/cpp/extract-pe-msvc-symbols.py \
  --binary /tmp/torch/lib/c10.dll \
  --output refs/cpp/msvc/real-torch-2.5.1-cpu-win64-c10.txt
python3 refs/cpp/extract-pe-msvc-symbols.py \
  --binary /tmp/torch/lib/fbgemm.dll \
  --output refs/cpp/msvc/real-torch-2.5.1-cpu-win64-fbgemm.txt
python3 refs/cpp/extract-pe-msvc-symbols.py \
  --binary /tmp/torch/lib/torch_cpu.dll \
  --output refs/cpp/msvc/real-torch-2.5.1-cpu-win64-torch_cpu.txt
```

### Exception tables

Microsoft's compiler names the tables and functions that it makes for exceptions with a
prefix and the finished name of what they are for. No tool prints them, so the words are
ours. The grammar was measured on static libraries; the one of `_TI`, `_CTA` and `_CT`
is also in Clang (`clang/lib/AST/MicrosoftMangle.cpp`, `mangleCXXThrowInfo` and the
functions after it).

| Name | Text |
|---|---|
| `$unwind$[N$]S`, `$pdata$[N$]S`, `$chain$N$S` | `unwind info [N] for S`, `function table entry [N] for S`, `chained unwind info N for S` |
| `$cppxdata$S`, `__ehfuncinfo$S` | `exception data for S` |
| `$ip2state$S` | `IP-to-state map for S` |
| `$stateUnwindMap$S`, `__unwindtable$S` | `unwind map for S` |
| `$tryMap$S`, `__tryblocktable$S` | `try block map for S` |
| `$handlerMap$[N$]S`, `__catchsym$S$N` | `handler map [N] for S` |
| `__ehhandler$S`, `__sehtable$S` | `exception handler for S`, `SEH scope table for S` |
| `__catch$S$N`, `__unwindfunclet$S$N` | `catch block N for S`, `unwind funclet N for S` |
| `_TI[C][V]<count>T` | `[const] [volatile] throw info for T` |
| `_CTA<count>T` | `catchable type array for T` |
| `_CT<type descriptor>[S]<size>[<offsets>]` | `catchable type for T[, copied by S]` |

`S` is a symbol and `T` a type. The names with `$` first are of x64 and ARM64, and those
with `__` of x86, which also puts a `_` before `_TI`, `_CTA` and `_CT`. The counts, sizes
and offsets are not printed. The last two run together, so they cannot be read.

**Funclets.** `?catch$3@?0?S@4HA` and `?dtor$0@?0?S@4HA` also have the finished name `S`,
with its own back references: read so, `S` prints the same as alone in all of 21,852
names. `llvm-undname` lets them count `catch$3` too, and prints `class catch$3::Foo` for
`class std::Foo` in 14,457 of these. The name of a static variable in a function does
count for the function: read alone, 239 of 325 give other text, such as
`Version::google::protobuf::Version`.

`refs/cpp/msvc/exception-tables.tsv` (SHA-256 `a85f207793731be252480eaee8d45a4836e231c4cbf354d5192c1d67da8495d1`) has 533 of
the 152,623 table names in these packages of `https://conda.anaconda.org/conda-forge/`,
read with `llvm-nm` 19 on 2026-12-27. All but six of the 152,623 parse; those have a
template argument `$M`, which `llvm-undname` does not read either. For 482 rows
`llvm-undname` gives the same text for the name after the prefix. It has names only.

| Package | SHA-256 | Licence |
|---|---|---|
| `win-64/libprotobuf-static-7.37.1-h7842951_0.conda` | `47ce5e7ce2bf231a` | BSD-3-Clause |
| `win-arm64/libprotobuf-static-7.37.1-hd7b4f6d_0.conda` | `b2c29e2e840810c1` | BSD-3-Clause |
| `win-32/gtest-1.8.0-vc14_3.tar.bz2` | `6dba576df543aef9` | BSD-3-Clause |
| `win-32/re2-2017.01.01-vc14_0.tar.bz2` | `43f14e2761ee7c90` | BSD-3-Clause |
| `win-32/jsoncpp-1.8.1-vc14_0.tar.bz2` | `a8b30dc26e83c8cb` | MIT |
| `win-32/snappy-1.1.7-vc14_1.tar.bz2` | `1698b4d7e4d7c436` | BSD-3-Clause |

### Retrieval

```sh
SHA=33d006002a464a75b11b080be21aca55f622e3b3
BASE="https://raw.githubusercontent.com/llvm/llvm-project/$SHA"
mkdir -p refs/cpp/itanium refs/cpp/msvc

curl -fsSL "$BASE/LICENSE.TXT" -o refs/cpp/LICENSE.txt
curl -fsSL "$BASE/libcxxabi/test/DemangleTestCases.inc" \
  -o refs/cpp/itanium/DemangleTestCases.inc
curl -fsSL "$BASE/llvm/unittests/Demangle/ItaniumDemangleTest.cpp" \
  -o refs/cpp/itanium/ItaniumDemangleTest.cpp
curl -fsSL "$BASE/llvm/unittests/Demangle/MicrosoftDemangleTest.cpp" \
  -o refs/cpp/msvc/MicrosoftDemangleTest.cpp

for f in invalid-manglings.test warn-trailing.test \
         ms-arg-qualifiers.test ms-auto-templates.test ms-back-references.test \
         ms-basic.test ms-conversion-operators.test ms-cxx11.test ms-cxx14.test \
         ms-cxx17-noexcept.test ms-cxx20.test ms-mangle.test ms-md5.test \
         ms-nested-scopes.test ms-operators.test ms-options.test \
         ms-placeholder-return-type.test ms-ptrauth.test \
         ms-return-qualifiers.test ms-string-literals.test \
         ms-template-callback.test ms-templates-memptrs-2.test \
         ms-templates-memptrs.test ms-templates.test ms-thunks.test \
         ms-windows.test; do
  curl -fsSL "$BASE/llvm/test/Demangle/$f" -o "refs/cpp/msvc/$f"
done
```

Refresh deliberately: update `SHA`, re-download, update this note and the file
hashes in the same commit.

## Canonical links

### Itanium C++ ABI

- Specification: <https://itanium-cxx-abi.github.io/cxx-abi/abi.html>
- Mangling chapter: <https://itanium-cxx-abi.github.io/cxx-abi/abi-mangling.html>
- Specification repo: <https://github.com/itanium-cxx-abi/cxx-abi>
  (commit `fae5e46c86147a457a057c6372fa95ec38209fe8` at retrieval time)
- LLVM reference demangler:
  `llvm/lib/Demangle/ItaniumDemangle.cpp`
- LLVM demangler unit tests:
  `llvm/unittests/Demangle/ItaniumDemangleTest.cpp`
- libc++abi conformance corpus:
  `libcxxabi/test/DemangleTestCases.inc`

The specification repository has no explicit license file, so it is linked,
not vendored. The LLVM implementation and corpora are Apache-2.0 WITH
LLVM-exception and are vendored above.

### Microsoft C++

There is no published, versioned MSVC mangling grammar comparable to the
Itanium ABI. LLVM's implementation and tests are the practical reference.

- LLVM implementation:
  `llvm/lib/Demangle/MicrosoftDemangle.cpp`,
  `llvm/lib/Demangle/MicrosoftDemangleNodes.cpp`
- LLVM tests:
  `llvm/unittests/Demangle/MicrosoftDemangleTest.cpp`,
  `llvm/test/Demangle/ms-*.test`
- Microsoft decorated-name overview:
  <https://learn.microsoft.com/en-us/cpp/cpp/decorated-names>
- Microsoft `undname` utility:
  <https://learn.microsoft.com/en-us/cpp/build/reference/undname>

### Legacy GNU v2 (old GNU)

GNU v2 is the mangling GCC used before the Itanium C++ ABI. It has no version
prefix: the name is spelled out and the signature follows a `__` separator, as
in `foo__Fiv` (`foo(int, void)`), `bar__3foo` (`foo::bar(void)`), `_$_3foo`
(`foo::~foo(void)`) or `_3foo$bar` (`foo::bar`). `$` (the historical
`CPLUS_MARKER`) separates components of special names; `.` is accepted as an
alternative marker.

| Field | Value |
|-------|-------|
| Reference implementation | <https://github.com/gcc-mirror/gcc/blob/eafe83f2f20ef0c1e7703c361ba314b44574523c/libiberty/cplus-dem.c> |
| Pinned commit | `eafe83f2f20ef0c1e7703c361ba314b44574523c` (`releases/gcc-8.5.0`, tag object `b4a0799d5b1bd8cba43b1d18ffe13e4327377d46`) |
| Retrieved | 2026-11-22 |
| License | LGPL-2.1-or-later (`libiberty/COPYING.LIB`) |
| Test suite | `libiberty/testsuite/demangle-expected`, GPL-3.0-or-later |

**The reference is consulted read-only and is never vendored or copied.** GCC
removed the legacy demanglers from libiberty after 8.5.0, so this pinned
revision is the behavioural reference for the grammar. `src/cpp/legacy/mod.rs` is a
clean Rust implementation over the shared C++ AST: it was written against the
encoding rules and validated name by name against a locally built copy of the
pinned `cplus-dem.c`, which stays in `/tmp` and is not part of this repository.
No libiberty code, test case, or generated output is checked in.

The same pinned revision is the behavioural reference for the ARM, EDG and HP
front ends (`ARM_DEMANGLING`, `EDG_DEMANGLING` and `HP_DEMANGLING` in the same
file): the `__ct__`/`__dt__`/`__vtbl__`/`__sti__`/`__std__`/`__pt__`/`__tm__`/
`__ps__` productions, the mandatory `F` marker, one-based argument
back-references, EDG's trailing return type, the HP `X` template spec with its
`S`/`U`/`A` arguments and the HP alternate entry point suffix were validated
name by name against the same local build. It remains read-only and
unvendored.

Rebuild the oracle used for those checks (GCC 8.5.0 `cplus-dem.c`, which is the
last release that ships the legacy demanglers):

```sh
SHA=eafe83f2f20ef0c1e7703c361ba314b44574523c
REPO="https://raw.githubusercontent.com/gcc-mirror/gcc/$SHA"
mkdir -p /tmp/libiberty/build && cd /tmp/libiberty/build
curl -fsSL "$REPO/libiberty/cplus-dem.c" -o cplus-dem.c
curl -fsSL "$REPO/libiberty/safe-ctype.c" -o safe-ctype.c
curl -fsSL "$REPO/include/demangle.h" -o demangle.h
curl -fsSL "$REPO/include/ansidecl.h" -o ansidecl.h
curl -fsSL "$REPO/include/libiberty.h" -o libiberty.h
curl -fsSL "$REPO/include/safe-ctype.h" -o safe-ctype.h
sha256sum cplus-dem.c   # 526ab349138b285910f93eff4f81aed96d388155cb095b018975213bb7313436
# `cplus-dem.c` includes `config.h` only under `HAVE_CONFIG_H`, so the two
# macros below stand in for it. It also calls four functions from the rest of
# libiberty and from the newer demanglers; provide stubs, then a `main` that
# takes `-g`/`-a`/`-e`/`-h`/`-l`, calls
# `cplus_demangle (symbol, DMGL_PARAMS | DMGL_ANSI | <style>)` and prints the
# result.
cc -O1 -I. -DHAVE_STDLIB_H=1 -o oracle cplus-dem.c safe-ctype.c oracle.c
./oracle -h 'foo__XSP5_Fv'   # foo<5>(void)
./oracle -h 'foo__pt__2_i'   # (null): HP rejects the ARM form
```

The resulting binary prints `(null)` for a symbol the reference rejects, which
is how every rejection in the corpora below was confirmed. The HP and Lucid
styles have no `c++filt` option in current binutils, so the library build is
the only way to reach them.

### Why the HP corpus is hand-authored

No installed toolchain on the development host emits HP, Sun, IBM XL, SGI,
Metrowerks, Watcom, Lucid, Borland or Digital Mars symbols, and none of those
vendors' symbol tables are available under a permissive license, so there is no
real-binary corpus to extract for them. HP aCC is the only remaining legacy
dialect for which a trustworthy oracle exists here: libiberty's `HP_DEMANGLING`
mode in the pinned `cplus-dem.c` above. Its corpus is therefore built the same
way as the ARM and EDG ones: names written from the encoding rules and
cross-checked symbol by symbol against that oracle.

Lucid has an oracle too (`DMGL_LUCID`), but no production of its own: it is the
ARM declarator grammar without the ARM special names. Feeding the 45 rows of
`refs/cpp/legacy/arm.txt` to both modes of the oracle built above
(`./oracle2 -a` and `./oracle2 -l`) measures that claim: ARM accepts 43 of the
45 rows and rejects the 2 deliberate rejection rows (`__tm__2_i`, an EDG form,
and `__ct__3fooFzzz`, a malformed type); Lucid accepts 24. No name is accepted
by Lucid and rejected by ARM, and the 24 shared names agree byte for byte
except `__sti__3foo` and `__sti__Q23bar3baz`, which Lucid reads as
`foo::__sti` and `bar::baz::__sti` because it has no `__sti__` special name
(ARM reads both as the global-constructor wrapper). The other 19 ARM
acceptances are the `__sti__`/`__std__`/`__pt__` names Lucid rejects. Every
Lucid name is therefore an ARM name whose ARM reading is the correct one, and a
`Lucid` dialect could never be selected after ARM. The remaining dialects have
no oracle at all and stay unsupported.

### Legacy corpus

`refs/cpp/legacy/` holds one `<mangled><TAB><expected>` corpus per supported
legacy dialect. `gnu-v2.txt`, `arm.txt`, `edg.txt` and `hp.txt` are
**hand-authored for this repository** from the grammar above and cross-checked
against the pinned reference demangler. `gnu-v2-large.txt` is a deterministic
sample derived from the permissively licensed `gnuv2_demangle` crate (below).
In every file the expected text is this crate's pinned spelling, not raw
reference output. They are licensed like the rest of this repository (MIT OR
Apache-2.0) and are gated by `tests/cpp_legacy_corpus.rs`, which asserts the
reported `cpp::Dialect` as well as the printed text, fails on any mismatch and
skips when `refs/` is absent.

| File | Dialect | Pairs | Floor |
|------|---------|------:|------:|
| `refs/cpp/legacy/gnu-v2.txt` | `cpp::Dialect::GnuV2` | 87 | 80 |
| `refs/cpp/legacy/gnu-v2-large.txt` | `cpp::Dialect::GnuV2` | 1,523 | 1,500 |
| `refs/cpp/legacy/arm.txt` | `cpp::Dialect::Arm` | 45 | 40 |
| `refs/cpp/legacy/edg.txt` | `cpp::Dialect::Edg` | 14 | 12 |
| `refs/cpp/legacy/hp.txt` | `cpp::Dialect::Hp` | 99 | 99 |

The `hp.txt` rows are the names that carry an HP production (a `X` template
spec, an `S`/`U`/`A` argument, an alternate entry point suffix, or a special
name enclosing one), plus the HP forms this crate rejects. A name the other
legacy dialects read the same way is claimed by them first, so it stays in the
GNU v2/ARM/EDG corpora; 17 of the 99 rows are rejections (`mangled ==
expected`).

The hand-authored corpus applies the following normalisations, documented in
`src/cpp/legacy/mod.rs`:

| Form | Reference spelling | This crate |
|------|--------------------|------------|
| unnamed function-pointer parameter | ` (*)(void)` | `void (*)(void)` |
| member-function pointer parameter | ` (foo::)(void)` | `void (foo::*)(void)` |
| trailing ellipsis | `int,...` | `int, ...` |

The ARM/EDG corpora add three normalisations, documented in the same module:

| Form | Reference spelling | This crate |
|------|--------------------|------------|
| parameterized-type argument separator | `foo<int,char *>` | `foo<int, char *>` |
| `__pt__`/`__sti__` name payload | raw encoding (`3baz<int>`) | decoded (`baz<int>`) |
| empty parameter list | `foo()` | `foo(void)` |

The HP corpus adds four, documented in the same module:

| Form | Reference spelling | This crate |
|------|--------------------|------------|
| template argument separator | `foo<5,bar>` | `foo<5, bar>` |
| encoded template base | raw encoding (`3baz<5>`) | decoded (`baz<5>`) |
| type argument with its own spec | `foo<bar<6>,>` | `foo<bar<6>>` |
| destructor of a template-id class | `bar::baz<5>::~baz<5>` | `bar::baz<5>::~baz` |

The reference emits the trailing comma in `foo<bar<6>,>` and the argument list
on the destructor name; both are defects rather than conventions, so they are
not reproduced. A rejected HP form is either rejected by the reference too or
demangles there into a defect; `hp.txt` lists the ones this crate rejects.

Measured against the oracle above: of the 99 `hp.txt` rows, 13 are rejected by
the reference as well (the `hp.txt` rejections), 82 demangle there, and every
one of those 82 matches this crate after the normalisations in the table above
— the remaining differences are the documented ones: the unnamed
function-pointer declarator, the decoded template base, the destructor name,
and the project's `<type> virtual table` spelling. Four reference
acceptances are defects this crate rejects instead: `foo__XSP_Fv` and
`foo__XA0` print `foo<>`/`foo<>(void)` by dropping the malformed argument,
`__ct__XSP5_Fv` reads the marker as a name (`__ct<5>(void)`), and
`__opi__XSP5_Fv` drops the template spec (`operator int(void)`).

#### Large GNU v2 sample

`refs/cpp/legacy/gnu-v2-large.txt` is derived from the permissively licensed
`gnuv2_demangle` crate. Its `tests/mangled_lists/*.txt` files are five real
GNU v2 symbol lists; `tests/snapshots.rs` records c++filt-compatible
demanglings of them in `*_cfilt_plain.snap`. Those snapshots are the source
for this corpus, not libiberty or its GPL test suite.

| Field | Value |
|-------|-------|
| Upstream crate | `gnuv2_demangle` 0.6.0 |
| crates.io | <https://crates.io/crates/gnuv2_demangle/0.6.0> |
| Repository | <https://github.com/Decompollaborate/gnuv2_demangle> |
| Pinned commit | `b956763673c8a6a03370c52cae240a2874ec5c26` (`.cargo_vcs_info.json`) |
| Retrieved | 2026-11-22 |
| License | MIT OR Apache-2.0 |
| Crate archive SHA256 | `206f103a93ef7066189a8518d0e57a3c084967b400cbb90c183332bb99add151` |
| Generated file | 1,523 pairs, 122,298 B, SHA256 `30d9a087957b19897fd5992c971814ff21b91202d643cdfdb6bb56824b42723e` |

| Source snapshot | Size | SHA256 |
|-----------------|-----:|--------|
| `snapshots__snapshot_mangled_list_ff2_cfilt_plain.snap` | 1,449,611 B | `0f79203cae41f9cad5580d0f59424d86bba74513fa3036f436fcbfacd8f848e8` |
| `snapshots__snapshot_mangled_list_hit_and_run_cfilt_plain.snap` | 2,496,408 B | `d8991180ad043335beddbc144caaed99ac52a88121e0bf7622484d15647ded26` |
| `snapshots__snapshot_mangled_list_most_wanted_cfilt_plain.snap` | 3,623,027 B | `59e1cfcde5dd3babbcec2f9b482fe02b08f81c80b0196b12310c14ca0b4b1890` |
| `snapshots__snapshot_mangled_list_parappa2_cfilt_plain.snap` | 146,512 B | `31f08344a34f96f22fa88ae7429b12a8f47406daebd1635dafa5549ce784dfa0` |
| `snapshots__snapshot_mangled_list_ty_july_first_cfilt_plain.snap` | 1,040,399 B | `f6c07169c0c8c01f84f141f95d5682c362bd45b574b87d64f6e8971ea3f7f449` |

Extraction and selection (deterministic):

1. Read the five `*_cfilt_plain.snap` files. They contain 83,567 unique
   `(mangled, expected)` pairs, of which 55,554 have expected text different
   from the input.
2. Normalise the expected text to this crate's spelling (table below) and
   demangle the input with `cpp::parse`/the legacy printer. 54,505 pairs match
   byte for byte and report `cpp::Dialect::GnuV2`.
3. Keep the 51,765 of those that `Scheme::detect` reports as `Scheme::Cpp` when
   every backend is enabled.
4. Sort by mangled name and take 0-based indices 0, 34, 68, ...: 1,523 pairs.

Normalisations applied to the upstream text:

| Form | Upstream spelling | This crate |
|------|-------------------|------------|
| nested template closing brackets | `> >` | `>>` |
| trailing ellipsis | `int,...` | `int, ...` |
| array `new`/`delete` | `operator new []` | `operator new[]` |

Excluded from the sample:

- 1,040 symbols whose productions this crate rejects: member templates (`H`),
  squangling (`B`) and template parameter references (`X`/`Y`).
- 9 pairs where the upstream c++filt-compatible text is a historical defect:
  4 member-function-pointer parameters whose return type c++filt moves after
  the following argument, and 5 `_GLOBAL_$I$`/`_GLOBAL_.I.` names whose
  qualified-class payload c++filt prints without the `global constructors
  keyed to` wrapper.
- 2,740 names that another scheme claims when every backend is enabled: Go
  `_._` destructors, `_vt.` virtual tables and `_<class>.<member>` static data
  members, plus Rust `_R` prefixes. The GNU v2 parser and printer handle these,
  but `Scheme::detect` gives the other scheme precedence, so they cannot be
  asserted through the public `Demangler` in an all-features build.

Retrieve and verify the source:

```sh
curl -fsSL https://static.crates.io/crates/gnuv2_demangle/gnuv2_demangle-0.6.0.crate \
  -o /tmp/gnuv2_demangle-0.6.0.crate
sha256sum /tmp/gnuv2_demangle-0.6.0.crate
mkdir -p /tmp/gnuv2_demangle
tar -xzf /tmp/gnuv2_demangle-0.6.0.crate -C /tmp/gnuv2_demangle
```

Refresh deliberately: pin a new crate version and commit, re-extract with the
same rule, then update this note and the file hashes in the same commit.

#### Dialect selection

Legacy names have no prefix, so the dialect is chosen by full parse: GNU v2
first, then ARM, EDG and HP aCC, and a partial parse never selects a dialect.
The cfront special-name markers (`__ct__`, `__dt__`, `__vtbl__`, `__sti__`,
`__std__`, `__pt__`, `__tm__`, `__ps__`) are the one exception, because GNU
v2's permissive identifier grammar would otherwise claim them: those symbols
are tried as ARM, EDG and HP first and fall back to GNU v2 when that parse is
not complete. libiberty's `AUTO_DEMANGLING` makes the opposite choice (it reads
`__ct__3fooFv` as `foo::__ct(void)`), so this is a deliberate divergence
recorded here; only names whose GNU v2 reading is a reserved identifier such as
`__ct` are affected.

HP is last in both orders because its base grammar is the ARM one: every name
HP reads the same way as ARM, EDG or GNU v2 keeps the earlier dialect, so only
a name carrying an HP production (the `X` template spec, its `S`/`U`/`A`
arguments, or the `_<digits>` alternate entry point suffix) is reported as
`cpp::Dialect::Hp`. Names of that kind are also the ones the other dialects
reject, which is why `hp.txt` lists no plain `foo__Fi`-style name.

### Other legacy and vendor schemes: evidence blocker

These are **not supported by the crate and not vendored here**. They are
recorded so future work does not silently treat "C++" as a single scheme, and
so the absence is a measured blocker rather than an oversight.

| Scheme | Typical prefix | Oracle | Permissive corpus |
|--------|----------------|--------|-------------------|
| Lucid | `__...` | libiberty `DMGL_LUCID` | none needed: a subset of ARM (measured above) |
| Borland / Embarcadero | `@...` | none | none |
| IBM XL | vendor-specific | none | none |
| Sun/Oracle Studio | `__1c...` | none | none |
| SGI MIPSpro | vendor-specific | none | none |
| Metrowerks CodeWarrior | `__...` | none | none |
| Watcom | vendor-specific | none | none |
| Digital Mars | `?...` | none | none |

ARM, EDG and HP aCC are supported in-tree (`src/cpp/legacy/mod.rs`,
`cpp::Dialect::Arm`, `cpp::Dialect::Edg` and `cpp::Dialect::Hp`) with the
measured corpora above. Their unimplemented productions are listed in that
module: the HP local-class `L` type, EDG recursive qualified-name components,
ARM/EDG local-variable and thunk forms, and the squangling forms shared with
GNU v2.

Evidence collected on the development host:

- `c++filt --help` (GNU binutils 2.44) offers only `none`, `auto`, `gnu-v3`,
  `java`, `gnat`, `dlang` and `rust`. It has no legacy or vendor style at all,
  which is why the GNU v2/ARM/EDG/HP corpora are validated against the pinned
  libiberty build above instead.
- The pinned GCC 8.5.0 `cplus-dem.c` (the last release that ships the legacy
  demanglers) defines exactly `DMGL_GNU`, `DMGL_LUCID`, `DMGL_ARM`, `DMGL_HP`,
  `DMGL_EDG`, `DMGL_GNU_V3`, `DMGL_JAVA`, `DMGL_GNAT`, `DMGL_DLANG` and
  `DMGL_RUST` (`grep -n 'define DMGL_' include/demangle.h` in the build
  directory). libiberty, binutils and GCC have no Sun, IBM XL, SGI,
  Metrowerks, Watcom, Borland or Digital Mars front end.
- No vendor toolchain is installed: `command -v xlC xlC_r vacpp dem sunCC CC
  dmc bcc32 bcc wcc mwc mwcc` finds nothing, and neither an LLVM demangler
  (`llvm-cxxfilt`, `llvm-undname`) nor a Ghidra installation is present. No
  vendor symbol can be generated here and no vendor name can be demangled here.
- No permissively licensed corpus exists for them: `refs/` holds no vendor
  symbol table, and the only public legacy test corpus,
  `libiberty/testsuite/demangle-expected`, is GPL-3.0-or-later and therefore
  linked, never copied.

Writing a parser from the encodings alone is refused for two reasons. Zero
wrong output cannot be asserted without an oracle, because nothing confirms a
guessed reading; and each vendor spelling collides with a scheme the crate
already supports:

| Scheme | Collides with |
|--------|---------------|
| Sun/Oracle `__1c...` | GNU v2 names: `__` is the GNU v2 separator, so a Sun reading competes with `a__b`-style names |
| Borland `@foo$q...` | the GNU `@` version suffix, the PE/COFF `@N` decoration and the Delphi `$`-separated grammar |
| Digital Mars `?...` | MSVC `?` names, which share the prefix but not the encoding |
| Metrowerks, Watcom, IBM XL, SGI | plain `__`/`_` C identifiers |

A prefix-only or "looks like" claim would break the zero-wrong-output rule for
names the crate already handles, so these stay documented gaps. Closing one
requires, in order: a permissively licensed corpus, a trustworthy oracle to
validate every row, and a full-parse selection rule that cannot steal a name
from GNU v2, ARM, EDG, HP aCC, MSVC, Itanium, COFF or Delphi.

GCC's libiberty test corpus (`libiberty/testsuite/demangle-expected`) contains
cases for the legacy formats. It is GPL-licensed, so it is linked rather than
copied into this Apache/MIT repository:

- <https://github.com/gcc-mirror/gcc/blob/master/libiberty/testsuite/demangle-expected>
- <https://github.com/gcc-mirror/gcc/blob/master/libiberty/cp-demangle.c>

## What this fixes for us

- **Itanium is the conformance baseline.** The 29,933-pair libc++abi corpus
  gives a broad, upstream-maintained oracle for `_Z` symbols, including
  newer C++ features.
- **MSVC has its own parser and AST.** `msvc-demangler` exposes
  `ParseResult`/`Symbol`/`Name`/`Type`, so an MSVC-to-common-AST adapter can
  be built without writing a parser. The lit tests pin exact printer output.
- **Detection is not the same as support.** `_Z` also prefixes legacy Rust
  symbols, and `?` can appear in non-MSVC vendor schemes. Scheme detection
  must keep a fallback path rather than assuming every `_Z`/`?` is a supported
  C++ symbol.
- **Legacy schemes have no prefix.** `foo__bar` is a plain C identifier while
  `foo__Fiv` is legacy C++. A legacy
  dialect may only be claimed when its parser consumes the whole symbol, and GNU v2
  only when `F` or a class follows a `__`, as `g++` writes it: `a__b__c` parses as
  `a__b(char)`, but all 769 such names in Debian packages were Ada's. That
  is why `Scheme::detect` validates candidate legacy names instead of matching
  a prefix.

## Suggested use

1. Build a normalized `mangled ---> expected` corpus from
   `DemangleTestCases.inc` for the Itanium backend, excluding entries whose
   expected output is intentionally diagnostic rather than a demangling.
2. Extract `?symbol` / `; CHECK:` pairs from the MSVC lit tests into a second
   normalized corpus.
3. Gate each backend with exact-match counts and zero wrong outputs, mirroring
   `tests/swift_corpus.rs` and `tests/swift_toolchain_corpus.rs`.
4. Keep the raw upstream files unchanged so refreshes stay diffable.
