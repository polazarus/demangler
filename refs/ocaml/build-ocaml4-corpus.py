#!/usr/bin/env python3
"""Build refs/ocaml/corpus/ocaml4.tsv from archives compiled by OCaml 4.

Usage: build-ocaml4-corpus.py [--all] VERSION=ARCHIVE...

`nm` lists the symbols. The units of an archive are known without parsing any
member: each has one `caml<unit>__code_begin`. The expected text is therefore an
independent check of how the backend tells a unit from its member. `--all` writes
every symbol, not the rows that the corpus keeps, to standard output.
"""

import os
import re
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
MARKERS = {
    "code_begin", "code_end", "data_begin", "data_end", "entry", "frametable", "gc_roots",
}
MARKER_NOTE = "marker of a unit"


def symbols(archive: str) -> list[str]:
    output = subprocess.run(
        ["nm", "--defined-only", "--format=just-symbols", archive],
        check=False,
        capture_output=True,
        text=True,
    ).stdout
    return sorted({line for line in output.split() if re.match(r"caml[A-Z]", line)})


def decode(name: str) -> str:
    if name.startswith("$2e$"):
        name = "." + name[3:]
    return re.sub(r"\$([0-9a-f]{2})", lambda escape: chr(int(escape[1], 16)), name)


def rows(version: str, archive: str, every: bool) -> list[tuple[str, ...]]:
    names = symbols(archive)
    end = "__code_begin"
    units = {name[4 : -len(end)] for name in names if name.endswith(end)}
    labels: set[str] = set()
    result = []
    for name in names:
        body = name[4:]
        prefixes = [unit for unit in units if body == unit or body.startswith(unit + "__")]
        unit = max(prefixes, key=len)
        member = body[len(unit) + 2 :]
        keep = "Stdlib" in unit
        if not member:
            text, note = unit, "unit"
        elif member in MARKERS:
            text, note = f"{unit}.{member}", MARKER_NOTE
        elif member.isdigit():
            text, note = f"{unit}.{member}", "static data"
            keep = keep and unit not in labels
            labels.add(unit)
        else:
            stamped = re.fullmatch(r"(.+)_\d+", member)
            if not stamped:
                raise SystemExit(f"{name}: unknown form")
            value = stamped[1]
            text, note = f"{unit}.{decode(value)}", "value"
            if "$" in value or "__" in member:
                keep = True
            if member[0].isupper() and not unit.startswith("Stdlib"):
                # It looks like a unit `make_12` of a library.
                text, note, keep = body, "functor or exception, read as a unit", True
        if keep or every:
            result.append((name, "ocaml4", "contract", text, f"{version}: {note}"))
    return result


def main() -> None:
    arguments = sys.argv[1:]
    every = "--all" in arguments
    table: dict[str, tuple[str, ...]] = {}
    for argument in arguments:
        if argument != "--all":
            version, archive = argument.split("=", 1)
            for row in rows(version, archive, every):
                table.setdefault(row[0], row)
    text = "".join(
        f"# {line}\n"
        for line in (
            "Names of OCaml 4, from the archives of Debian's packages (refs/ocaml.md).",
            "Generated with refs/ocaml/build-ocaml4-corpus.py. The units are known from",
            "their markers, so the expected text checks how a member is told from its unit.",
            "Columns: symbol<TAB>source<TAB>class<TAB>expected<TAB>note",
        )
    )
    text += "".join("\t".join(table[name]) + "\n" for name in sorted(table))
    if every:
        sys.stdout.write(text)
        return
    with open(os.path.join(HERE, "corpus", "ocaml4.tsv"), "w", encoding="utf-8") as handle:
        handle.write(text)
    print(f"{len(table)} rows")


if __name__ == "__main__":
    main()
