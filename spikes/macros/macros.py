"""Counts macro uses in Rust files and asks where they could hide a definition or a use (ZEXP-83).
Reads files only. Usage: macros.py <checkout>...   Runs nothing from the repository."""
import collections, json, os, re, subprocess, sys
import tree_sitter_rust
from tree_sitter import Language, Parser

STD = set("""assert_eq assert assert_matches assert_ne cfg cfg_select column compile_error concat_bytes concat
const_format_args dbg debug_assert_eq debug_assert debug_assert_matches debug_assert_ne env eprint eprintln file
format_args format include_bytes include include_str is_x86_feature_detected line matches module_path option_env
panic print println stringify thread_local todo try unimplemented unreachable vec write writeln""".split())
# Reached by a path or an import only: std::ptr::addr_of!, std::pin::pin!, std::task::ready!, ...
STD_BY_PATH = {"addr_of", "addr_of_mut", "pin", "ready", "join", "offset_of", "asm", "global_asm", "naked_asm"}
INSERTS_CODE = {"include"}
DERIVES = set("Debug Clone Copy PartialEq Eq PartialOrd Ord Hash Default".split())
DERIVED_NAMES = set("fmt clone clone_from eq ne assert_receiver_is_total_eq partial_cmp lt le gt ge cmp hash default".split())
ATTRIBUTES = set("""allow automatically_derived cfg cfg_attr cold collapse_debuginfo crate_name crate_type
debugger_visualizer deny deprecated derive doc expect export_name forbid global_allocator ignore inline
instruction_set link link_name link_ordinal link_section macro_export macro_use must_use naked no_builtins
no_implicit_prelude no_link no_main no_mangle non_exhaustive no_std optimize panic_handler path proc_macro
proc_macro_attribute proc_macro_derive recursion_limit repr should_panic target_feature test track_caller
type_length_limit used warn windows_subsystem feature""".split())
TOOLS = {"clippy", "rustfmt", "diagnostic", "miri", "rust_analyzer"}
SYSROOT = {"std", "core", "alloc"}
HERE = {"crate", "self", "super", "$crate"}
KINDS = {"function_item", "function_signature_item", "struct_item", "enum_item", "union_item", "trait_item",
         "const_item", "static_item", "type_item", "enum_variant", "mod_item", "associated_type"}
IDENT = {"identifier", "type_identifier", "field_identifier", "metavariable", "primitive_type"}
parser = Parser(Language(tree_sitter_rust.language()))
text = lambda n: n.text.decode("utf-8", "replace")
last = lambda path: path.split("::")[-1]
root = lambda path: path.split("::")[0]
plain = lambda name: name.removeprefix("r#")

def braces(literal):
    """Names inside braces of a string, which a formatting macro can read as variables."""
    s = re.sub(r"\\u\{([0-9a-fA-F_]+)\}", lambda m: chr(int(m[1].replace("_", ""), 16)), literal)
    s = re.sub(r"\\x([0-7][0-9a-fA-F])", lambda m: chr(int(m[1], 16)), s)
    return {w for part in re.findall(r"\{([^{}]*)\}", s) for w in re.findall(r"[^\W\d]\w*", part)}

