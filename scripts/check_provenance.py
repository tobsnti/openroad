#!/usr/bin/env python3
"""Gate on where ported code came from (CONTRIBUTING.md, "Ported code says where it came from").

A file that takes code from another project opens with a comment line

    // Herkunft: <repository>, <commit>, <file>; Lizenz: <licence>

(`#` in scripts). Two things fail the gate:
- AGPL text outside `server/` and `tools/`: an origin line whose licence names
  AGPL, or an `SPDX-License-Identifier: AGPL...` line. DBAD, MIT and GPL
  sources may go anywhere, with their origin line.
- A file that says it is ported (a header comment starting "Ported from",
  "Derived from", "Adapted from" or "<Name>, derived from"; or an SPDX line
  other than GPL-3.0-or-later) and has no origin line with a commit hash.
`UNMARKED` lists files that were ported before the gate; an entry that no
longer needs its place is an error, so the list only shrinks.

Run: `python3 scripts/check_provenance.py`
"""

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
HEADER_LINES = 30
AGPL_ALLOWED = ("server/", "tools/")

# Ported before the gate, no origin line yet: path -> what it is.
UNMARKED = {
    "sro_formats/src/pk2/blowfish.rs": "Blowfish after RustCrypto block-ciphers, Apache-2.0 OR MIT",
    "sro_net/src/blowfish.rs": "Blowfish after RustCrypto block-ciphers, Apache-2.0 OR MIT",
    "scripts/re/safe-analyze.sh": "same-owner sibling workspace sro-rs-client",
}

COMMENT = re.compile(r"\s*(?://[/!]?|#|/\*+|\*)\s?(.*)")
ORIGIN = re.compile(r"Herkunft:\s*(?P<quelle>.+?)\s*[;,]?\s*Lizenz:\s*(?P<lizenz>.+)")
COMMIT = re.compile(r"\b[0-9a-f]{7,40}\b")
SPDX = re.compile(r"SPDX-License-Identifier:\s*(?P<id>\S+)")
PORTED = re.compile(
    r"(?:Ported|Derived|Adapted) from\b|[A-Z][\w-]*(?: [\w-]+)?, (?:ported|derived|adapted) from\b"
)


def header(text: str) -> list[str]:
    """The comment text of the first lines of a file."""
    lines = []
    for raw in text.splitlines()[:HEADER_LINES]:
        m = COMMENT.fullmatch(raw)
        if m:
            lines.append(m[1])
    return lines


def judge(path: str, text: str) -> tuple[list[str], bool]:
    """(problems, needs_unmarked): what is wrong with one file, and whether it
    would be wrong without an `UNMARKED` entry."""
    lines = header(text)
    origins = [m for m in map(ORIGIN.search, lines) if m]
    spdx = [m["id"] for m in map(SPDX.search, lines) if m]
    problems = []
    agpl = any("AGPL" in m["lizenz"].upper() for m in origins) or any(
        i.upper().startswith("AGPL") for i in spdx
    )
    if agpl and not path.startswith(AGPL_ALLOWED):
        problems.append("AGPL text outside server/ and tools/")
    ported = bool(spdx and any(i != "GPL-3.0-or-later" for i in spdx)) or any(
        PORTED.match(line) for line in lines
    )
    marked = any(COMMIT.search(m["quelle"]) for m in origins)
    if ported and not marked:
        return problems, True
    return problems, False


def scan(root: Path, files: list[str]) -> list[str]:
    found = []
    unmarked_used = set()
    for path in files:
        data = (root / path).read_bytes()
        if b"\0" in data:
            continue
        problems, needs = judge(path, data.decode(errors="replace"))
        found += [f"{path}: {p}" for p in problems]
        if needs and path in UNMARKED:
            unmarked_used.add(path)
        elif needs:
            found.append(f"{path}: ported, but no `Herkunft: <repo>, <commit>, <file>; Lizenz: <licence>` line")
    found += [
        f"{path}: listed in UNMARKED but no longer needs it; remove the entry"
        for path in sorted(set(UNMARKED) - unmarked_used)
        if path in files
    ]
    return found


def tracked(root: Path) -> list[str]:
    listed = subprocess.run(
        ["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True
    ).stdout.decode()
    return [p for p in listed.split("\0") if p]


def main() -> int:
    found = scan(ROOT, tracked(ROOT))
    if not found:
        print(f"check_provenance: OK ({len(UNMARKED)} files ported before the gate, listed in UNMARKED)")
        return 0
    print("check_provenance: where ported code came from\n")
    print("\n".join(f"  {line}" for line in found))
    print(
        "\nPorted code opens with `// Herkunft: <repository>, <commit>, <file>; Lizenz: <licence>`."
        "\nAGPL text is only allowed in server/ and tools/ (CONTRIBUTING.md)."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
