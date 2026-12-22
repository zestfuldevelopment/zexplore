#!/usr/bin/env python3
"""Counts the disagreement classes quoted in the report, from compare's site lists.

Usage: python3 -I classify.py <binary> <repos> <scip>
<repos> comes from fetch-repos.sh and <scip> from repos-scip.sh. Reads third-party
source as data only. Prints counts, identifiers and positions, never source lines.
"""

import json
import pathlib
import random
import re
import subprocess
import sys

MODE = {"cargo-codesign-rs": "rust", "tellus": "rust", "tokio": "rust",
        "vercel-error": "typescript", "glm-acp-agent": "typescript", "vue-core": "typescript",
        "chibi-yomi": "python", "s7commplus": "python", "django": "python"}
FIELDS = "django/db/models/fields/__init__.py"
CFG = re.compile(r"^\s*#!?\[cfg.*(feature|loom|tokio_unstable|target_os|target_family|unix|windows)", re.M)

binary, repos, scip = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
cache = {}


def lines(repo, file):
    if (repo, file) not in cache:
        cache[repo, file] = (repos / repo / file).read_bytes().split(b"\n")
    return cache[repo, file]


def token(repo, site):
    file, line, column = site
    rest = lines(repo, file)[line - 1][column - 1:]
    return re.match(rb"\w*", rest)[0].decode()


for repo, mode in MODE.items():
    index = scip / f"{repo}-{mode}" / "index.scip"
    run = subprocess.run([binary, "compare", index, repos / repo, "sites"], check=True, capture_output=True)
    sites = json.loads(run.stdout)["call_sites"]
    different, only = sites["different_sites"], sites["syntax_only_sites"]
    same_file = sum(ts[0] == other[0] for _, ts, other in different)
    print(f"{repo}: different {len(different)}, of which same file as SCIP's target {same_file}; Tree-sitter only {len(only)}")

    if repo == "django":
        # Rule: SCIP's target is `class DateTimeField`, and the word at the site is
        # the name of another class statement in the same module.
        classes = {}
        for number, text in enumerate(lines(repo, FIELDS), 1):
            if found := re.match(rb"class (\w+)\b", text):
                classes[found[1].decode()] = number
        wrong, agreeing, names = 0, 0, {}
        for site, ts, other in different:
            name = token(repo, site)
            if other == [FIELDS, classes["DateTimeField"], 7] and name != "DateTimeField" and name in classes:
                wrong += 1
                agreeing += ts[:2] == [FIELDS, classes[name]]
                names[name] = names.get(name, 0) + 1
        print(f"  SCIP names DateTimeField for another class of that module: {wrong}")
        print(f"  of those, Tree-sitter names the class the site spells: {agreeing}")
        print("  by name: " + ", ".join(f"{n} {c}" for n, c in sorted(names.items(), key=lambda i: (-i[1], i[0]))))

    if repo == "vercel-error":
        print(f"  Tree-sitter only, in *.spec.ts files: {sum(s[0].endswith('.spec.ts') for s in only)}")

    if repo == "tokio":
        gated = sum(bool(CFG.search((repos / repo / s[0]).read_text(errors="replace"))) for s in only)
        print(f"  Tree-sitter only, in files with a cfg attribute on a feature, loom, tokio_unstable or an OS: {gated}")

    if repo in ("glm-acp-agent", "vue-core"):
        random.seed(1)
        for site, ts, other in random.sample(different, min(5, len(different))):
            print(f"  sample {site[0]}:{site[1]}:{site[2]} Tree-sitter {ts[0]}:{ts[1]} SCIP {other[0]}:{other[1]}")