class File:
    def __init__(self, path, src):
        self.path = path
        self.calls, self.derives, self.attrs = [], [], []      # as written
        self.defs, self.uses, self.globs = {}, [], []          # macro_rules bodies; imports; `use x::*`
        self.names, self.args, self.proc = [], set(), []       # definitions; names in arguments; proc macros
        self.macro_use_crates = []
        self.tree(parser.parse(src).root_node)

    def tree(self, top):
        todo = [top]
        while todo:
            n = todo.pop(); t = n.type
            if t == "macro_invocation":
                self.calls.append(text(n.child_by_field_name("macro")))
                for c in n.children:
                    if c.type == "token_tree": self.args |= self.tokens(c, self)
                continue
            if t == "macro_definition":
                body = Body()
                for c in n.children:
                    if c.type == "macro_rule":
                        for tt in c.children: body.names |= self.tokens(tt, body)
                self.defs.setdefault(plain(text(n.child_by_field_name("name"))), []).append(body)
                continue
            if t in ("attribute_item", "inner_attribute_item"):
                for a in n.children:
                    if a.type == "attribute":
                        s = text(a); self.attribute(s, self)
                        if s.startswith("proc_macro"): self.proc_near(n, s)
                        if s == "macro_use" and n.next_named_sibling is not None and n.next_named_sibling.type == "extern_crate_declaration":
                            self.macro_use_crates.append(text(n.next_named_sibling))
                continue
            if t == "use_declaration":
                self.use("", n.child_by_field_name("argument")); continue
            if t in KINDS and (name := n.child_by_field_name("name")) is not None:
                self.names.append(plain(text(name)))
            todo.extend(n.children)

    def proc_near(self, n, s):
        m = re.match(r"proc_macro_derive\s*\(\s*(\w+)", s)
        if m: self.proc.append(m[1]); return
        while (n := n.next_named_sibling) is not None:
            if n.type == "function_item": self.proc.append(text(n.child_by_field_name("name"))); return

    def tokens(self, tree, into):
        """Names in a token tree. Its nested macro calls and attributes go to `into`."""
        names, todo = set(), [tree]
        while todo:
            n = todo.pop(); kids = n.children
            if n.type in IDENT: names.add(plain(text(n)))
            if n.type in ("string_literal", "raw_string_literal"): names |= braces(text(n)); continue
            for i, c in enumerate(kids):
                if text(c) == "macro_rules" and i + 3 < len(kids) and kids[i+1].type == "!" and kids[i+3].type == "token_tree" and kids[i+2].type == "identifier":
                    body = Body(); body.names = self.tokens(kids[i+3], body)
                    self.defs.setdefault(plain(text(kids[i+2])), []).append(body)
                if c.type == "identifier" and i + 2 < len(kids) and kids[i+1].type == "!" and kids[i+2].type == "token_tree":
                    j, path = i, text(c)
                    while j >= 2 and kids[j-1].type == "::" and kids[j-2].type in ("identifier", "crate", "self", "super", "metavariable"):
                        j -= 2; path = text(kids[j]) + "::" + path
                    into.calls.append(path)
                if c.type == "metavariable" and i + 2 < len(kids) and kids[i+1].type == "!" and kids[i+2].type == "token_tree" and not (i and kids[i-1].type == "::"):
                    into.calls.append(text(c))
                if c.type == "#" and i + 1 < len(kids):
                    k = kids[i+2] if kids[i+1].type == "!" and i + 2 < len(kids) else kids[i+1]
                    if k.type == "token_tree" and text(k).startswith("["): self.attribute(text(k)[1:-1].strip(), into)
            todo.extend(kids)
        return names

    def attribute(self, s, into):
        s = re.sub(r'("(?:\\.|[^"\\])*")|//[^\n]*|/\*.*?\*/', lambda m: m[1] or "", s, flags=re.S)
        s = re.sub(r"^unsafe\s*\((.*)\)$", r"\1", s, flags=re.S)
        path = re.sub(r"\s", "", re.match(r"[\w:$#\s]*", s)[0])
        rest = s[len(re.match(r"[\w:$#\s]*", s)[0]):].strip()
        if path in ("derive", "cfg_attr"):
            depth, part, parts = 0, "", []
            for ch in rest[1:-1]:
                depth += ch in "([{"; depth -= ch in ")]}"
                if ch == "," and depth == 0: parts.append(part); part = ""
                else: part += ch
            parts = [p for p in (p.strip() for p in parts + [part]) if p]
            if path == "derive": into.derives += [re.sub(r"\s|//.*", "", p) for p in parts]
            else:
                for p in parts[1:]: self.attribute(p, into)
        elif path: into.attrs.append(path)

    def use(self, before, n):
        t = n.type
        if t == "use_as_clause":
            self.uses.append((before + text(n.child_by_field_name("path")), text(n.child_by_field_name("alias"))))
        elif t == "use_wildcard":
            inner = [c for c in n.children if c.type not in ("::", "*")]
            self.globs.append((before + (text(inner[0]) if inner else "")).rstrip(":"))
        elif t == "scoped_use_list":
            p = n.child_by_field_name("path")
            self.use(before + (text(p) + "::" if p is not None else ""), n.child_by_field_name("list"))
        elif t == "use_list":
            for c in n.named_children:
                if "comment" not in c.type: self.use(before, c)
        else:
            path = before + text(n)
            if path.endswith("::self"): path = path[:-6]
            self.uses.append((path, last(path)))

