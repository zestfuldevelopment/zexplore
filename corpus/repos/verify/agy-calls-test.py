#!/usr/bin/env python3
"""Tests of agy-calls.py on made-up conversations (EXP-ACC-001): python3 -I agy-calls-test.py"""
import pathlib
import sqlite3
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().with_name("agy-calls.py")
SECRET = "sealed-name"


def number(value):
    out = bytearray()
    while value > 127:
        out.append(value & 127 | 128)
        value >>= 7
    out.append(value)
    return bytes(out)


def encode(pairs):
    out = b""
    for key, value in pairs:
        if isinstance(value, int):
            out += number(key << 3) + number(value)
        else:
            out += number(key << 3 | 2) + number(len(value)) + value
    return out


def record(usage):
    text = SECRET.encode()
    return encode([(1, encode([(4, encode(usage + [(7, text)])), (9, text)])), (2, text)])


class AgyCalls(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = pathlib.Path(folder.name)

    def conversation(self, name, records):
        path = self.folder / f"{SECRET}-{name}.db"
        database = sqlite3.connect(path)
        database.execute("create table gen_metadata (idx integer primary key, data blob)")
        database.executemany("insert into gen_metadata values (?, ?)", list(enumerate(records)))
        database.commit()
        database.close()
        return str(path)

    def run_on(self, *paths):
        result = subprocess.run(
            [sys.executable, "-I", str(SCRIPT), *paths], capture_output=True, text=True
        )
        self.assertNotIn(SECRET, result.stdout + result.stderr)
        return result

    def test_counts_and_sum_over_two_conversations(self):
        first = self.conversation(
            "a",
            [
                record([(2, 1000), (3, 30), (9, 10), (10, 20)]),  # nothing cached yet
                record([]),  # a call without counts
                record([(2, 200), (3, 5), (5, 900), (9, 5)]),
            ],
        )
        second = self.conversation("b", [record([(3, 7), (5, 40), (10, 7)])])
        result = self.run_on(first, second)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            [line for line in result.stdout.splitlines() if not line.startswith("#")],
            [
                "1 0 1000 0 30",
                "1 1 - - -",
                "1 2 200 900 5",
                "2 0 0 40 7",
                "sum 1200 0 940 42",
                "calls_without_counts 1",
            ],
        )

    def test_prints_nothing_if_any_conversation_is_not_understood(self):
        good = self.conversation("good", [record([(2, 1), (3, 1), (9, 1)])])
        wrong_sum = self.conversation("sum", [record([(2, 1), (3, 9), (9, 1)])])
        not_protobuf = self.conversation("bytes", [b"\xff" + SECRET.encode()])
        empty = self.conversation("empty", [])
        for bad in (wrong_sum, not_protobuf, empty, str(self.folder / f"{SECRET}-missing.db")):
            result = self.run_on(good, bad)
            self.assertEqual((result.returncode, result.stdout), (1, ""), bad)
            self.assertIn("conversation 2", result.stderr)


if __name__ == "__main__":
    unittest.main()
