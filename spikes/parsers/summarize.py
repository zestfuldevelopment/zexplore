#!/usr/bin/env python3
"""Prints the counts from one or more `score` reports as a Markdown table."""
import json
import sys


def rows(report):
    for tool, result in report.items():
        if tool == "scip_info":
            continue
        yield tool, "definitions", result["symbols"]
        for kind, counts in result["edges"].items():
            yield tool, kind, counts


print("| fixture | input | kind | expected | TP | FP | FN | precision | recall |")
print("| --- | --- | --- | --: | --: | --: | --: | --: | --: |")
for path in sys.argv[1:]:
    with open(path, encoding="utf-8") as handle:
        report = json.load(handle)
    fixture = report["tree_sitter_scoped"]["corpus"]
    for tool, kind, c in rows(report):
        cells = [fixture, tool, kind] + [c[k] for k in ("expected", "true_positive", "false_positive", "false_negative", "precision", "recall")]
        print("| " + " | ".join("-" if v is None else str(v) for v in cells) + " |")