class Body:
    def __init__(self): self.calls, self.derives, self.attrs, self.names = [], [], [], set()

def survey(top):
    listed = subprocess.run(["git", "-C", top, "ls-files", "-z"], capture_output=True, check=True).stdout.decode().split("\0")
    files = [File(p, open(os.path.join(top, p), "rb").read()) for p in listed if p.endswith(".rs")]
    crates = set()
    for p in listed:
        if p.endswith("Cargo.toml"):
            crates |= {m.replace("-", "_") for m in re.findall(r'(?m)^name\s*=\s*"([^"]+)"', open(os.path.join(top, p)).read())}
    defs = collections.defaultdict(list)
    for f in files:
        for k, v in f.defs.items(): defs[k] += v
    proc = {p for f in files for p in f.proc}
    inside = lambda f, r: r in HERE or r in crates or r not in SYSROOT and any(r == n for n in f.names)
    elsewhere = collections.defaultdict(set)                    # name -> roots it is imported from, anywhere
    for f in files:
        for path, name in f.uses:
            if root(path) not in SYSROOT: elsewhere[name].add(root(path))
    outer_glob = lambda f: [g for g in f.globs if not inside(f, root(g)) and root(g) not in SYSROOT and "::" + g != g and g]
    reexported_glob = any(outer_glob(f) for f in files)

    def kind(f, path, what):
        path = path.lstrip(":"); name, r = plain(last(path)), root(path)
        std = {"call": STD, "derive": DERIVES, "attr": ATTRIBUTES}[what]
        if what == "attr" and r in TOOLS: return "std"
        if path != name:
            if r in SYSROOT: return "std"
            if name in proc and (r in HERE or r in crates): return "procedural, in the repository"
            if r in HERE or r in crates: return "macro_rules, in the repository" if name in defs and what == "call" else "unknown"
            return "another crate"
        mine = [p for p, n in f.uses if n == name]
        if what == "call" and name in defs: return "macro_rules, in the repository"
        if any(root(p) not in SYSROOT for p in mine):
            r = next(root(p) for p in mine if root(p) not in SYSROOT)
            if name in proc or any(last(p) in proc for p in mine) and (r in HERE or r in crates): return "procedural, in the repository"
            return "unknown" if inside(f, r) else "another crate"
        if any(root(p) in SYSROOT for p in mine) and name in std | STD_BY_PATH: return "std"
        if name in std:
            # An external `use x::*`, here or behind a glob of this repository, may bring another one of that name.
            return "std"
        if name in proc: return "procedural, in the repository"
        if name in elsewhere: return "another crate" if any(not inside(f, r) for r in elsewhere[name]) else "unknown"
        if what == "attr" and (any(kind(f, d, "derive") == "another crate" for d in f.derives) or any(kind(f, c, "call") == "another crate" for c in f.calls)):
            return "helper of another crate's macro"
        return "unknown"

    good = {}                                                   # macro_rules that can be read to the end
    def readable(f, name, seen=()):
        if name in seen: return True
        if name not in good:
            good[name] = all(fine(f, b, seen + (name,)) for b in defs[name])
        return good[name]
    def fine(f, b, seen=()): return not blockers(f, b, seen)
    def blockers(f, b, seen=()):
        out = []
        for what, all_ in (("call", b.calls), ("derive", b.derives), ("attr", b.attrs)):
            for p in all_:
                k = kind(f, p, what); name = plain(last(p))
                if k == "std" and not (what == "call" and name in INSERTS_CODE): continue
                if k == "macro_rules, in the repository" and readable(f, name, seen): continue
                out.append((what, p, k))
        return out

    counts = {w: collections.Counter() for w in ("call", "derive", "attr")}
    shown = {w: collections.defaultdict(collections.Counter) for w in counts}
    bad = {}
    for f in files:
        for what, all_ in (("call", f.calls), ("derive", f.derives), ("attr", f.attrs)):
            for p in all_:
                k = kind(f, p, what); counts[what][k] += 1; shown[what][k][p] += 1
        b = blockers(f, f)
        if f.macro_use_crates: b.append(("macro_use", f.macro_use_crates[0], "another crate"))
        if b: bad[f.path] = b
    dirs = collections.defaultdict(list)
    for f in files:
        d = f.path
        while d: d = os.path.dirname(d); dirs[d or "."].append(f)
    whole = [d for d, fs in dirs.items() if not any(f.path in bad for f in fs)]
    # Which names can be ruled out in an answer about one file that is not blocked.
    bodies = set().union(*(b.names for v in defs.values() for b in v)) if defs else set()
    total = clear = 0
    for f in files:
        if f.path in bad: continue
        reach, todo = set(), [plain(last(c)) for c in f.calls]
        while todo:
            n = todo.pop()
            if n in reach or n not in defs: continue
            reach.add(n); todo += [plain(last(c)) for b in defs[n] for c in b.calls]
        hidden = {"write_fmt"} | set(f.args).union(DERIVED_NAMES if f.derives else (), *(b.names for n in reach for b in defs[n]))
        total += len(set(f.names)); clear += len(set(f.names) - hidden)
    first = collections.Counter(k for b in bad.values() for k in {(w, k) for w, _, k in b})
    is_test = lambda p: bool(re.search(r"(^|/)(tests?|benches|examples|fuzz|stress-test|tests-\w+)(/|$)|(^|/)tests?\.rs$|build\.rs$", p))
    return dict(files=len(files), macro_rules=sum(map(len, defs.values())), macro_rules_readable=sum(len(v) for k, v in defs.items() if readable(files[0], k)),
        proc_macros=sorted(proc), counts=counts, files_blocked=len(bad), source_files=sum(not is_test(f.path) for f in files),
        source_files_free=sum(not is_test(f.path) and f.path not in bad for f in files),
        files_with_external_glob=sum(bool(outer_glob(f)) for f in files), directories=len(dirs), directories_free=len(whole),
        free_dirs=sorted(((len(dirs[d]), d) for d in whole), reverse=True)[:12], names_in_free_files=total, names_ruled_out=clear,
        blocked_by=[(f"{w}: {k}", n) for (w, k), n in first.most_common()],
        top={f"{w}: {k}": c.most_common(14) for w in shown for k, c in shown[w].items() if k != "std"},
        rows_macro_per_file=sum(len(set(f.calls)) + len(set(f.derives)) + len(set(f.attrs)) for f in files),
        rows_not_standard=sum(len({(w, p) for w, a in (("call", f.calls), ("derive", f.derives), ("attr", f.attrs)) for p in a if kind(f, p, w) != "std"}) for f in files),
        rows_names_in_arguments=sum(len(f.args) for f in files) + sum(len(b.names) for v in defs.values() for b in v),
        free_source=sorted(f.path for f in files if f.path not in bad and not is_test(f.path))), files, bad

if __name__ == "__main__":
    for top in sys.argv[1:]:
        r, _, bad = survey(top); print("=====", os.path.basename(top))
        for k, v in r.items(): print(f"{k}: {json.dumps(v) if not isinstance(v, dict) else ''}"); [print("    ", a, json.dumps(b)) for a, b in v.items()] if isinstance(v, dict) else None
