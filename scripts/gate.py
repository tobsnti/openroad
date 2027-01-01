#!/usr/bin/env python3
"""`make gate small` and `make gate full`: the named gates with a timing line.

small  cargo check --workspace, then the paths to documents, the ratchets, the
       provenance gate, the crate layers and the server's features: the gate for
       every commit.
full   `make ci`, then the two live smokes (`testbench.py run --wait 40`, with
       and without `--actions`), the gate for every PR. A heavy run: start it
       inside the machine lock.

Each step's output goes through unchanged; at the end the last lines of every
step are quoted again, so a PR text can cite them. Every run, red or green or
cut short, appends one line to `stand.tsv` (columns below). `make gate db` is
`scripts/ci_db.py`; `make ci` is unchanged.

Environment: GATE_PR (PR number for the stand line), GATE_WARTEZEIT_S (seconds
spent waiting for the lock), GATE_STAND (path of the stand file),
OPENROAD_TESTBENCH (path of testbench.py).

Run: `python3 scripts/gate.py small|full`
"""

from __future__ import annotations

import datetime
import os
import re
import signal
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
# The test bench and its records are not in this repository; they stand beside it.
LOCAL = Path.home() / "Projects/openroad-re"
STAND = Path(os.environ.get("GATE_STAND", LOCAL / "konzept/messungen/stand.tsv"))
TESTBENCH = os.environ.get("OPENROAD_TESTBENCH", str(LOCAL / "tools/testbench.py"))
HEADER = "datum\tpr\tcommit\ttor\tsekunden\twartezeit_s\tergebnis"
QUOTE_LINES = 12

SMALL = [
    ("check", ["cargo", "check", "--workspace"]),
    ("doc-references", [sys.executable, "scripts/check_doc_references.py"]),
    ("ratchets", [sys.executable, "scripts/ratchets.py"]),
    ("provenance", [sys.executable, "scripts/check_provenance.py"]),
    ("layers", ["cargo", "xtask", "layers"]),
    ("features", ["cargo", "xtask", "features"]),
]

# What a smoke run must say, one line each (AGENTS.md: the 40-second smoke).
SMOKE_OK = [
    r"client a: deserialize errors = 0, unhandled opcodes = none",
    r"stub: not-handled = none",
    r"stub: players joined = 1",
]
SMOKE_ACTIONS_OK = SMOKE_OK + [r"unparsed spawn records = 0, undecided spawn batches = 0"]

# The scene "spielbar" (KONZEPT/07 A10b): the --actions run says it in the client's own log,
# and the inventory step is a test that `make ci` runs.
SPIELBAR_EVENTS = [
    "spielbar: angemeldet",
    "spielbar: position_geaendert",
    "spielbar: chat_gesendet",
]
SPIELBAR_TEST = r"test .*spielbar_the_inventory_key_opens_the_inventory \.\.\. ok"
BENCH = Path(os.environ.get("OPENROAD_BENCH_OUT", LOCAL / "studio/bench"))


class Red(Exception):
    def __init__(self, step: str):
        super().__init__(step)
        self.step = step


def smoke_problems(output: str, required: list[str]) -> list[str]:
    """The required lines the smoke output does not contain."""
    return [r for r in required if not re.search(r, output)]


def stand_line(pr: str, commit: str, gate: str, seconds: float, wait: str, result: str) -> str:
    now = datetime.datetime.now().isoformat(timespec="seconds")
    return f"{now}\t{pr}\t{commit}\t{gate}\t{seconds:.0f}\t{wait}\t{result}"


def write_stand(line: str, path: Path | None = None) -> str:
    path = path or STAND
    if not path.parent.is_dir():
        return f"stand: {path.parent} is missing, line not written"
    new = not path.exists()
    with path.open("a") as f:
        if new:
            f.write(HEADER + "\n")
        f.write(line + "\n")
    return f"stand: {path}"


