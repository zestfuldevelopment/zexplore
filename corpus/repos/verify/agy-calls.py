#!/usr/bin/env python3
"""Prints the token counts of every model call in conversations of `agy`, numbers only (EXP-ACC-001).

usage: python3 -I agy-calls.py <conversation.db>...

`agy` keeps one SQLite file for each conversation, with one record for each call in the table
`gen_metadata`. WHAT THE FIELDS MEAN IS INFERRED from their values: `agy` documents none of it.
Nothing but numbers leaves a record, and no file name is printed, so the output of a session that
has seen the sample can go to somebody who has not.
"""
import pathlib
import sqlite3
import sys

# Field numbers inside field 4 of field 1 of a record. OUTPUT is the sum of the two PARTS.
FRESH, OUTPUT, CACHE, PARTS = 2, 3, 5, (9, 10)


def varint(data, at):
    value = shift = 0
    while True:
        byte = data[at]
        at += 1
        value |= (byte & 127) << shift
        shift += 7
        if byte < 128:
            return value, at


def fields(data):
    """The (number, value) pairs of one protobuf message; fixed-width values are skipped."""
    at = 0
    while at < len(data):
        key, at = varint(data, at)
        number, wire = key >> 3, key & 7
        if wire == 0:
            value, at = varint(data, at)
            yield number, value
        elif wire == 2:
            length, at = varint(data, at)
            if at + length > len(data):
                raise ValueError
            yield number, data[at : at + length]
            at += length
        elif wire in (1, 5):
            at += 8 if wire == 1 else 4
        else:
            raise ValueError


def message(data, number):
    (found,) = [value for key, value in fields(data) if key == number]
    return found


def calls(path):
    """(call, counts or None) for each record of one conversation."""
    uri = pathlib.Path(path).resolve().as_uri() + "?mode=ro"
    database = sqlite3.connect(uri, uri=True)
    try:
        records = database.execute("select idx, data from gen_metadata order by idx").fetchall()
    finally:
        database.close()
    for call, record in records:
        usage = dict(fields(message(message(record, 1), 4)))
        found = None
        if FRESH in usage or OUTPUT in usage:
            # A field that is zero is left out of a record.
            found = tuple(int(usage.get(key, 0)) for key in (FRESH, CACHE, OUTPUT))
            if found[2] != sum(int(usage.get(part, 0)) for part in PARTS):
                raise ValueError
        yield int(call), found


def main(paths):
    if not paths:
        print("usage: python3 -I agy-calls.py <conversation.db>...", file=sys.stderr)
        return 2
    lines = ["# conversation call fresh_input cache_reads output (meaning of the fields inferred)"]
    total = [0, 0, 0]
    without = 0
    for conversation, path in enumerate(paths, 1):
        try:
            found = list(calls(path))
            if not found:
                raise ValueError
        except Exception:
            # Never the exception or the path: either could hold text from the session.
            print(f"conversation {conversation}: not read, so nothing is printed", file=sys.stderr)
            return 1
        for call, counts in found:
            if counts is None:
                without += 1
                lines.append(f"{conversation} {call} - - -")
            else:
                total = [a + b for a, b in zip(total, counts)]
                lines.append(f"{conversation} {call} {counts[0]} {counts[1]} {counts[2]}")
    lines.append("# as in tokens.txt: fresh input, cache writes, cache reads, output")
    lines.append(f"sum {total[0]} 0 {total[1]} {total[2]}")
    lines.append(f"calls_without_counts {without}")
    print("\n".join(lines))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
