#!/usr/bin/env python3
"""Every `docs/...` that a file names is in the repository.

A path to a document that is not here sends its reader looking for nothing, and
it looks like evidence. So a `docs/...` in a tracked text file has to be a
tracked file, a directory with one in it, or a pattern such as `docs/*.md` that
fits one.

Not read as a path of ours:
- a path in the mark of a foreign source, `[F <source>, <version>: docs/...]`,
  which is a place in that source;
- a path with a name in front, `<repository>/docs/...`;
- the files in `ALLOWED`, each with its reason.

Run: `python3 scripts/check_doc_references.py`
"""

import re
import subprocess
import sys
from fnmatch import fnmatchcase
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# Files that may name a document that is not here, with the reason.
ALLOWED = {
    ".gitignore": "names local directories to keep them out",
    "scripts/re/harvest_db_schema.py": "an error message names a local document",
}

FOREIGN = re.compile(r"\[F\s[^\]]*\]")
PATH = re.compile(r"[\w./-]*\bdocs/[\w./*-]*")


def find(text: str) -> list[tuple[int, str]]:
    """The (line, path) of every `docs/...` of ours in a text."""
    ours = FOREIGN.sub(lambda mark: "\n" * mark[0].count("\n"), text)
    return [
        (number, path)
        for number, line in enumerate(ours.splitlines(), 1)
        for path in (token.lstrip("./").rstrip(".") for token in PATH.findall(line))
        if path.startswith("docs/")
    ]


def carried(path: str, documents: list[str]) -> bool:
    """Whether the path is a document, a directory with one in it or a pattern that fits one."""
    name = path.rstrip("/").replace("xxxx", "*")  # `adr-xxxx-*.md` stands for any number
    return any(
        fnmatchcase(document, name) or document.startswith(name + "/") for document in documents
    )


def scan(root: Path) -> tuple[int, list[tuple[str, int, str]]]:
    """How many paths the tracked text files name, and the (file, line, path) of those not here."""

    def git(*args: str) -> list[str]:
        run = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, check=True)
        return run.stdout.split("\0")[:-1]

    documents = git("ls-files", "-z", "docs")
    named = [
        (file, number, path)
        for file in git("grep", "-I", "-l", "-z", "docs/")
        if file not in ALLOWED
        for number, path in find((root / file).read_text(errors="replace"))
    ]
    return len(named), [hit for hit in named if not carried(hit[2], documents)]


def main(root: Path = ROOT) -> int:
    count, missing = scan(root)
    if not missing:
        print(f"check_doc_references: OK ({count} paths under docs/, all of them here)")
        return 0
    print(f"check_doc_references: {len(missing)} of {count} paths under docs/ are not here\n")
    for file, number, path in missing:
        print(f"  {file}:{number}  {path}")
    print(
        "\nName a document of this repository, or drop the path and keep the sentence with"
        "\nits evidence (CONTRIBUTING.md, \"A comment names only documents that are here\")."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
