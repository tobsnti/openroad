#!/usr/bin/env python3
"""Tests for check_provenance.py - stdlib unittest, no cargo, no deps.

Run: `python3 scripts/test_check_provenance.py` (also run by `make re-tools`).

Headers are built from parts, so this file carries none itself.
"""

import importlib.util
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location(
    "check_provenance", Path(__file__).with_name("check_provenance.py")
)
cp = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(cp)

ORIGIN = "Herkunft" + ": "
LICENCE = "Liz" + "enz: "
COMMIT = "e404152d5"


def origin(licence: str, commit: str = COMMIT) -> str:
    return f"// {ORIGIN}skrillax/server, {commit}, src/x.rs; {LICENCE}{licence}\n"


def scan(planted: dict) -> list:
    with tempfile.TemporaryDirectory() as tmp:
        for path, text in planted.items():
            (Path(tmp) / path).parent.mkdir(parents=True, exist_ok=True)
            (Path(tmp) / path).write_text(text)
        return cp.scan(Path(tmp), sorted(planted))


class TestAgplBoundary(unittest.TestCase):
    def test_agpl_origin_line_outside_server_and_tools_is_red(self):
        found = scan({"packets/src/x.rs": origin("AGPL-3.0") + "fn f() {}\n"})
        self.assertEqual(found, ["packets/src/x.rs: AGPL text outside server/ and tools/"])

    def test_agpl_spdx_line_outside_server_and_tools_is_red(self):
        spdx = "// SPDX-License-Identifier" + ": AGPL-3.0-only\n"
        found = scan({"client/src/x.rs": origin("AGPL-3.0") + spdx})
        self.assertEqual(found, ["client/src/x.rs: AGPL text outside server/ and tools/"])

    def test_the_same_header_is_green_in_server_and_tools(self):
        for top in ("server", "tools"):
            self.assertEqual(scan({f"{top}/src/x.rs": origin("AGPL-3.0")}), [])

    def test_dbad_and_mit_are_green_everywhere(self):
        for licence in ("DBAD", "MIT"):
            self.assertEqual(scan({"packets/src/x.rs": origin(licence)}), [])


class TestOriginLineIsRequired(unittest.TestCase):
    def test_a_ported_from_header_without_an_origin_line_is_red(self):
        found = scan({"packets/src/x.rs": "// Ported from go-sro's handler.\nfn f() {}\n"})
        self.assertEqual(len(found), 1)
        self.assertIn("packets/src/x.rs: ported, but no `Herkunft:", found[0])

    def test_a_name_then_derived_from_header_is_red(self):
        found = scan({"sro_net/src/x.rs": "// Blowfish, derived from upstream\n"})
        self.assertEqual(len(found), 1)

    def test_an_origin_line_without_a_commit_does_not_count(self):
        text = f"// {ORIGIN}go-sro, handler.go; {LICENCE}DBAD\n// Ported from go-sro\n"
        self.assertEqual(len(scan({"packets/src/x.rs": text})), 1)

    def test_an_origin_line_with_a_commit_is_green(self):
        text = "// Ported from go-sro\n" + origin("DBAD")
        self.assertEqual(scan({"packets/src/x.rs": text}), [])

    def test_a_foreign_spdx_line_needs_an_origin_line(self):
        text = "// SPDX-License-Identifier" + ": MIT\n"
        self.assertEqual(len(scan({"packets/src/x.rs": text})), 1)

    def test_ordinary_prose_with_derived_from_is_not_a_port(self):
        text = "//! the size is derived from the layout\n//! re-derived from the tile\n"
        self.assertEqual(scan({"client/src/x.rs": text}), [])

    def test_only_the_header_is_read(self):
        text = "fn f() {}\n" * cp.HEADER_LINES + "// Ported from go-sro\n"
        self.assertEqual(scan({"client/src/x.rs": text}), [])


class TestUnmarked(unittest.TestCase):
    PATH = next(iter(cp.UNMARKED))

    def test_a_listed_file_is_green_while_it_still_has_no_origin_line(self):
        self.assertEqual(scan({self.PATH: "// Ported from upstream\n"}), [])

    def test_a_listed_file_that_got_its_line_must_leave_the_list(self):
        found = scan({self.PATH: origin("MIT")})
        self.assertEqual(len(found), 1)
        self.assertIn("remove the entry", found[0])


if __name__ == "__main__":
    unittest.main()
