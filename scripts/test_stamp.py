#!/usr/bin/env python3
"""Tests for stamp.py - stdlib unittest, no deps.

Run: `python3 scripts/test_stamp.py` (also run by `make re-tools`).
"""

import importlib.util
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location("stamp", Path(__file__).with_name("stamp.py"))
stamp = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(stamp)


class TestStamp(unittest.TestCase):
    def test_a_changed_manifest_changes_the_stamp(self):
        with tempfile.TemporaryDirectory() as tmp:
            manifest = Path(tmp) / "manifest.json"
            manifest.write_text('{"files": {"a": "1"}}')
            before = stamp.stamp("2026-12-23", "abcd1234", manifest=manifest)
            self.assertEqual(before, stamp.stamp("2026-12-23", "abcd1234", manifest=manifest))
            manifest.write_text('{"files": {"a": "2"}}')
            self.assertNotEqual(before, stamp.stamp("2026-12-23", "abcd1234", manifest=manifest))

    def test_a_missing_manifest_is_named_not_hashed(self):
        with tempfile.TemporaryDirectory() as tmp:
            line = stamp.stamp("2026-12-23", "abcd1234", manifest=Path(tmp) / "manifest.json")
            self.assertIn(" manifest=fehlt", line)

    def test_a_file_the_manifest_does_not_list_is_counted(self):
        with tempfile.TemporaryDirectory() as tmp:
            manifest, data = Path(tmp) / "manifest.json", Path(tmp) / "textdata"
            data.mkdir()
            manifest.write_text('{"files": {"a.txt": {}}}')
            for name in ("a.txt", ".DS_Store"):
                (data / name).write_text("x")
            self.assertNotIn("ungelistet", stamp.stamp("2026-12-23", "abcd1234", manifest=manifest))
            (data / "refdropgold.tsv").write_text("x")
            self.assertRegex(stamp.stamp("2026-12-23", "abcd1234", manifest=manifest), r" manifest=[0-9a-f]{8}\+ungelistet:1$")

    def test_the_line_has_the_documented_shape(self):
        with tempfile.TemporaryDirectory() as tmp:
            manifest = Path(tmp) / "manifest.json"
            manifest.write_text("{}")
            line = stamp.stamp(
                "2026-12-23", "abcd1234", manifest=manifest, pk2="9f8e7d6c5b4a", tests="daten:41/41,db:9/9"
            )
        self.assertRegex(
            line,
            r"^Datenstempel: 2026-12-23 abcd1234 manifest=[0-9a-f]{8} pk2=9f8e7d6c tests=daten:41/41,db:9/9$",
        )

    def test_fields_without_a_source_are_left_out(self):
        self.assertEqual(stamp.stamp("2026-12-23", "abcd1234"), "Datenstempel: 2026-12-23 abcd1234")


if __name__ == "__main__":
    unittest.main()
