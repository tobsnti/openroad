#!/usr/bin/env python3
"""Opcode coverage ledger consistency check (EP-04).

The `packets!` macro in `packets/src/lib.rs` is the single source of truth for
which opcodes the client wires, and which side sends each one.
`docs/protocol/opcodes.md` is the human-readable ledger. This gate fails when the
two disagree, so the ledger cannot silently drift from the code.

It also owns the *count*. A hand-maintained "Wired opcodes: N" line in the
ledger was a serialization point: every net PR had to bump it, so every net PR
collided with every other net PR on that one line (#558) — and because nothing
checked it, main carried a wrong N on 9 of the 51 commits that touched the file.
The count is therefore derived here and printed, never stored; `no_hardcoded_count`
fails the gate if such a line reappears.

Run: `python3 scripts/check_opcode_ledger.py`
"""

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MACRO = ROOT / "packets" / "src" / "lib.rs"
LEDGER = ROOT / "docs" / "protocol" / "opcodes.md"

# `0x7021 => MovementRequest { c2s, rate: Movement },` — the first column is the
# direction; a row may have no columns.
MACRO_ENTRY = re.compile(r"0x([0-9A-Fa-f]{4})\s*=>\s*(\w+)(?:\s*\{\s*(\w+))?")
# `| `0x7021` | MovementRequest | C→S | ...` — opcode in the first table column,
# optionally wrapped in backticks.
LEDGER_ROW = re.compile(
    r"^\|\s*`?0x([0-9A-Fa-f]{4})`?\s*\|\s*`?(\w+)`?\s*\|\s*([^|]*?)\s*\|"
)
# How the ledger writes a direction of the macro.
DIRECTION = {"c2s": "C→S", "s2c": "S→C", "both": "both"}


def macro_opcodes() -> dict[str, dict[str, str]]:
    """Opcode -> the type names bound to it, each with its direction as the
    ledger writes it ("" for a row without columns).

    Several names, not one: an opcode whose two directions carry different
    bodies is bound to one type per direction (the macro's `inbound`/`outbound`
    sections), and the ledger then carries one row per type.
    """
    src = MACRO.read_text()
    # Anchored to the start of a line: the macro's own doc comment may show an
    # indented `packets!` example, and an unanchored search would read that
    # instead of the registry (it did, once).
    block = re.search(r"^packets!\s*\{(.*?)\n\}", src, re.S | re.M)
    if not block:
        sys.exit("check_opcode_ledger: could not find the packets! macro block")
    # A comment may stand between any two parts of a row, and may hold a row.
    rows = re.sub(r"//[^\n]*", "", block.group(1))
    out: dict[str, dict[str, str]] = {}
    for op, name, direction in MACRO_ENTRY.findall(rows):
        out.setdefault(op.upper(), {})[name] = DIRECTION.get(direction, direction)
    return out


def ledger_opcodes() -> dict[str, dict[str, str]]:
    """The same from the ledger's first three columns."""
    out: dict[str, dict[str, str]] = {}
    for line in LEDGER.read_text().splitlines():
        m = LEDGER_ROW.match(line)
        if m:
            out.setdefault(m.group(1).upper(), {})[m.group(2)] = m.group(3)
    return out


# A prose (non-table) line that states the wired-opcode total, in either word
# order — `**Wired opcodes:** 176` or `176 wired opcodes` — plus the older
# `N (this table)` phrasing. Table rows are exempt: they are the data itself.
COUNT_CLAIM = re.compile(
    r"\b\d+\b[^|]{0,24}?\bwired\s+opcodes?\b"
    r"|\bwired\s+opcodes?\b[^|]{0,24}?\b\d+\b"
    r"|\b\d+\b[^|]{0,8}?\(this table\)",
    re.I,
)


def no_hardcoded_count(text: str) -> list[str]:
    """Prose lines that hardcode the wired-opcode total. Empty list = clean."""
    return [
        line.strip()
        for line in text.splitlines()
        if not line.lstrip().startswith("|") and COUNT_CLAIM.search(line)
    ]


def names(bound: dict[str, str]) -> str:
    """The types bound to one opcode, in a stable order for the messages."""
    return " + ".join(sorted(bound))


def main() -> int:
    macro = macro_opcodes()
    ledger = ledger_opcodes()

    hardcoded = no_hardcoded_count(LEDGER.read_text())
    if hardcoded:
        print("check_opcode_ledger: the ledger hardcodes a wired-opcode count\n")
        for line in hardcoded:
            print(f"  {line}")
        print(
            "\nThe count is derived by this script and printed below; it must not be\n"
            "written into docs/protocol/opcodes.md, where every net PR would have to\n"
            "bump it and collide with every other net PR (#558)."
        )
        return 1

    missing = sorted(set(macro) - set(ledger))  # wired but not in the ledger
    extra = sorted(set(ledger) - set(macro))  # in the ledger but not wired
    shared = macro.keys() & ledger.keys()
    renamed = sorted(op for op in shared if macro[op].keys() != ledger[op].keys())
    turned = sorted(
        (op, name)
        for op in shared
        for name in macro[op].keys() & ledger[op].keys()
        if macro[op][name] not in ("", ledger[op][name])
    )

    ok = not (missing or extra or renamed or turned)
    if ok:
        print(f"check_opcode_ledger: OK ({len(macro)} opcodes match)")
        return 0

    print("check_opcode_ledger: ledger and packets! macro disagree\n")
    for op in missing:
        print(f"  wired but missing from ledger: 0x{op} => {names(macro[op])}")
    for op in extra:
        print(f"  in ledger but not wired: 0x{op} => {names(ledger[op])}")
    for op in renamed:
        print(f"  name mismatch 0x{op}: macro={names(macro[op])} ledger={names(ledger[op])}")
    for op, name in turned:
        print(
            f"  direction mismatch 0x{op} {name}: "
            f"macro={macro[op][name]} ledger={ledger[op][name]}"
        )
    print("\nUpdate docs/protocol/opcodes.md to match packets/src/lib.rs.")
    return 1


if __name__ == "__main__":
    sys.exit(main())
