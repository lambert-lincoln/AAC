#!/usr/bin/env python3
"""End-to-end terminal smoke tests. No real database, credentials, audio or hardware."""
import errno
import fcntl
import os
from pathlib import Path
import pty
import select
import sqlite3
import struct
import subprocess
import sys
import tempfile
import termios
import time

BINARY = Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/aac-keyboard").resolve()
DOWN = b"\x1b[B"
RIGHT = b"\x1b[C"
ENTER = b"\r"
ESC = b"\x1b"


class Session:
    def __init__(self, root, env, *args):
        self.master, slave = pty.openpty()
        fcntl.ioctl(slave, termios.TIOCSWINSZ, struct.pack("HHHH", 24, 66, 0, 0))
        self.proc = subprocess.Popen(
            [str(BINARY), *args], cwd=root, env=env,
            stdin=slave, stdout=slave, stderr=slave,
        )
        os.close(slave)
        self.output = b""

    def __enter__(self):
        try:
            self.expect(b"ALERT CAREGIVER")
        except BaseException:
            self.proc.kill()
            self.proc.wait()
            os.close(self.master)
            raise
        return self

    def expect(self, marker):
        deadline = time.monotonic() + 5
        while marker not in self.output:
            if time.monotonic() > deadline:
                raise AssertionError(f"missing terminal marker {marker!r}; output={self.output[-1500:]!r}")
            if select.select([self.master], [], [], 0.1)[0]:
                try:
                    chunk = os.read(self.master, 65536)
                except OSError as error:
                    if error.errno == errno.EIO:
                        raise AssertionError("terminal exited early") from error
                    raise
                if not chunk:
                    raise AssertionError("terminal closed early")
                self.output += chunk
        self.output = b""

    def keys(self, *keys):
        for key in keys:
            os.write(self.master, key)
            time.sleep(0.07)

    def __exit__(self, kind, value, trace):
        try:
            if self.proc.poll() is None:
                self.keys(ESC)
                try:
                    self.proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    self.proc.kill()
                    self.proc.wait()
                    if kind is None:
                        raise AssertionError("Escape did not exit the application")
            if kind is None:
                assert self.proc.returncode == 0
        finally:
            os.close(self.master)


def rows(path):
    with sqlite3.connect(path) as db:
        return db.execute("SELECT text FROM history ORDER BY rowid").fetchall()


def main():
    with tempfile.TemporaryDirectory(prefix="aac-smoke-") as directory:
        root = Path(directory)
        # The test exercises the actual subprocess spawn, using a harmless stub.
        tools = root / "bin"
        tools.mkdir()
        for name in ("say", "espeak-ng"):
            stub = tools / name
            stub.write_text('#!/bin/sh\nprintf "%s" "$1" > "$AAC_TEST_SPEECH_FILE"\n')
            stub.chmod(0o700)
        speech_file = root / "spoken.txt"
        env = dict(os.environ, PATH=str(tools) + os.pathsep + os.environ.get("PATH", ""),
                   TERM="xterm-256color", KILAT_API_KEY="", KILAT_TO_NUMBER="",
                   AAC_SERIAL_PORT=str(root / "nonexistent-serial"),
                   AAC_TEST_SPEECH_FILE=str(speech_file))
        real = root / "data/history.db"
        demo = root / "data/mock.db"

        invalid = subprocess.run([str(BINARY), "--invalid"], cwd=root, env=env,
                                 capture_output=True, timeout=5)
        assert invalid.returncode == 2 and b"Usage:" in invalid.stderr
        assert not real.exists() and not demo.exists()
        print("PASS: invalid CLI flag rejected without creating a database")

        with Session(root, env) as session:
            assert rows(real) == []
            session.keys(ENTER)  # Q -> q
            session.keys(DOWN, DOWN, DOWN, RIGHT, RIGHT, RIGHT, RIGHT)
            assert rows(real) == []  # typing and navigation never persist
            session.keys(ENTER)  # Speak
            session.expect(b"Speaking")
            deadline = time.monotonic() + 3
            while not speech_file.exists() or speech_file.read_text() != "q":
                assert time.monotonic() < deadline, "speech subprocess did not receive q"
                time.sleep(0.02)
            assert rows(real) == [("q",)]
            session.keys(RIGHT, ENTER, DOWN, ENTER)  # Clear, then alert
            session.expect(b"KILAT_API_KEY and KILAT_TO_NUMBER")
            assert rows(real) == [("q",)]
        print("PASS: keyboard -> Speak -> stub speech process -> SQLite; blank credentials fail safely")

        with Session(root, env, "--demo") as session:
            seeded = rows(demo)
            assert len(seeded) > 150
            session.keys(DOWN, DOWN, DOWN, DOWN, ENTER)
            session.expect(b"Demo")
            assert rows(demo) == seeded
            assert rows(real) == [("q",)]
        print("PASS: demo alert blocked, demo database isolated, Escape exits cleanly")

        with sqlite3.connect(demo) as db:
            db.execute("DELETE FROM history")
            db.execute("INSERT INTO history VALUES ('2026-01-15T00:00:00+00:00','sentinel')")
        with Session(root, env, "--reset-demo"):
            regenerated = rows(demo)
            assert len(regenerated) > 150
            assert ("sentinel",) not in regenerated
            assert rows(real) == [("q",)]
        print("PASS: reset-demo replaces mock rows without touching real history")


if __name__ == "__main__":
    main()
