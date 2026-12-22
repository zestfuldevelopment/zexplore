#!/usr/bin/env python3
"""Prints the decision record's timing table from the TSV files beside this script."""
import csv, pathlib

here = pathlib.Path(__file__).parent
stores = ["sqlite-full", "sqlite-normal", "sqlite-copy", "redb", "lmdb", "flat"]
metrics = [
    ("bulk_load", "Bulk load"),
    ("open_and_first_lookup", "Open, then look up one symbol"),
    ("lookup", "Look up a symbol, warm"),
    ("callers_depth3_max200", "Callers, depth 3, at most 200 edges"),
    ("update_1_file", "Update 1 file"),
    ("update_10_files", "Update 10 files"),
    ("update_100_files", "Update 100 files"),
    ("rename_1_symbol", "Rename 1 symbol"),
]

def number(ms):
    ms = float(ms)
    return f"{ms:,.0f}" if ms >= 100 else f"{ms:.1f}" if ms >= 1 else f"{ms:.3f}"

for scale, title in [("M", "10,000 files, 200,000 definitions, 1,000,000 references"),
                     ("L", "50,000 files, 1,000,000 definitions, 5,000,000 references")]:
    rows = {}
    with open(here / f"{scale}.tsv") as f:
        for r in csv.reader(f, delimiter="\t"):
            rows[r[0], r[2]] = r
    print(f"**{title}.** Median / p95 in milliseconds, with the sample count in brackets.\n")
    print("| | " + " | ".join(stores) + " |")
    print("| --- |" + " --- |" * len(stores))
    for key, label in metrics:
        cells = [rows[s, key] for s in stores]
        print(f"| {label} | " + " | ".join(f"{number(c[4])} / {number(c[5])} ({c[3]})" for c in cells) + " |")
    for key, label in [("size_after_load", "Size after load, MiB"), ("size_after_updates", "Size after the updates, MiB")]:
        print(f"| {label} | " + " | ".join(f"{int(rows[s, key][4]) / 1024:,.0f}" for s in stores) + " |")
    print()
