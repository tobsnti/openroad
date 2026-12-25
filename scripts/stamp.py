#!/usr/bin/env python3
"""The data stamp line for a PR text (KONZEPT/07 §7.4.3).

    Datenstempel: 2026-12-23 33da32fa manifest=ab12cd34 pk2=9f8e7d6c tests=daten:41/41,db:9/9

A data-dependent test only counts as green with this line in the PR text. It
names the date, the head the stamp is valid for, the first eight characters of
the SHA-256 of `manifest.json` (written by `tools/data_manifest` next to the
server's data folder) and of the PK2 stamp (`data_manifest --pk2`), and the
tests that ran as `<prefix>:<ran>/<listed>`. Fields without a source are left
out, never made up.

Run: `python3 scripts/stamp.py [--manifest FILE] [--pk2 HEX] [--tests LIST]
[--korpus N/M] [--pruefstand RUN] [--schreibrate TX_S]`
"""

import argparse
import datetime
import hashlib
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def short_hash_of_file(path: Path) -> str:
    """`fehlt` for a manifest that is not there: the server then runs on
    unchecked data, and a stamp saying so counts as no evidence (E-11)."""
    if not path.is_file():
        return "fehlt"
    n = unlisted(path)
    return hashlib.sha256(path.read_bytes()).hexdigest()[:8] + (f"+ungelistet:{n}" if n else "")


def unlisted(manifest: Path) -> int:
    """How many files the data folder has that its manifest does not list: the server reads those it knows, so a stamp
    with them counts as no evidence either. The folder is the one next to the manifest that has the first listed file;
    names beginning with `.` are no data (`sro_textdata::manifest`)."""
    listed = json.loads(manifest.read_text()).get("files", {})
    for folder in manifest.parent.iterdir():
        if listed and (folder / min(listed)).is_file():
            found = (p.relative_to(folder) for p in folder.rglob("*") if p.is_file())
            return sum(p.as_posix() not in listed and not any(part.startswith(".") for part in p.parts) for p in found)
    return 0


def stamp(date: str, commit: str, manifest=None, pk2=None, tests=None, korpus=None,
          pruefstand=None, schreibrate=None) -> str:
    fields = [
        ("manifest", short_hash_of_file(Path(manifest)) if manifest else None),
        ("pk2", pk2[:8] if pk2 else None),
        ("tests", tests),
        ("korpus", korpus),
        ("pruefstand", pruefstand),
        ("schreibrate", schreibrate),
    ]
    parts = [f"{name}={value}" for name, value in fields if value]
    return " ".join(["Datenstempel:", date, commit, *parts])


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    for name in ("manifest", "pk2", "tests", "korpus", "pruefstand", "schreibrate"):
        ap.add_argument(f"--{name}")
    args = ap.parse_args(argv)
    commit = subprocess.run(
        ["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, capture_output=True, text=True, check=True
    ).stdout.strip()
    print(stamp(datetime.date.today().isoformat(), commit, **vars(args)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
