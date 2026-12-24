#!/usr/bin/env python3
"""Generate deterministic adversarial symbol-name corpora.

These are stress inputs, not expected-output corpora. The test harness checks
that every line terminates, does not panic, and stays within its backend's
output budget (or is rejected).
"""
from pathlib import Path

OUT = Path(__file__).resolve().parent


def write(name, lines):
    (OUT / name).write_text("\n".join(lines) + "\n")
    print(f"{name}: {len(lines)} lines")


DIGITS = "0123456789abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ"


def digits(value, base):
    out = ""
    while True:
        out = DIGITS[value % base] + out
        value //= base
        if value == 0:
            return out


def rust_backref(offset):
    """A v0 backref to `offset`, which counts from just past `_R`."""
    return "B" + ("" if offset == 0 else digits(offset - 1, 62)) + "_"


def rust_alternating(count):
    """Re-enter one offset as a type and as a path in turn."""
    target = rust_backref(1)
    return "_RINvC1a1b" + (target + "Nv" + target + "1x") * count + "E"


def rust_doubling(levels):
    """Tuples that each hold the previous one twice."""
    out = "INvC1a1b"
    at = len(out)
    out += "TuuE"
    for _ in range(levels):
        target = rust_backref(at)
        at = len(out)
        out += "T" + target * 2 + "E"
    return "_R" + out + "E"


def itanium_doubling(levels):
    """Pairs that each hold the previous one twice."""
    out = "_Z1fSt4pairIiiE"
    for level in range(levels):
        target = "S" + digits(level, 36).upper() + "_"
        out += "S_I" + target * 2 + "E"
    return out


def msvc_function_pointers(name, fan, levels):
    """Function pointers that each take the previous parameter `fan` times."""
    out = "PAU" + "A" * name + "@@"
    for level in range(levels):
        out += "P6AX" + str(level) * fan + "@Z"
    return out


def msvc_twins(name, fan, levels):
    """Two templates that spell the same doubling graph separately."""
    template = "V?$T@" + msvc_function_pointers(name, fan, levels) + "@@"
    return "?f@@YAX" + template * 2 + "@Z"


