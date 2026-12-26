#!/usr/bin/env python3
# /// script
# requires-python = ">=3.10"
# dependencies = ["jsonschema==4.25.1"]
# ///
"""Check embedded corpus fixtures (EXP-COV-001, EXP-PLAT-001).

    uv run corpus/schema/check.py             check every fixture
    uv run corpus/schema/check.py --self-test also prove that broken input is rejected

The rules are in docs/design/graph-semantics.md. Reads files only: it never runs
fixture code and never uses the network.
"""
import copy
import hashlib
import json
import re
import shutil
import sys
import tempfile
import unicodedata
from pathlib import Path

from jsonschema import Draft202012Validator

SCHEMA_DIR = Path(__file__).resolve().parent
FIXTURE_DIR = SCHEMA_DIR.parent / "fixtures"
WINDOWS_RESERVED = re.compile(r"(?i)^(con|prn|aux|nul|com[0-9]|lpt[0-9])(\.|$)")


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def path_key(path):
    return path.encode("utf-8")


def line_endings(data):
    crlf = data.count(b"\r\n")
    lf = data.count(b"\n") - crlf
    return "mixed" if crlf and lf else "crlf" if crlf else "lf" if lf else "none"


def tree_digest(files):
    rows = sorted(files, key=lambda f: path_key(f["path"]))
    return sha256(b"".join(f"{f['sha256']}  {f['path']}\n".encode("utf-8") for f in rows))


def schema_errors(name, document):
    validator = Draft202012Validator(json.loads((SCHEMA_DIR / name).read_text("utf-8")))
    return [f"{name}: {'/'.join(map(str, e.path)) or '(root)'}: {e.message}"
            for e in validator.iter_errors(document)]


def check_manifest(directory, manifest):
    """Compare the manifest with the bytes on disk. Return (errors, {path: bytes})."""
    errors = schema_errors("manifest.schema.json", manifest)
    if errors:
        return errors, {}
    if manifest["source"]["type"] != "embedded":
        return ["only embedded sources can be checked offline"], {}
    if manifest["id"] != directory.name:
        errors.append(f"id {manifest['id']} differs from directory {directory.name}")

    root = directory / manifest["source"]["root"]
    on_disk = {}
    for entry in root.rglob("*"):
        if entry.is_symlink():
            errors.append(f"symlink on disk: {entry.name}")
        elif entry.is_file():
            on_disk[entry.relative_to(root).as_posix()] = entry.read_bytes()

    paths = [f["path"] for f in manifest["files"]]
    if paths != sorted(set(paths), key=path_key):
        errors.append("files are not unique and sorted by path bytes")
    for path in sorted(on_disk.keys() - set(paths)):
        errors.append(f"not in manifest: {path}")
    for f in manifest["files"]:
        path = f["path"]
        if "\n" in path or any(part in ("", ".", "..") for part in path.split("/")):
            errors.append(f"path is not normalized: {path}")
        elif path not in on_disk:
            errors.append(f"missing on disk: {path}")
        else:
            data = on_disk[path]
            for field, actual in (("bytes", len(data)), ("sha256", sha256(data)),
                                  ("line_endings", line_endings(data))):
                if f[field] != actual:
                    errors.append(f"{path}: {field} is {actual}, manifest says {f[field]}")

    if manifest["file_count"] != len(paths):
        errors.append(f"file_count is {len(paths)}")
    if manifest["tree_sha256"] != tree_digest(manifest["files"]):
        errors.append(f"tree_sha256 is {tree_digest(manifest['files'])}")
    actual = {
        "requires_case_sensitive": len({p.casefold() for p in paths}) != len(paths),
        "requires_unicode_preserving": not all(p.isascii() for p in paths),
        "requires_symlinks": any(e["reason"] == "symlink" for e in manifest["excluded"]),
        "longest_path_bytes": max(len(path_key(p)) for p in paths),
    }
    if manifest["filesystem"] != actual:
        errors.append(f"filesystem is {actual}")
    if len({unicodedata.normalize("NFC", p) for p in paths}) != len(paths):
        errors.append("two paths differ only by Unicode normalization")
    for path in paths:
        if any(WINDOWS_RESERVED.match(part) or part.endswith((".", " ")) or re.search(r'[<>:"|?*]', part)
               for part in path.split("/")):
            errors.append(f"path cannot exist on Windows: {path}")
    return errors, on_disk


