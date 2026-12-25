#!/usr/bin/env python3
"""`make gate db`: the Postgres tests against a throwaway local database.

Starts a container from the image already on this machine (never pulls), on 127.0.0.1
and a free port, points DATABASE_URL at it, runs the ignored tests of `pg_store` and
`bench` that need a database, and removes the container. Two runs do not meet: each
has a container of its own.

Run: `python3 scripts/ci_db.py`, or with `--workspace` in a target folder that holds a build
of the whole workspace: the server alone is built with other features and would be built anew.
"""

import os
import re
import subprocess
import sys
import time

IMAGE = "pgvector/pgvector:pg17"
NAME = f"openroad-ci-db-{os.getpid()}"
# A word of its own: a test looks for it in the server's log.
PASSWORD = "keep-out-of-the-log"
# The one `bench` test that is ignored for want of the bench's files stays out.
TEST = ["cargo", "test", *(sys.argv[1:] or ["-p", "server"]), "--test", "pg_store", "--test", "bench",
        "--", "--ignored", "--skip", "the_benchs_own_fixture_starts_the_server"]


def docker(*args: str, check: bool = True) -> subprocess.CompletedProcess:
    return subprocess.run(["docker", *args], capture_output=True, text=True, check=check)


def wait_until_ready() -> None:
    """Ready means the final server answers on TCP; the init server only listens on a socket."""
    deadline = time.monotonic() + 60
    while time.monotonic() < deadline:
        if docker("exec", NAME, "pg_isready", "-h", "127.0.0.1", "-U", "postgres", check=False).returncode == 0:
            return
        time.sleep(0.5)
    sys.exit(f"ci_db: {NAME} did not accept connections within 60 s")


def main() -> int:
    if docker("image", "inspect", IMAGE, check=False).returncode != 0:
        sys.exit(f"ci_db: image {IMAGE} is not on this machine; this gate never pulls. Stopping.")
    started = time.monotonic()
    docker(
        "run", "-d", "--rm", "--pull=never", "--name", NAME,
        "-p", "127.0.0.1::5432",
        # In memory: on disk the image leaves a volume without a name behind.
        "--tmpfs", "/var/lib/postgresql/data",
        "-e", f"POSTGRES_PASSWORD={PASSWORD}",
        IMAGE,
    )
    try:
        wait_until_ready()
        address = docker("port", NAME, "5432/tcp").stdout.strip()
        print(f"ci_db: {NAME} ready on {address} after {time.monotonic() - started:.1f} s", flush=True)
        env = {**os.environ, "DATABASE_URL": f"postgres://postgres:{PASSWORD}@{address}/postgres"}
        passed = 0
        with subprocess.Popen(TEST, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True) as run:
            for line in run.stdout:
                print(line, end="", flush=True)
                if m := re.match(r"test result: ok\. (\d+) passed", line):
                    passed += int(m[1])
        print(f"ci_db: {passed} passed in {time.monotonic() - started:.1f} s, exit {run.returncode}")
        if run.returncode == 0 and passed == 0:
            print("ci_db: no test ran; a gate that ran nothing is not green", file=sys.stderr)
            return 1
        return run.returncode
    finally:
        docker("rm", "-f", NAME, check=False)


if __name__ == "__main__":
    sys.exit(main())
