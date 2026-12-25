#!/usr/bin/env python3
"""Ratchets: counted patterns whose ceiling may only go down.

`scripts/ratchets.toml` holds one `[[ratsche]]` table per ratchet: a glob over
the tracked files, a regex counted per match, and the ceiling (`grenze`) that
is the count today. A count above the ceiling fails; a count below it fails too and
names the new ceiling, which goes in the same change. `--gegen <basis>` fails when a
ceiling is higher than in `<basis>:scripts/ratchets.toml` or an entry is gone.
`test_ratchets.py` plants a match in a temp tree and expects red, then removes
it and expects green.

Fields: name, gruppe, glob (one pattern or a list), regex, ohne (exclude globs), bis_testmodul (count
only the text before the first `#[cfg(test)] mod`), je_datei (one count per file
whose whole text matches, instead of one per match), je_test with marke (one count
per `#[test]` whose unit matches and does not contain the text `marke`), grenze, ziel, herkunft,
pflanze = { datei, zeile } (a file that matches the glob and a line that
matches the regex; used by the self-test).

Run: `python3 scripts/ratchets.py [--gegen <basis>]`
"""

from __future__ import annotations

import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOML = Path(__file__).with_name("ratchets.toml")
SHOWN = 20
# A `#[cfg(test)]` on a lone const or fn is not the end of the code.
TEST_MODULE = re.compile(r"#\[cfg\(test\)\]\s*(?:pub(?:\([a-z]+\))?\s+)?mod\b")
REQUIRED = ("name", "glob", "regex", "grenze", "ziel", "herkunft", "pflanze")


def parse(text: str) -> list[dict]:
    """The `[[ratsche]]` tables of a TOML file.

    Only the subset the file uses: `key = value` with a quoted string, an
    integer, a boolean, an array of strings or an inline table of strings.
    Anything else is an error, so a typo cannot silently drop a field.
    (`tomllib` needs Python 3.11; the gate runs on whatever `python3` is.)
    """
    tables: list[dict] = []
    for number, raw in enumerate(text.splitlines(), 1):
        line = re.sub(r"\s+#[^'\"]*$", "", raw).strip()
        if not line or line.startswith("#"):
            continue
        if line == "[[ratsche]]":
            tables.append({})
            continue
        key = re.fullmatch(r"([a-z_]+)\s*=\s*(.+)", line)
        if not key or not tables:
            raise ValueError(f"ratchets.toml:{number}: cannot read `{raw}`")
        tables[-1][key[1]] = value(key[2], number)
    return tables


def string(token: str) -> str | None:
    if len(token) >= 2 and token[0] == token[-1] == "'":
        return token[1:-1]
    if len(token) >= 2 and token[0] == token[-1] == '"':
        return bytes(token[1:-1], "utf-8").decode("unicode_escape")
    return None


def value(token: str, number: int):
    token = token.strip()
    if token in ("true", "false"):
        return token == "true"
    if re.fullmatch(r"\d+", token):
        return int(token)
    if (text := string(token)) is not None:
        return text
    if token.startswith("[") and token.endswith("]"):
        items = re.findall(r"""'[^']*'|"(?:[^"\\]|\\.)*\"""", token[1:-1])
        if re.sub(r"[\s,]", "", re.sub(r"""'[^']*'|"(?:[^"\\]|\\.)*\"""", "", token[1:-1])):
            raise ValueError(f"ratchets.toml:{number}: array of strings expected")
        return [string(i) for i in items]
    if token.startswith("{") and token.endswith("}"):
        pair = r"""([a-z_]+)\s*=\s*('[^']*'|"(?:[^"\\]|\\.)*")"""
        pairs = re.findall(pair, token[1:-1])
        if re.sub(r"[\s,]", "", re.sub(pair, "", token[1:-1])):
            raise ValueError(f"ratchets.toml:{number}: inline table of strings expected")
        return {k: string(v) for k, v in pairs}
    raise ValueError(f"ratchets.toml:{number}: cannot read value `{token}`")


def load(path: Path = TOML) -> list[dict]:
    ratchets = parse(path.read_text(encoding="utf-8"))
    names = set()
    for r in ratchets:
        label = r.get("name", "?")
        missing = [f for f in REQUIRED if f not in r]
        if missing:
            raise ValueError(f"ratchet {label}: missing {', '.join(missing)}")
        if r["name"] in names:
            raise ValueError(f"ratchet {label}: name used twice")
        names.add(r["name"])
    return ratchets