def reaches(edge, symbol):
    """'certain', 'possible' or None."""
    if edge["to"] == symbol:
        return "certain"
    return "possible" if symbol in edge.get("candidates", []) else None


def traverse(edges, start, depth, direction):
    """Return {symbol: (distance, certainty)} for callers or callees."""
    calls = [e for e in edges if e["kind"] == "calls"]

    def step(symbol, certain_only):
        for e in calls:
            if direction == "callers":
                how = reaches(e, symbol)
                pairs = [(e["from"], how)] if how else []
            else:
                pairs = [(t, reaches(e, t)) for t in {e["to"], *e.get("candidates", [])} - {None}
                         ] if e["from"] == symbol else []
            for other, how in pairs:
                if how == "certain" or not certain_only:
                    yield other

    def distances(certain_only):
        found, frontier = {}, {start}
        for distance in range(1, depth + 1):
            frontier = {o for s in frontier for o in step(s, certain_only)} - found.keys()
            found.update(dict.fromkeys(frontier, distance))
        return found

    certain = distances(True)
    return {s: (d, "certain" if s in certain else "possible") for s, d in distances(False).items()}


def path_answer(edges, start, destination, position):
    """EXP-ACC-007. First layer with a path, then certainty, then result order."""
    calls = [e for e in edges if e["kind"] == "calls"]
    frontier = [(start, True, [])]
    seen, expanded = set(), set()
    while frontier:
        children = []
        for source, certain, steps in frontier:
            expanded.add(source)
            choices = [(target, e) for e in calls if e["from"] == source
                       for target in {e["to"], *e.get("candidates", [])} - {None}]

            def order(choice):
                target, e = choice
                site = e["site"]
                return position(target), path_key(site["file"]), site["line"], site["column"], int(e["id"][1:])

            for target, e in sorted(choices, key=order):
                how = reaches(e, target)
                state = target, certain and how == "certain"
                if state in seen:
                    continue
                seen.add(state)
                step = {"edge": e["id"], "symbol": target, "depth": len(steps) + 1, "certainty": how}
                children.append((*state, steps + [step]))
        paths = [(certain, steps) for symbol, certain, steps in children if symbol == destination]
        if paths:
            return max(paths, key=lambda path: path[0])[1], expanded
        frontier = children
    return [], expanded


def blocked_otherwise(labels, asked):
    """Whether something that is no edge keeps an answer partial. `asked` holds the symbols whose users it lists."""
    names = {s["name"] for s in labels["symbols"] if s["id"] in asked}
    names |= {e["alias"] for e in labels["edges"] if "alias" in e and e["to"] in asked}
    return any("site" not in b or b["site"]["text"] in names for b in labels.get("other_blockers", []))


