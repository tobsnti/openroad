#!/usr/bin/env python3
"""Tests for ratchets.py - stdlib unittest, no cargo, no deps.

Run: `python3 scripts/test_ratchets.py` (also run by `make re-tools`).

Every ratchet in ratchets.toml is exercised through its own `pflanze`: one
planted match in a temp tree must count exactly 1, go red against a ceiling of
0, and go green once the file is gone. A count below the ceiling is red too.
"""

import importlib.util
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location(
    "ratchets", Path(__file__).with_name("ratchets.py")
)
ratchets = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(ratchets)


def tree(root: Path, planted: dict) -> list:
    """Write `planted` (path -> text) under `root`; return the file list."""
    for path, text in planted.items():
        (root / path).parent.mkdir(parents=True, exist_ok=True)
        (root / path).write_text(text)
    return sorted(planted)


class TestEveryRatchet(unittest.TestCase):
    def test_planted_match_is_red_and_removed_match_is_green(self):
        for r in ratchets.load():
            with self.subTest(ratchet=r["name"]), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                plant = r["pflanze"]
                files = tree(root, {plant["datei"]: plant["zeile"] + "\n"})
                self.assertEqual(len(ratchets.count(root, r, files)), 1)

                at_zero = dict(r, grenze=0)
                code, out = ratchets.check(root, [at_zero], files)
                self.assertEqual(code, 1, out)
                self.assertEqual(out[0], f"{r['name']}: 1 / 0")

                (root / plant["datei"]).unlink()
                code, out = ratchets.check(root, [at_zero], [])
                self.assertEqual((code, out), (0, [f"{r['name']}: 0 / 0"]))


class TestCheck(unittest.TestCase):
    RATCHET = {
        "name": "demo", "glob": "src/**/*.rs", "regex": r"bad\(",
        "ohne": ["src/skip/**"], "grenze": 2, "ziel": 0,
        "herkunft": "test", "pflanze": {},
    }

    def run_check(self, planted: dict, **change):
        with tempfile.TemporaryDirectory() as tmp:
            files = tree(Path(tmp), planted)
            return ratchets.check(Path(tmp), [dict(self.RATCHET, **change)], files)

    def test_at_the_ceiling_is_green_and_prints_ist_slash_grenze(self):
        code, out = self.run_check({"src/a.rs": "bad( bad(\n"})
        self.assertEqual((code, out), (0, ["demo: 2 / 2"]))

    def test_above_the_ceiling_is_red_and_lists_the_matches(self):
        code, out = self.run_check({"src/a.rs": "x\nbad(\n", "src/b/c.rs": "bad( bad(\n"})
        self.assertEqual(code, 1)
        self.assertEqual(out, ["demo: 3 / 2", "  src/a.rs:2", "  src/b/c.rs:1", "  src/b/c.rs:1"])

    def test_below_the_ceiling_is_red_and_names_the_new_ceiling(self):
        code, out = self.run_check({"src/a.rs": "bad(\n"})
        self.assertEqual(code, 1)
        self.assertEqual(out[0], "demo: 1 / 2")
        self.assertIn("set grenze to 1", out[1])

    def test_excluded_and_unmatched_paths_are_not_counted(self):
        code, out = self.run_check(
            {"src/skip/a.rs": "bad(\n", "other/a.rs": "bad(\n", "src/a.txt": "bad(\n"},
            grenze=0,
        )
        self.assertEqual((code, out), (0, ["demo: 0 / 0"]))

    def test_bis_testmodul_counts_only_text_before_the_test_module(self):
        code, out = self.run_check(
            {"src/a.rs": "bad(\n#[cfg(test)]\nmod tests {\nbad(\n}\n"},
            bis_testmodul=True,
            grenze=1,
        )
        self.assertEqual((code, out), (0, ["demo: 1 / 1"]))

    def test_a_test_only_item_does_not_end_the_counted_text(self):
        code, out = self.run_check(
            {"src/a.rs": "#[cfg(test)]\nconst T: u8 = 1;\nbad(\n"}, bis_testmodul=True, grenze=1
        )
        self.assertEqual((code, out), (0, ["demo: 1 / 1"]))

    def test_je_datei_counts_each_matching_file_once(self):
        code, out = self.run_check(
            {"src/a.rs": "bad(\nbad(\n", "src/b.rs": "bad(\n", "src/c.rs": "fine\n"},
            je_datei=True,
            grenze=2,
        )
        self.assertEqual((code, out), (0, ["demo: 2 / 2"]))

    def test_je_datei_with_a_negative_lookahead_counts_files_lacking_a_text(self):
        code, out = self.run_check(
            {"src/a.rs": "derive(Row)\n", "src/b.rs": "plain\n"},
            je_datei=True,
            regex=r"\A(?![\s\S]*derive\(Row\))",
            grenze=1,
        )
        self.assertEqual((code, out), (0, ["demo: 1 / 1"]))

    def test_glob_star_stays_in_a_part_and_double_star_crosses(self):
        self.assertTrue(ratchets.glob_match("a/*.rs", "a/b.rs"))
        self.assertFalse(ratchets.glob_match("a/*.rs", "a/b/c.rs"))
        self.assertTrue(ratchets.glob_match("a/**/*.rs", "a/b/c.rs"))
        self.assertTrue(ratchets.glob_match("a/**/*.rs", "a/c.rs"))