def run_step(name: str, cmd: list[str], quotes: list[tuple[str, str]], env=None) -> str:
    """Run one step, let its output through, keep it for the quote. Red on a failed exit."""
    print(f"\n== {name}: {' '.join(cmd)}", flush=True)
    lines = []
    with subprocess.Popen(
        cmd, cwd=ROOT, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
        errors="replace",
    ) as proc:
        for line in proc.stdout:
            print(line, end="", flush=True)
            lines.append(line)
    code = proc.returncode
    output = "".join(lines)
    quotes.append((name, "".join(lines[-QUOTE_LINES:])))
    if code != 0:
        raise Red(name)
    return output


def spielbar_problems(client_log: str, ci_output: str) -> list[str]:
    """The steps of the scene "spielbar" that did not happen."""
    missing = [e for e in SPIELBAR_EVENTS if e not in client_log]
    if not re.search(SPIELBAR_TEST, ci_output):
        missing.append("fenster_offen:inventory (test not green in make ci)")
    return missing


def smoke(name: str, tag: str, actions: bool, quotes: list[tuple[str, str]]) -> None:
    server = ROOT / "target/debug/openroad-server"
    client = ROOT / "target/debug/client"
    cmd = [
        sys.executable, TESTBENCH, "run", "--tag", tag, "--stub", str(server),
        "--client", str(client), "--wait", "40",
    ] + (["--actions"] if actions else [])
    output = run_step(name, cmd, quotes)
    missing = smoke_problems(output, SMOKE_ACTIONS_OK if actions else SMOKE_OK)
    if missing:
        print(f"{name}: missing in the smoke output: {missing}")
        raise Red(name)


TAGS = ("gate-smoke", "gate-smoke-actions")  # testbench: [A-Za-z0-9._-]+


def steps(gate: str, quotes: list[tuple[str, str]]) -> float | None:
    """Run the gate; for `full`, return the seconds of the actions smoke, in which the scene "spielbar" runs."""
    if gate == "small":
        for name, cmd in SMALL:
            run_step(name, cmd, quotes)
        return None
    if os.environ.get("SCHWERLAST_GEHALTEN") != "1":
        print("note: `gate full` is a heavy run; start it inside the machine lock (ABSPRACHE.md §1)")
    ci_output = run_step("make ci", ["make", "ci"], quotes)
    smoke("smoke", TAGS[0], False, quotes)
    begun = time.monotonic()
    smoke("smoke --actions", TAGS[1], True, quotes)
    seconds = time.monotonic() - begun
    log = BENCH / TAGS[1] / "a.log"
    missing = spielbar_problems(log.read_text(errors="replace") if log.exists() else "", ci_output)
    quotes.append(("spielbar", f"missing: {missing}\n" if missing else "all steps happened\n"))
    if missing:
        print(f"spielbar: {missing}")
        raise Red("spielbar")
    return seconds


def main(argv: list[str]) -> int:
    if len(argv) != 1 or argv[0] not in ("small", "full"):
        print("usage: gate.py small|full")
        return 2
    gate = argv[0]
    signal.signal(signal.SIGTERM, lambda *_: (_ for _ in ()).throw(KeyboardInterrupt()))
    commit = subprocess.run(
        ["git", "rev-parse", "--short=8", "HEAD"], cwd=ROOT, capture_output=True, text=True
    ).stdout.strip()
    quotes: list[tuple[str, str]] = []
    started = time.monotonic()
    result = "gruen"
    spielbar = None
    try:
        spielbar = steps(gate, quotes)
    except Red as red:
        result = f"rot:{red.step}"
    except KeyboardInterrupt:
        result = "rot:abbruch"
    seconds = time.monotonic() - started
    print(f"\n== Zitat der Teilausgaben ({gate})")
    for name, tail in quotes:
        print(f"-- {name}\n{tail}", end="")
    note = write_stand(
        stand_line(
            os.environ.get("GATE_PR", "-"), commit, gate, seconds,
            os.environ.get("GATE_WARTEZEIT_S", "-"), result,
        )
    )
    if spielbar is not None:
        write_stand(
            stand_line(
                os.environ.get("GATE_PR", "-"), commit, "spielbar", spielbar, "-", "gruen"
            )
        )
    print(f"\nTor: make gate {gate} {seconds:.0f} s {result}\n{note}")
    return 0 if result == "gruen" else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