def relationship(labels, query, symbols, uncertain, may_reach, position):
    """EXP-ACC-004. Keep call-only paths distinct until after the walk."""
    tests = query["operation"] == "tests"
    reverse = query["operation"] != "dependencies"
    file = query.get("file")
    limit = query.get("depth", len(symbols) + 1 if tests else 1)
    roots = {s["id"] for s in symbols.values() if file and s["file"] == file}
    if not file:
        roots = {query["subject"]}
        while more := {s["id"] for s in symbols.values() if s["container"] in roots} - roots:
            roots.update(more)

    # A lower rank is stronger. Direct-only uses never extend a path.
    calls, use, candidate, imported, fixture = range(5)
    direct_only = {"imports", "re_exports", "overrides"}
    # Include direct-only results and nodes at the depth limit.
    reached = set(roots)
    pending = [(s, 0, calls) for s in roots]
    expanded, found, entries, imports = {}, {}, {}, {}
    test_files = {s["file"] for s in symbols.values() if s.get("test_entry")}
    test_files.update(s["file"] for s in symbols.values()
                      if re.fullmatch(r"(test_.*|.*_test)\.py", Path(s["file"]).name))

    def record(table, key, depth, rank):
        old_depth, old_rank = table.get(key, (depth, rank))
        table[key] = min(depth, old_depth), min(rank, old_rank)

    def test_at(key, depth, rank):
        if not tests:
            return
        symbol = symbols[key]
        if symbol.get("test_entry"):
            record(entries, symbol["file"] if is_file_module(symbol) else key, depth, rank)
        for test in symbols.values():
            for param in test.get("parameters", []):
                if param["fixture"] == key:
                    d = depth + int(not file or symbol["file"] != test["file"])
                    if d <= limit:
                        record(entries, test["id"], d, fixture)

    for root in roots:
        test_at(root, 0, calls)
    while pending:
        here, depth, rank = pending.pop()
        # At the last file, local calls can still reach a test at no cost.
        if depth == limit and not (file and tests):
            continue
        if expanded.get((here, rank), limit + 1) <= depth:
            continue
        expanded[here, rank] = depth
        for edge in labels["edges"]:
            owner = edge["from"]
            # Body and class are parallel destinations of the same call.
            for target in [edge["to"], *edge.get("runs", []), *edge.get("candidates", [])]:
                if not target or (reverse and here != target) or (not reverse and here != owner):
                    continue
                there = owner if reverse else target
                path = symbols[there]["file"]
                distance = depth + int(not file or symbols[here]["file"] != path)
                if distance > limit:
                    continue
                # An import can suggest a test file at any depth even when
                # it cannot extend the impact path.
                suggestion = tests and edge["kind"] == "imports" and path in test_files
                if suggestion:
                    record(imports, path, distance, imported)
                if edge["kind"] in direct_only and here not in roots:
                    continue
                reached.add(there)
                exact = target == edge["to"] or target in edge.get("runs", [])
                quality = max(rank, candidate if not exact else
                              calls if edge["kind"] == "calls" else use)
                if not file or path != file:
                    record(found, path if file else there, distance, quality)
                if not suggestion:
                    test_at(there, distance, quality)
                if edge["kind"] not in direct_only:
                    pending.append((there, distance, quality))

    visited = {symbol for symbol, _ in expanded}
    asked = visited if reverse else set()
    blockers = may_reach(asked) if reverse else [e for e in uncertain if e["from"] in visited]
    reasons = []
    if any(symbols[s].get("escapes") for s in asked):
        reasons.append("escaped")
    followed = {body for e in labels["edges"] for body in e.get("runs", [])}

    def runs_unnamed(s):
        if s["kind"] != "method" or s.get("accessor"):
            return False
        if s["language"] == "python":
            return s["id"] not in followed and re.fullmatch("__.+__", s["name"])
        return s["language"] == "typescript" and s["name"] in {
            "toString", "toLocaleString", "valueOf", "toJSON", "then", "next", "return", "throw"}

    if reverse and any(runs_unnamed(symbols[key]) for key in reached):
        reasons.append("runs_unnamed")
    gap = bool(blockers or blocked_otherwise(labels, asked) or reasons)
    if tests:
        covered = {symbols[e]["file"] if e in symbols else e for e in entries}
        entries.update({p: hit for p, hit in imports.items() if p not in covered})
        if gap or found or entries or any(symbols[s]["file"] in test_files for s in roots):
            reasons.append("test_recognition")
        found = entries

    def order(key):
        pos = position(key) if key in symbols else (path_key(key), 0, 0, b"")
        return found[key][0], pos

    results = []
    for key in sorted(found, key=order):
        depth, rank = found[key]
        hit = {"symbol" if key in symbols else "file": key, "depth": depth}
        if tests and rank != calls:
            hit["suggestion"] = ["", "non_call", "candidate", "import", "fixture"][rank]
        else:
            hit["certainty"] = "possible" if rank == candidate else "certain"
        results.append(hit)
    answer = {"completeness": "partial" if gap or reasons else "complete", "results": results,
              "blockers": sorted((e["id"] for e in blockers), key=lambda i: int(i[1:]))}
    if reasons:
        answer["reasons"] = reasons
    return answer