class TestCeilingNeverRises(unittest.TestCase):
    OLD = [{"name": "a", "grenze": 5}, {"name": "b", "grenze": 3}]

    def test_equal_lower_and_new_entries_are_fine(self):
        now = [{"name": "a", "grenze": 5}, {"name": "b", "grenze": 2}, {"name": "c", "grenze": 9}]
        self.assertEqual(ratchets.raised(now, self.OLD), [])

    def test_ceiling_plus_one_is_red(self):
        now = [{"name": "a", "grenze": 6}, {"name": "b", "grenze": 3}]
        self.assertEqual(ratchets.raised(now, self.OLD), ["a: grenze 5 -> 6"])

    def test_a_removed_entry_is_red(self):
        self.assertEqual(ratchets.raised([{"name": "a", "grenze": 5}], self.OLD), ["b: entry removed"])


class TestParse(unittest.TestCase):
    def test_reads_the_value_shapes_of_the_file(self):
        text = (
            "# note\n[[ratsche]]\nname = \"x\"\nregex = 'a\\(\\t'\nohne = [\"a/**\", 'b']\n"
            "grenze = 4  # now\nbis_testmodul = true\n"
            "pflanze = { datei = \"f.rs\", zeile = \"l\\\\t\" }\n"
        )
        (table,) = ratchets.parse(text)
        self.assertEqual(table["name"], "x")
        self.assertEqual(table["regex"], "a\\(\\t")
        self.assertEqual(table["ohne"], ["a/**", "b"])
        self.assertEqual((table["grenze"], table["bis_testmodul"]), (4, True))
        self.assertEqual(table["pflanze"], {"datei": "f.rs", "zeile": "l\\t"})

    def test_unreadable_lines_are_errors(self):
        with self.assertRaises(ValueError):
            ratchets.parse("[[ratsche]]\ngrenze 4\n")
        with self.assertRaises(ValueError):
            ratchets.parse("[[ratsche]]\ngrenze = 4.5\n")

    def test_a_missing_field_is_an_error(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "r.toml"
            path.write_text('[[ratsche]]\nname = "x"\n')
            with self.assertRaises(ValueError):
                ratchets.load(path)


class TestJeTest(unittest.TestCase):
    """`je_test`: one count per test with fixed bytes and no witness line."""

    RATCHET = {
        "name": "bytes", "glob": "src/*.rs", "regex": r"&\[\d", "je_test": True,
        "marke": "Witness:", "grenze": 1, "ziel": 0, "herkunft": "test", "pflanze": {},
    }
    UNMARKED = "/// Reads the body.\n#[test]\nfn a() {\n    read(&[1, 2]);\n}\n"
    MARKED = "/// Witness: capture, `x.log`.\n#[test]\nfn b() {\n    read(&[3]);\n}\n"
    NO_BYTES = "#[test]\nfn c() {\n    read(&body());\n}\n"

    def hits(self, text: str) -> list:
        with tempfile.TemporaryDirectory() as tmp:
            files = tree(Path(tmp), {"src/a.rs": text})
            return ratchets.count(Path(tmp), self.RATCHET, files)

    def test_a_byte_test_without_witness_counts_once_at_its_test_line(self):
        self.assertEqual(self.hits(self.MARKED + self.UNMARKED + self.NO_BYTES), [("src/a.rs", 7)])

    def test_a_witness_line_in_the_doc_comment_takes_the_test_out(self):
        self.assertEqual(self.hits(self.MARKED), [])


if __name__ == "__main__":
    unittest.main()