def glob_match(pattern: str, path: str) -> bool:
    """`*` stays inside a path part, `**` crosses parts."""
    out = ""
    i = 0
    while i < len(pattern):
        if pattern.startswith("**/", i):
            out += "(?:.*/)?"
            i += 3
        elif pattern.startswith("**", i):
            out += ".*"
            i += 2
        elif pattern[i] == "*":
            out += "[^/]*"
            i += 1
        elif pattern[i] == "?":
            out += "[^/]"
            i += 1
        else:
            out += re.escape(pattern[i])
            i += 1
    return re.fullmatch(out, path) is not None


def tracked(root: Path) -> list[str]:
    listed = subprocess.run(
        ["git", "ls-files", "-z"], cwd=root, capture_output=True, check=True
    ).stdout.decode()
    return [p for p in listed.split("\0") if p]


def test_units(text: str) -> list[tuple[int, str]]:
    """Each `#[test]` with its doc comment and body, as (line of `#[test]`, text).

    A unit runs from the doc comment and attributes above its `#[test]` to the
    next unit, so a helper between two tests counts with the one before it.
    """
    lines = text.splitlines()
    tests = [i for i, line in enumerate(lines) if line.strip() == "#[test]"]
    starts = []
    for t in tests:
        d = t
        while d > 0 and lines[d - 1].strip().startswith(("///", "#[")):
            d -= 1
        starts.append(d)
    ends = starts[1:] + [len(lines)]
    return [(t + 1, "\n".join(lines[d:e])) for t, d, e in zip(tests, starts, ends)]


def count(root: Path, ratchet: dict, files: list[str]) -> list[tuple[str, int]]:
    """Every match as (path, line); one entry per match, not per line."""
    pattern = re.compile(ratchet["regex"])
    hits = []
    for path in files:
        globs = ratchet["glob"] if isinstance(ratchet["glob"], list) else [ratchet["glob"]]
        if not any(glob_match(g, path) for g in globs):
            continue
        if any(glob_match(g, path) for g in ratchet.get("ohne", [])):
            continue
        data = (root / path).read_bytes()
        if b"\0" in data:
            continue
        text = data.decode(errors="replace")
        if ratchet.get("bis_testmodul"):
            text = TEST_MODULE.split(text, 1)[0]
        if ratchet.get("je_test"):
            hits += [
                (path, line)
                for line, unit in test_units(text)
                if pattern.search(unit) and ratchet["marke"] not in unit
            ]
            continue
        if ratchet.get("je_datei"):
            if pattern.search(text):
                hits.append((path, 1))
            continue
        for number, line in enumerate(text.splitlines(), 1):
            hits += [(path, number)] * len(pattern.findall(line))
    return hits


def check(root: Path, ratchets: list[dict], files: list[str]) -> tuple[int, list[str]]:
    """(exit code, output lines)."""
    code = 0
    out = []
    for r in ratchets:
        hits = count(root, r, files)
        out.append(f"{r['name']}: {len(hits)} / {r['grenze']}")
        if len(hits) > r["grenze"]:
            code = 1
            out += [f"  {p}:{n}" for p, n in hits[:SHOWN]]
            if len(hits) > SHOWN:
                out.append(f"  ... {len(hits) - SHOWN} more")
        elif len(hits) < r["grenze"]:
            code = 1
            out.append(f"  set grenze to {len(hits)} in scripts/ratchets.toml (same change)")
    return code, out


def raised(now: list[dict], base: list[dict]) -> list[str]:
    """Ratchets whose ceiling went up or that were removed, against `base`."""
    by_name = {r["name"]: r for r in now}
    found = []
    for old in base:
        new = by_name.get(old["name"])
        if new is None:
            found.append(f"{old['name']}: entry removed")
        elif new["grenze"] > old["grenze"]:
            found.append(f"{old['name']}: grenze {old['grenze']} -> {new['grenze']}")
    return found


def main(argv: list[str]) -> int:
    ratchets = load()
    code, out = check(ROOT, ratchets, tracked(ROOT))
    if "--gegen" in argv:
        basis = argv[argv.index("--gegen") + 1]
        old = subprocess.run(
            ["git", "show", f"{basis}:scripts/ratchets.toml"],
            cwd=ROOT, capture_output=True, text=True,
        )
        base = parse(old.stdout) if old.returncode == 0 else []
        for line in raised(ratchets, base):
            code = 1
            out.append(f"ratchet may only go down: {line}")
    print("\n".join(out))
    return code


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