def expected_answer(labels, query):
    """Recompute a query's answer from the labelled symbols and edges."""
    symbols = {s["id"]: s for s in labels["symbols"]}
    edges = labels["edges"]
    # A dispatch edge with an incomplete candidate list hides targets just as an unresolvable edge does.
    uncertain = [e for e in edges if e["resolution"] == "unresolvable" or not e.get("candidates_complete", True)]

    def may_reach(targets):
        return [e for e in uncertain if not e["candidates_complete"]
                or e["resolution"] == "unresolvable" and targets & set(e["candidates"])]

    def position(symbol_id):
        s = symbols[symbol_id]
        return path_key(s["file"]), s["line"], s["column"], path_key(symbol_id)

    operation, asked = query["operation"], set()
    if operation in ("dependencies", "impact", "tests"):
        return relationship(labels, query, symbols, uncertain, may_reach, position)
    if operation == "definitions":
        ids = [s["id"] for s in labels["symbols"] if s["name"] == query["name"] and not is_file_module(s)]
        results = [{"symbol": i} for i in sorted(ids, key=position)]
        blockers = [e for e in uncertain if e.get("reason") == "evaluated_code"]
    elif operation == "references":
        hits = [e for e in edges if e["kind"] != "overrides" and e["to"] == query["subject"]]
        hits.sort(key=lambda e: (path_key(e["site"]["file"]), e["site"]["line"], e["site"]["column"], int(e["id"][1:])))
        results = [{"edge": e["id"]} for e in hits]
        asked = {query["subject"]}
        blockers = may_reach(asked)
    elif operation == "path":
        results, expanded = path_answer(edges, query["subject"], query["destination"], position)
        blockers = [e for e in uncertain if e["from"] in expanded]
    else:
        found = traverse(edges, query["subject"], query["depth"], operation)
        order = sorted(found, key=lambda s: (found[s][0], position(s)))
        results = [{"symbol": s, "depth": found[s][0], "certainty": found[s][1]} for s in order]
        expanded = {query["subject"]} | {s for s in found if found[s][0] < query["depth"]}
        if operation == "callers":
            asked, blockers = expanded, may_reach(expanded)
        else:
            blockers = [e for e in uncertain if e["from"] in expanded]
    partial = blockers or blocked_otherwise(labels, asked)
    return {"completeness": "partial" if partial else "complete", "results": results,
            "blockers": sorted((e["id"] for e in blockers), key=lambda i: int(i[1:]))}


def is_file_module(symbol):
    """A file's own module has no name in the source. A named module, such as a TypeScript namespace, has one."""
    return symbol["kind"] == "module" and symbol["id"] == symbol["file"] + "#"


