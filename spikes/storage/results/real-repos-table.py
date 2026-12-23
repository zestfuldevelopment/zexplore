#!/usr/bin/env python3
"""Prints the tables of the real-repository run from its TSV file."""
import csv, sys

rows, ids = {}, []
with open(sys.argv[1]) as f:
    for r in csv.reader(f, delimiter="\t"):
        if r[0].startswith("#"):
            continue
        if r[1] not in ids:
            ids.append(r[1])
        rows[r[1], r[2]] = r


def ms(v):
    v = float(v)
    return f"{v:,.0f}" if v >= 100 else f"{v:.1f}" if v >= 10 else f"{v:.2f}" if v >= 0.1 else f"{v:.3f}"


def count(i, metric):
    return f"{int(rows[i, metric][4]):,}"


def table(first, columns):
    print("| " + " | ".join([first] + [title for title, _ in columns]) + " |")
    print("| --- |" + " ---: |" * len(columns))
    for i in ids:
        print("| " + " | ".join([i] + [cell(i) for _, cell in columns]) + " |")
    print()


def times(metric):
    return lambda i: f"{ms(rows[i, metric][4])} / {ms(rows[i, metric][5])}"


def mib(metric):
    return lambda i: f"{int(rows[i, metric][4]) / 1024:.1f}"


print("Size of each repository and its index.\n")
table("Repository", [
    ("Tracked files", lambda i: count(i, "tracked_files")),
    ("MiB", mib("tracked_size")),
    ("Indexed files", lambda i: count(i, "indexed_files")),
    ("Definitions", lambda i: count(i, "definitions")),
    ("References", lambda i: count(i, "references")),
    ("Without target", lambda i: count(i, "references_without_target")),
    ("Database MiB", mib("database_size")),
    ("Load before / after", lambda i: f"{rows[i, 'host_load_before'][4]} / {rows[i, 'host_load_after'][4]}"),
])
print("Queries. Median / p95 in milliseconds.\n")
table("Repository", [
    ("Definitions", times("query_definitions")),
    ("References", times("query_references")),
    ("References, most used name", times("references_most_used_name")),
    ("Open, then references", times("open_and_first_references")),
])
print("Checking the disk for changes. Median / p95 in milliseconds.\n")
table("Repository", [
    ("Size and time of every file", times("check_size_and_time")),
    ("`git status`", times("check_git_status")),
    ("Hash every file", times("check_full_hash")),
])
print("Storing an edit. Median / p95 in milliseconds.\n")
table("Repository", [
    ("One file", times("store_edit_of_one_file")),
    ("Largest file", times("store_edit_of_largest_file")),
    ("Its rows", lambda i: count(i, "largest_file")),
    ("Simulated rename", times("store_rename_of_most_used_symbol")),
    ("Its uses", lambda i: count(i, "uses_of_renamed_symbol")),
    ("First load (median / slowest of 3)", times("bulk_load")),
])