write("cpp-itanium.txt", [
    "_Z1f" + "P" * 2000 + "i",
    "_Z" + "N" * 1200 + "1A" + "E",
    "_Z1f" + "I" * 1200 + "1A" + "E" * 1200,
    "_Z1f" + "F" * 1200 + "v" + "E" * 1200,
    "_Z" + "A" * 1200 + "i" + "E" * 1200,
    "_Z1f" + "P" * 600 + "K" * 600 + "i",
    # Shared graphs: accepted, then over the expansion gate.
    itanium_doubling(6),
    itanium_doubling(60),
    # Wide child lists and long substitution runs.
    "_Z1f" + "i" * 6000,
    "_Z1f" + "i" * 30000,
    "_Z1fI" + "i" * 6000 + "Evv",
    "_Z1f1A" + "S_" * 6000,
    "_Z1fDp" + "T_" * 8000,
    # Deepest accepted nesting, a long scope chain and stacked ABI tags.
    "_Z1f" + "P" * 250 + "i",
    "_ZN" + "1a" * 8000 + "E",
    "_ZN1A" + "B3tag" * 4000 + "Ev",
    "_Z1fS" + "Z" * 4000 + "_",
])
write("cpp-msvc.txt", [
    "?x@@3" + "PEA" * 2000 + "HA",
    "?f@@YAX" + "PEA" * 2000 + "XZ",
    "?x@@3" + "PEA" * 1000 + "P" * 1000 + "HA",
    "?f@@YA" + "PEA" * 2000 + "XZ",
    # Every back-reference slot filled, with long keys and past the ten slots.
    "?f@@YAX" + "".join("PAU" + "A" * 3000 + f"{i}@@" for i in range(12)) + "9@Z",
    "?f@@YAX" + "".join(f"PAUs{i}@@" for i in range(2000)) + "@Z",
    "?f@" + "".join(f"n{i}@" for i in range(4000)) + "@YAXXZ",
    # Function pointers that multiply the previous parameter, once accepted.
    "?f@@YAX" + msvc_function_pointers(1, 2, 5) + "@Z",
    "?f@@YAX" + msvc_function_pointers(20000, 8, 9) + "@Z",
    # Equal graphs that share nothing, compared for the same slot.
    msvc_twins(1, 2, 4),
    msvc_twins(1, 8, 8),
    msvc_twins(20000, 8, 8),
    # Wide parameter lists and nested templates.
    "?f@@YAX" + "H" * 6000 + "@Z",
    "?f@@YAX" + "H" * 30000 + "@Z",
    "?f@@YAXV" + "?$T@V" * 120 + "A@@" + "@@" * 120 + "@Z",
    "?" + "0" * 20000 + "@YAXXZ",
    "?" * 20000,
])
write("cpp-legacy.txt", [
    "foo__F" + "P" * 2000 + "i",
    "a__" * 4000 + "b__Fv",
    "foo__F" + "A5_" * 1000 + "i",
    "foo__F" + "T0" * 2000 + "i",
    # Wide and repeated parameters.
    "foo__F" + "i" * 3000,
    "foo__F" + "i" * 30000,
    "foo__Fi" + "N91" * 200,
    "foo__FP3Bar" + "T1" * 20000,
    "foo__t3Bar" + "1Zi" * 4000,
    "foo__Q" + "9" * 3000,
    "__" * 20000 + "F",
])
write("rust.txt", [
    "_RIC3foo" + "P" * 600 + "iE",
    "_R" + "I" * 600 + "C0" + "E" * 600,
    "_RMC0" + "T" * 600 + "p" + "E",
    "_ZN" + "1a" * 60000 + "E",
    "_ZN" + "9" * 60 + "fooE",
    # Backrefs: one offset as two productions, and shared graphs.
    rust_alternating(4000),
    rust_doubling(12),
    rust_doubling(60),
    # Wide generic arguments.
    "_RINvC1a1b" + "u" * 30000 + "E",
    # Overflowing base-62 and decimal numbers, and a quadratic punycode name.
    "_RCs" + "Z" * 400 + "_1a",
    "_RC" + "9" * 400 + "a",
    "_RCu20000_" + "9" * 20000,
    "_RCu4000_" + "a" * 4000,
    "_RINvC1a1bF" + "G" * 2000 + "uEuE",
    "_ZN1a" + "$LT$" * 10000 + "17h0123456789abcdefE",
])
write("swift.txt", [
    "$s" + "Sg" * 2000 + "Si",
    "$s" + "G" * 1500 + "Si",
    "$s" + "R" * 1500 + "Si",
    "$s4main3foo" + "y" * 3000,
    # Word and type substitutions, and wide operand lists.
    "$s1a1bV" + "AA" * 5000,
    "$s1a1bVy" + "AC" * 3000 + "G",
    "$s4main" + "0a1B" * 5000,
    "$s1a1fyy" + "Si_" * 5000 + "tF",
    "$sSi_" + "Sit" * 3000,
    "$s" + "9" * 4000 + "a",
    "_Tt" + "T" * 2000 + "Si",
    "_TtGSa" * 2000 + "Si",
])
write("go.txt", [
    "pkg.F" + "[" * 2000 + "]" * 2000,
    "type:.eq.pkg.F" + "[" * 2000 + "]" * 2000,
    "go:string." + "A" * 60000,
    "pkg." + "A" * 60000,
])
write("objc.txt", [
    "-[Foo bar" + "[" * 2000 + "]" * 2000 + "]",
    "_OBJC_CLASS_$_" + "A" * 60000,
    "__block_descriptor_" + "A" * 60000,
    "__OBJC_$_CLASS_METHODS_" + "A" * 60000,
])
write("kotlin-native.txt", [
    "ktype:kotlin.Array<" + "kotlin.Array<" * 1200 + "*" + ">" * 1200,
    "kfun:com.example#" + "f" * 60000 + "(){}",
    "kclass:" + "com.example.F" * 10000,
])
write("d.txt", [
    "_D" + "9" * 20 + "foo",
    "_D3foo3barF" + "P" * 2000 + "iZi",
    "_D3foo3barFA" * 1200 + "iZv",
    "_D3foo__T3Bar" + "TiZ" * 1200 + "ZQa",
    "_D3foo3barFQ" + "A" * 2000 + "Zi",
    "_D3foo3barF" + "N" * 1200 + "iZi",
    # Wide names and parameters, and a long back-reference run.
    "_D3foo" + "3bar" * 5000 + "FZv",
    "_D3foo3barF" + "i" * 20000 + "Zv",
    "_D3foo3barFS3Baz" + "Qe" * 5000 + "Zv",
])
write("jni.txt", [
    "Java_" + "_1" * 20000 + "_x",
    "Java_a" + "_1" * 20000 + "_x__" + "I" * 12000,
    "Java_com_example_Foo_bar__" + "[" * 2000 + "I" * 2000,
    "Java_com_example_Foo_bar__L" + "a" * 60000 + "_2",
    "Java_com_example_Foo_0d835",
])
write("ada.txt", [
    "ada__" + "a__" * 20000 + "x",
    "_ada__" + "a__" * 20000 + "x",
    "ada__a" + "_" * 60000,
    "ada__x___elabb",
    "ada__x__y__zN",
])
write("coff.txt", [
    "__imp_" * 100 + "foo",
    "_" + "a" * 60000 + "@8",
    "@" + "a" * 60000 + "@8",
    "_foo@999999999999999999999999",
    "__imp_?x@@YAXXZ",
    "__imp___Z3foov",
    "main@@GLIBC_2.2.5",
    ".weak." * 20000 + "x.default",
    "x@@" + "9" * 1000,
    "__imp_" * 9 + "x@@8",
])
write("fortran.txt", [
    "__" + "a" * 60000 + "_MOD_x",
    "__m_MOD_" + "x" * 60000,
    "___" * 20000 + "x_",
    "__m_MOD___vtab_x",
    "ext_" * 30000,
    "MAIN__",
])
write("delphi.txt", [
    "DELPHI_PROBE_$$_" + "A" * 60000,
    "DELPHI_PROBE$_$" + "T" * 30000 + "_$__$$_M",
    "@Foo@Bar" + "$q" * 30000,
    "P$DELPHI_PROBE_" + "$" * 60000,
    "DELPHI_PROBE_$$_init$",
])
write("ocaml.txt", [
    "caml" + "A" * 60000 + ".x_1",
    "caml_" + "a" * 60000,
    "camlProbe." + "$ff" * 30000 + "_1",
    "camlStdlib__List.map_" + "9" * 1000,
    "caml_system.code_begin",
])
write("c-plain.txt", [
    "a" * 60000,
    "A_" * 30000,
    # Near misses for the ThinLTO and symbol-version suffix scans.
    "a" + ".llvm" * 6000,
    "a" + ".llvm." * 6000,
    "a" + ".llvm.A" * 6000 + "@",
    "a.llvm." + "F" * 30000,
    "." * 30000,
    "@" * 30000,
    "_" * 30000,
    "$" * 30000,
])