def check_labels(manifest, labels, contents):
    errors = schema_errors("labels.schema.json", labels)
    if errors:
        return errors
    if labels["corpus"] != manifest["id"]:
        errors.append("labels name another corpus")
    if labels["tree_sha256"] != manifest["tree_sha256"]:
        errors.append("labels are stale: tree_sha256 differs from the manifest")
    lines = {path: data.split(b"\n") for path, data in contents.items()}
    symbols = {s["id"]: s for s in labels["symbols"]}
    edges = {e["id"]: e for e in labels["edges"]}
    if len(symbols) != len(labels["symbols"]):
        errors.append("duplicate symbol id")
    if len(edges) != len(labels["edges"]):
        errors.append("duplicate edge id")

    def check_site(site, what):
        rows = lines.get(site["file"])
        start, token = site["column"] - 1, site["text"].encode("utf-8")
        if rows is None or site["line"] > len(rows) or rows[site["line"] - 1][start:start + len(token)] != token:
            errors.append(f"{what}: {site['text']!r} is not at {site['file']}:{site['line']}:{site['column']}")

    def need(symbol_id, what):
        if symbol_id is not None and symbol_id not in symbols:
            errors.append(f"{what}: unknown symbol {symbol_id}")

    accounted = set()
    names = {}
    for s in labels["symbols"]:
        what = f"symbol {s['id']}"
        if not s["id"].startswith(s["file"] + "#"):
            errors.append(f"{what}: id does not start with its file")
        need(s["container"], what)
        for param in s.get("parameters", []):
            site = param["site"]
            check_site(site, what)
            fixture = symbols.get(param["fixture"], {})
            allowed = {s["file"]} | {(parent / "conftest.py").as_posix() for parent in Path(s["file"]).parents}
            if not (s.get("test_entry") and s["language"] == "python" and site["file"] == s["file"]
                    and s["line"] <= site["line"] <= s["extent"][1] and fixture.get("file") in allowed
                    and site["text"] == fixture.get("name") and fixture.get("escapes")
                    and any(m["site"] == site and m["reason"] == "local_binding" for m in labels["text_matches"])):
                errors.append(f"{what}: invalid fixture parameter")
        first, last = s["extent"]
        total = len(contents.get(s["file"], b"").splitlines())
        if not first <= s["line"] <= last <= total:
            errors.append(f"{what}: extent does not hold the name or leaves the file")
        if is_file_module(s):
            continue
        names.setdefault(s["name"], set()).add(s["id"])
        for site in [dict(file=s["file"], line=s["line"], column=s["column"], text=s["name"])] + s.get("declarations", []):
            check_site(site, what)
            accounted.add((site["file"], site["line"], site["column"]))
    for e in labels["edges"]:
        if "alias" in e:
            names.setdefault(e["alias"], set()).add(e["to"])
    for e in labels["edges"]:
        what = f"edge {e['id']}"
        for symbol_id in [e["from"], e["to"], *e.get("candidates", [])]:
            need(symbol_id, what)
        for body in e.get("runs", []):
            if not (e["kind"] == "calls" and e["resolution"] == "exact"
                    and symbols.get(e["to"], {}).get("kind") == "class"
                    and symbols.get(body, {}).get("kind") == "method"):
                errors.append(f"{what}: invalid construction")
        site = e["site"]
        check_site(site, what)
        accounted.add((site["file"], site["line"], site["column"]))
        if e["to"] and e["to"] not in names.get(site["text"], ()):
            errors.append(f"{what}: {site['text']!r} is not a name of {e['to']}")
        if "alias" in e and site["file"] in lines and site["line"] <= len(lines[site["file"]]):
            row = lines[site["file"]][site["line"] - 1]
            at = row.find(e["alias"].encode("utf-8"), site["column"] - 1 + len(site["text"].encode("utf-8")))
            if at < 0:
                errors.append(f"{what}: alias is not on the line")
            accounted.add((site["file"], site["line"], at + 1))
    code = {f["path"]: f["language"] is not None for f in manifest["files"]}
    strings = [m["site"] for m in labels["text_matches"] if m["reason"] == "string"]
    for b in labels.get("other_blockers", []):
        path = b["site"]["file"] if "site" in b else b["file"]
        if code.get(path) is not (b["why"] in ("parse_errors", "name_in_string")):
            errors.append(f"other blocker: {b['why']} does not fit {path}")
        if "site" in b:
            check_site(b["site"], "other blocker")
            if b["site"]["text"] not in names:
                errors.append(f"other blocker: {b['site']['text']!r} is not a labelled name")
        if b["why"] == "name_in_string" and b["site"] not in strings:
            errors.append(f"other blocker: {path}:{b['site']['line']} is not labelled as a string")
    for m in labels["text_matches"]:
        check_site(m["site"], "text match")
        where = (m["site"]["file"], m["site"]["line"], m["site"]["column"])
        if where in accounted:
            errors.append(f"text match is also a definition or an edge: {where}")
        accounted.add(where)
    if errors:
        return errors

    if labels["labelling"] == "exhaustive":
        word = re.compile(rb"(?<![A-Za-z0-9_])(" + b"|".join(
            re.escape(n.encode("utf-8")) for n in sorted(names)) + rb")(?![A-Za-z0-9_])")
        for f in manifest["files"]:
            if f["language"] is None:
                continue
            for number, row in enumerate(lines[f["path"]], 1):
                for match in word.finditer(row):
                    if (f["path"], number, match.start() + 1) not in accounted:
                        errors.append(f"unlabelled {match.group().decode()} at {f['path']}:{number}:{match.start() + 1}")
    ids = [q["id"] for q in labels["queries"]]
    if len(ids) != len(set(ids)):
        errors.append("duplicate query id")
    for q in labels["queries"]:
        if q.get("subject") is not None and q["subject"] not in symbols:
            errors.append(f"query {q['id']}: unknown subject")
        elif "file" in q and not any(s["file"] == q["file"] for s in symbols.values()):
            errors.append(f"query {q['id']}: unknown file")
        elif q.get("destination") is not None and q["destination"] not in symbols:
            errors.append(f"query {q['id']}: unknown destination")
        elif q["expected"] != (actual := expected_answer(labels, q)):
            errors.append(f"query {q['id']}: edges give {json.dumps(actual)}")
    return errors


def check_fixture(directory):
    manifest = json.loads((directory / "manifest.json").read_text("utf-8"))
    labels = json.loads((directory / "labels.json").read_text("utf-8"))
    errors, contents = check_manifest(directory, manifest)
    return errors or check_labels(manifest, labels, contents), manifest, labels


def reverse_pairs(labels, operation):
    """EXP-ACC-004. Minimum depths between starts that contain no other symbols."""
    leaves = {s["id"] for s in labels["symbols"]} - {s["container"] for s in labels["symbols"]}
    pairs = set()
    # A shortest route, including a cycle, needs at most this many steps.
    for limit in range(1, len(labels["symbols"]) + 1):
        for start in leaves:
            query = {"operation": operation, "subject": start, "depth": limit}
            for hit in expected_answer(labels, query)["results"]:
                end = hit["symbol"]
                if end in leaves:
                    a, b = (start, end) if operation == "dependencies" else (end, start)
                    pairs.add((limit, a, b, hit["depth"], hit["certainty"]))
    return pairs


