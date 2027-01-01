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

Our own planning is not in the repository either, so a name that only leads there
is a hit too (`PLANNING`): a section of the concept, a number of the plan.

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
}

FOREIGN = re.compile(r"\[F\s[^\]]*\]")
PATH = re.compile(r"[\w./-]*\bdocs/[\w./*-]*")
PLANNING = re.compile(
    r"\bKONZEPT/\d*|\bPLAN [A-Z]\d[\w.]*|\bC-BESCHLUSS\b|\bC Nachtrag\b|\bA\d+[a-z]? §"
)


def find(text: str) -> list[tuple[int, str]]:
    """The (line, path) of every `docs/...` of ours in a text."""
    ours = FOREIGN.sub(lambda mark: "\n" * mark[0].count("\n"), text)
    return [
        (number, path)
        for number, line in enumerate(ours.splitlines(), 1)
        if "docs/" in line
        for path in (token.lstrip("./").rstrip(".") for token in PATH.findall(line))
        if path.startswith("docs/")
    ]


def planning(text: str) -> list[tuple[int, str]]:
    """The (line, name) of every place in our own planning that a text names."""
    return [
        (number, name)
        for number, line in enumerate(text.splitlines(), 1)
        for name in PLANNING.findall(line)
    ]


def carried(path: str, documents: list[str]) -> bool:
    """Whether the path is a document, a directory with one in it or a pattern that fits one."""
    name = path.rstrip("/").replace("xxxx", "*")  # `adr-xxxx-*.md` stands for any number
    return any(
        fnmatchcase(document, name) or document.startswith(name + "/") for document in documents
    )


def scan(root: Path) -> tuple[int, list[tuple[str, int, str]]]:
    """How many paths the tracked text files name, and the (file, line, name) of each hit."""

    def git(*args: str) -> list[str]:
        run = subprocess.run(["git", *args], cwd=root, capture_output=True, text=True, check=True)
        return run.stdout.split("\0")[:-1]

    documents = git("ls-files", "-z", "docs")
    count, missing = 0, []
    for file in git("grep", "-I", "-l", "-z", ""):
        if file in ALLOWED:
            continue
        text = (root / file).read_text(errors="replace")
        paths = find(text)
        count += len(paths)
        gone = [hit for hit in paths if not carried(hit[1], documents)]
        missing += [(file, *hit) for hit in sorted(gone + planning(text))]
    return count, missing


def main(root: Path = ROOT) -> int:
    count, missing = scan(root)
    if not missing:
        print(f"check_doc_references: OK ({count} paths under docs/, all of them here)")
        return 0
    print(f"check_doc_references: {len(missing)} places name a document that is not here\n")
    for file, number, name in missing:
        print(f"  {file}:{number}  {name}")
    print(
        "\nName a document of this repository, or drop the path and keep the sentence with"
        "\nits evidence (CONTRIBUTING.md, \"A comment names only documents that are here\")."
    )
    return 1


if __name__ == "__main__":
    sys.exit(main())
