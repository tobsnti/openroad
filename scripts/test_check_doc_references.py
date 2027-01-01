#!/usr/bin/env python3
"""Tests for check_doc_references.py - stdlib unittest, no cargo, no deps.

Run: `python3 scripts/test_check_doc_references.py` (also run by `make ci`).

The names are built from parts, so this file names no document itself.
"""

import contextlib
import importlib.util
import io
import subprocess
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location(
    "check_doc_references", Path(__file__).with_name("check_doc_references.py")
)
cdr = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(cdr)

DOCS = "docs" + "/"
HERE = DOCS + "here.md"
GONE = DOCS + "re/gone.md"
PLANS = ("KONZEPT" + "/06", "PLAN" + " M3.2d", "C-" + "BESCHLUSS", "C " + "Nachtrag", "A3" + " §")


class TestFind(unittest.TestCase):
    def test_a_path_is_found_with_its_line(self):
        text = f"/// See `{GONE}:12`.\n/// [Here](../{HERE}#part), {HERE} and {GONE}.\n"
        self.assertEqual(cdr.find(text), [(1, GONE), (2, HERE), (2, HERE), (2, GONE)])

    def test_a_place_in_another_repository_is_not_ours(self):
        text = f"/// [F other, 1a2b3c4: a.rs,\n/// {GONE}] and {GONE}\n/// other/{GONE}\n"
        self.assertEqual(cdr.find(text), [(2, GONE)])


class TestPlanning(unittest.TestCase):
    def test_a_name_of_our_own_planning_is_found_with_its_line(self):
        text = "".join(f"// An idea ({name} 6.1).\n" for name in PLANS)
        self.assertEqual(cdr.planning(text), list(enumerate(PLANS, 1)))

    def test_other_words_are_not_planning(self):
        self.assertEqual(cdr.planning("PLAN B, a plan, ADR 0015 §3, `A3`, C 3, Konzept"), [])


class TestCarried(unittest.TestCase):
    def test_a_file_a_directory_or_a_pattern_is_here_when_a_document_fits(self):
        documents = [HERE, DOCS + "adrs/adr-0001-rust.md"]
        for path in (HERE, DOCS, DOCS + "adrs/", DOCS + "*.md", DOCS + "adrs/adr-xxxx-*.md"):
            self.assertTrue(cdr.carried(path, documents), path)
        for path in (GONE, DOCS + "re/", DOCS + "her", DOCS + "net-*.md"):
            self.assertFalse(cdr.carried(path, documents), path)


class TestMain(unittest.TestCase):
    def check(self, comment: str) -> tuple[int, str]:
        """The exit code and the output for a repository of one document and one source file."""
        with tempfile.TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "docs").mkdir()
            (root / HERE).write_text("# Here\n")
            (root / "lib.rs").write_text(f"//! Idea.\n//! {comment}\n")
            for args in (["init", "-q"], ["add", "."]):
                subprocess.run(["git", *args], cwd=root, check=True)
            with contextlib.redirect_stdout(io.StringIO()) as out:
                code = cdr.main(root)
            return code, out.getvalue()

    def test_a_planted_dead_path_is_red_and_named(self):
        code, output = self.check(f"See {HERE} and {GONE}.")
        self.assertEqual(code, 1)
        self.assertIn(f"  lib.rs:2  {GONE}\n", output)
        self.assertNotIn(HERE, output)

    def test_a_planted_name_of_our_own_planning_is_red_and_named(self):
        code, output = self.check(f"The window ({PLANS[0]}).")
        self.assertEqual(code, 1)
        self.assertIn(f"  lib.rs:2  {PLANS[0]}\n", output)

    def test_living_paths_are_green(self):
        self.assertEqual(self.check(f"See {HERE}.")[0], 0)


if __name__ == "__main__":
    unittest.main()