def self_test(directory):
    """Break a copy of one fixture in known ways. Each must be rejected for the stated reason."""
    _, manifest, labels = check_fixture(directory)
    source, stored = next((f["path"], f["line_endings"]) for f in manifest["files"] if f["language"])

    def flip_byte(root, _):
        path = root / "files" / source
        data = bytearray(path.read_bytes())
        data[0] ^= 1
        path.write_bytes(data)

    def convert_line_endings(root, _):
        path = root / "files" / source
        data = path.read_bytes().replace(b"\r\n", b"\n")
        path.write_bytes(data if stored == "crlf" else data.replace(b"\n", b"\r\n"))

    def add_file(root, _):
        (root / "files" / "extra.txt").write_bytes(b"extra\n")

    def edit(change):
        def apply(root, documents):
            change(documents)
            for name, document in documents.items():
                (root / f"{name}.json").write_text(json.dumps(document), "utf-8")
        return apply

    first_named = next(s for s in labels["symbols"] if s["kind"] != "module")

    def add_named_module(documents, **changes):
        """Label a definition a second time, as a named module, and claim that its name has no definition."""
        module = {**first_named, "id": first_named["file"] + "#zz-named", "kind": "module", **changes}
        documents["labels"]["symbols"].append(module)
        documents["labels"]["queries"] = [{
            "id": "no-module", "operation": "definitions", "name": first_named["name"],
            "expected": {"completeness": "complete", "results": [], "blockers": []}}]

    first_exact = next(i for i, e in enumerate(labels["edges"]) if e["resolution"] == "exact" and "alias" not in e)
    empty = next(i for i, q in enumerate(labels["queries"]) if not q["expected"]["results"])
    cases = [
        ("changed byte", flip_byte, "sha256 is"),
        ("converted line endings", convert_line_endings, f"line_endings is {'lf' if stored == 'crlf' else 'crlf'}"),
        ("extra file", add_file, "not in manifest"),
        ("stale labels", edit(lambda d: d["labels"].update(tree_sha256="0" * 64)), "stale"),
        ("shifted column", edit(lambda d: d["labels"]["edges"][first_exact]["site"].update(column=99)), "is not at"),
        ("dropped edge", edit(lambda d: d["labels"]["edges"].pop(first_exact)), "unlabelled"),
        ("exact edge without target", edit(lambda d: d["labels"]["edges"][first_exact].update(to=None)), "labels.schema.json"),
        ("flipped completeness", edit(lambda d: d["labels"]["queries"][empty]["expected"].update(
            completeness="partial" if d["labels"]["queries"][empty]["expected"]["completeness"] == "complete" else "complete")), "edges give"),
        ("newline at the end of a path", edit(lambda d: d["manifest"]["excluded"].append(
            {"path": "link\n", "reason": "symlink"})), "manifest.schema.json: excluded/0/path"),
        ("named module at a wrong place", edit(lambda d: add_named_module(d, column=99)), "#zz-named: "),
        ("named module left out of definitions", edit(lambda d: add_named_module(d)), "#zz-named"),
        ("definition passed off as its file's module", edit(lambda d: add_named_module(
            d, id=first_named["file"] + "#", kind="function", column=99)), f"#: {first_named['name']!r} is not at"),
        ("broken file that is not there", edit(lambda d: d["labels"].update(
            other_blockers=[{"why": "parse_errors", "file": "no-such-file"}])), "parse_errors does not fit no-such-file"),
        ("source file called unsupported", edit(lambda d: d["labels"].update(
            other_blockers=[{"why": "unsupported_file", "file": source}])), f"unsupported_file does not fit {source}"),
        ("string that is not labelled as one", edit(lambda d: d["labels"].update(other_blockers=[{
            "why": "name_in_string", "site": d["labels"]["edges"][first_exact]["site"]}])), "is not labelled as a string"),
        ("unknown field", edit(lambda d: d["manifest"].update(extra=1)), "manifest.schema.json"),
    ]
    if any(s.get("parameters") for s in labels["symbols"]):
        def wrong_parameter(documents):
            test = next(s for s in documents["labels"]["symbols"] if s.get("parameters"))
            test["parameters"][0]["site"]["column"] += 1
        cases.append(("uncited fixture parameter", edit(wrong_parameter), "invalid fixture parameter"))
    if any(q["id"] == "impact-construction" for q in labels["queries"]):
        def skip_body(documents):
            for edge in documents["labels"]["edges"]:
                edge.pop("runs", None)
        cases.append(("constructor skipped", edit(skip_body), "impact-construction: edges give"))
    for i, q in enumerate(labels["queries"]):
        if q["operation"] in ("dependencies", "impact", "tests"):
            def break_answer(documents, i=i):
                hits = documents["labels"]["queries"][i]["expected"]["results"]
                if hits:
                    hits[0]["depth"] += 1
                else:
                    hits.append({"symbol": first_named["id"], "depth": 1, "certainty": "certain"})
            cases.append((q["id"] + " wrong reachability", edit(break_answer), "edges give"))
        if q["operation"] != "path":
            continue

        def change_step(documents, i=i):
            step = documents["labels"]["queries"][i]["expected"]["results"][0]
            step["certainty"] = "possible" if step["certainty"] == "certain" else "certain"

        def change_end(documents, i=i):
            documents["labels"]["queries"][i]["destination"] = "absent.py#other"

        def change_status(documents, i=i):
            answer = documents["labels"]["queries"][i]["expected"]
            answer["completeness"] = "partial" if answer["completeness"] == "complete" else "complete"

        cases.append((q["id"] + " unknown endpoint", edit(change_end), "unknown destination"))
        cases.append((q["id"] + " wrong status", edit(change_status), "edges give"))
        if q["expected"]["results"]:
            cases.append((q["id"] + " wrong step", edit(change_step), "edges give"))
    dispatch = next((i for i, e in enumerate(labels["edges"]) if e["resolution"] == "dispatch"), None)
    if dispatch is not None:
        def hide_implementation(documents):
            """Drop one implementation from an incomplete list, then claim that it has no callers."""
            edge = documents["labels"]["edges"][dispatch]
            hidden = next(c for c in edge["candidates"] if c != edge["to"])
            edge["candidates"].remove(hidden)
            edge["candidates_complete"] = False
            documents["labels"]["queries"] = [{
                "id": "false-empty", "operation": "callers", "subject": hidden, "depth": 1,
                "expected": {"completeness": "complete", "results": [], "blockers": []}}]
        cases.append(("incomplete dispatch claimed as verified empty", edit(hide_implementation),
                      f'"blockers": ["{labels["edges"][dispatch]["id"]}"'))
    diff = reverse_pairs(labels, "dependencies") ^ reverse_pairs(labels, "impact")
    failed = int(bool(diff))
    if diff:
        print(f"FAIL self-test {directory.name}: impact and dependencies differ for {sorted(diff)}")
    for name, breaker, reason in cases:
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch) / directory.name
            shutil.copytree(directory, root)
            breaker(root, copy.deepcopy({"manifest": manifest, "labels": labels}))
            errors, _, _ = check_fixture(root)
        ok = any(reason in e for e in errors)
        failed += not ok
        print(f"{'ok  ' if ok else 'FAIL'} self-test {directory.name}: {name}")
    return failed


def main():
    if sys.argv[1:] not in ([], ["--self-test"]):
        sys.exit(__doc__)
    for schema in sorted(SCHEMA_DIR.glob("*.schema.json")):
        Draft202012Validator.check_schema(json.loads(schema.read_text("utf-8")))
        print(f"ok   {schema.name}")
    fixtures = sorted(p.parent for p in FIXTURE_DIR.glob("*/manifest.json"))
    failed = 0 if fixtures else 1
    for directory in sorted(p for p in FIXTURE_DIR.iterdir() if p.is_dir()):
        if directory not in fixtures:
            print(f"FAIL {directory.name}: no manifest.json")
            failed += 1
    for directory in fixtures:
        errors, manifest, labels = check_fixture(directory)
        failed += bool(errors)
        counts = f"{len(labels['symbols'])} symbols, {len(labels['edges'])} edges, {len(labels['queries'])} queries"
        print(f"{'FAIL' if errors else 'ok  '} {directory.name}: {counts}, tree {manifest['tree_sha256'][:12]}")
        for error in errors:
            print(f"     {error}")
        if not errors and "--self-test" in sys.argv:
            failed += self_test(directory)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
