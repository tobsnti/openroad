#!/usr/bin/env python3
"""Tests for gate.py - stdlib unittest, no cargo, no deps.

Run: `python3 scripts/test_gate.py` (also run by `make re-tools`).
"""

import contextlib
import importlib.util
import io
import tempfile
import unittest
from pathlib import Path

_spec = importlib.util.spec_from_file_location("gate", Path(__file__).with_name("gate.py"))
gate = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(gate)

GOOD = (
    "client a: deserialize errors = 0, unhandled opcodes = none, spawn records: not read\n"
    "stub: not-handled = none\nstub: players joined = 1 (clients started: 1)\n"
)


class TestSmoke(unittest.TestCase):
    def test_a_clean_smoke_misses_nothing(self):
        self.assertEqual(gate.smoke_problems(GOOD, gate.SMOKE_OK), [])

    def test_a_deserialize_error_or_no_player_is_named(self):
        bad = GOOD.replace("errors = 0", "errors = 3").replace("joined = 1", "joined = 0")
        self.assertEqual(len(gate.smoke_problems(bad, gate.SMOKE_OK)), 2)

    def test_the_actions_run_also_needs_its_spawn_line(self):
        self.assertEqual(len(gate.smoke_problems(GOOD, gate.SMOKE_ACTIONS_OK)), 1)


class TestSpielbar(unittest.TestCase):
    LOG = "spielbar: angemeldet\nspielbar: position_geaendert\nspielbar: chat_gesendet\n"
    CI = "test plugins::hud::inventory::model::test::spielbar_the_inventory_key_opens_the_inventory ... ok\n"

    def test_all_four_steps_leave_nothing_missing(self):
        self.assertEqual(gate.spielbar_problems(self.LOG, self.CI), [])

    def test_a_missing_chat_event_is_named(self):
        log = self.LOG.replace("spielbar: chat_gesendet\n", "")
        self.assertEqual(gate.spielbar_problems(log, self.CI), ["spielbar: chat_gesendet"])

    def test_an_inventory_test_that_did_not_run_green_is_named(self):
        self.assertEqual(len(gate.spielbar_problems(self.LOG, self.CI.replace("ok", "FAILED"))), 1)
        self.assertEqual(len(gate.spielbar_problems(self.LOG, "")), 1)


class TestTags(unittest.TestCase):
    def test_the_smoke_tags_are_names_the_testbench_accepts(self):
        for tag in gate.TAGS:
            self.assertRegex(tag, r"^[A-Za-z0-9._-]+$")


class TestRun(unittest.TestCase):
    def run_gate(self, steps):
        with tempfile.TemporaryDirectory() as tmp:
            stand = Path(tmp) / "stand.tsv"
            gate.STAND = stand
            gate.steps = steps
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = gate.main(["small"])
                code2 = gate.main(["small"])
            return code, code2, stand.read_text().splitlines(), out.getvalue()

    def test_green_writes_one_line_per_run_under_one_header(self):
        def ok(_gate, quotes):
            gate.run_step("echo", ["echo", "hello"], quotes)

        code, _, lines, out = self.run_gate(ok)
        self.assertEqual(code, 0)
        self.assertEqual(lines[0], gate.HEADER)
        self.assertEqual(len(lines), 3)
        self.assertTrue(lines[1].split("\t")[3:4] == ["small"] and lines[1].endswith("gruen"))
        self.assertIn("-- echo\nhello", out)

    def test_a_failing_step_is_red_and_named(self):
        def bad(_gate, quotes):
            gate.run_step("one", ["true"], quotes)
            gate.run_step("two", ["false"], quotes)

        code, _, lines, _ = self.run_gate(bad)
        self.assertEqual(code, 1)
        self.assertTrue(lines[1].endswith("rot:two"))

    def test_an_interrupt_is_red_abbruch(self):
        def cut(_gate, _quotes):
            raise KeyboardInterrupt

        code, _, lines, _ = self.run_gate(cut)
        self.assertEqual(code, 1)
        self.assertTrue(lines[1].endswith("rot:abbruch"))

    def test_a_missing_stand_directory_is_said_not_fatal(self):
        note = gate.write_stand("x", Path("/nonexistent-dir/stand.tsv"))
        self.assertIn("line not written", note)


if __name__ == "__main__":
    unittest.main()
