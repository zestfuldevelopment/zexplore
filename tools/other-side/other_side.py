"""Lists every place that writes the name of a `complete` answer and is not in the answer.

Throwaway, for ZEXP-100 and ZEXP-102. Not for main. TypeScript only.

It shares nothing with the parser or the resolver: it searches the text and tells comments, strings
and code apart by itself. The records of the index are only shown beside a place.
"""
import argparse, collections, json, random, re, subprocess


def lex(t):
    """For each byte: c comment, s string, r regex, . code. By a small scanner of its own, not the parser's."""
    out=bytearray(b"."*len(t)); i=0; n=len(t); stack=[]
    prev=b""
    while i<n:
        ch=t[i:i+1]; two=t[i:i+2]
        if two==b"//" or i==0 and two==b"#!":
            j=t.find(b"\n",i); j=n if j<0 else j; out[i:j]=b"c"*(j-i); i=j; continue
        if two==b"/*":
            j=t.find(b"*/",i); j=n if j<0 else j+2; out[i:j]=b"c"*(j-i); i=j; continue
        if ch in(b"'",b'"'):
            j=i+1
            while j<n and t[j:j+1]!=ch and t[j:j+1]!=b"\n": j+=2 if t[j:j+1]==b"\\" else 1
            out[i:j+1]=b"s"*(min(j+1,n)-i); i=j+1; prev=b"s"; continue
        if ch==b"/" and prev in(b"",b"(",b",",b"=",b":",b"[",b"!",b"&",b"|",b"?",b"{",b"}",b";",b"n"):
            j=i+1; cls=False
            while j<n and t[j:j+1]!=b"\n" and (cls or t[j:j+1]!=b"/"):
                if t[j:j+1]==b"\\": j+=1
                elif t[j:j+1]==b"[": cls=True
                elif t[j:j+1]==b"]": cls=False
                j+=1
            out[i:j+1]=b"r"*(min(j+1,n)-i); i=j+1; prev=b"r"; continue
        if ch==b"`" or (ch==b"}" and stack and stack[-1]==0):
            if ch==b"}": stack.pop()
            out[i:i+1]=b"s"; j=i+1
            while j<n and t[j:j+1]!=b"`" and t[j:j+2]!=b"${": j+=2 if t[j:j+1]==b"\\" else 1
            out[i:j]=b"s"*(j-i)
            if t[j:j+2]==b"${": stack.append(0); i=j+2; prev=b"{"
            else: out[j:j+1]=b"s"; i=j+1; prev=b"s"
            continue
        if stack and ch==b"{": stack[-1]+=1
        if stack and ch==b"}": stack[-1]-=1
        if not ch.isspace():
            prev=ch
            m=re.match(rb"(return|typeof|case|in|of)\b",t[i:i+8])
            if m and (i==0 or not re.match(rb"[\w$]",t[i-1:i])): i+=len(m[0]); prev=b"n"; continue
        i+=1
    return bytes(out)


def new_name(bef, aft):
    """How the code around a name gives it another one, or None."""
    new=None
    if re.match(rb"as\s+[\w$]+",aft) and re.search(rb"[{,]$|type$",bef): new="as"
    elif re.search(rb"export\s*=$",bef): new="export ="
    elif re.search(rb"export\s+default$",bef): new="export default"
    elif re.search(rb"import\s+[\w$]+\s*=\s*([\w$.]+\.)?$",bef): new="import x ="
    elif re.search(rb"(?<![=!<>])=\s*([\w$.]+\.)?$",bef) and re.match(rb"[;,)\n}]|$",aft): new="assigned"
    elif re.search(rb"[\w$]\s*:\s*([\w$.]+\.)?$",bef) and re.match(rb"[,}]",aft): new="value of a key"
    elif re.match(rb":\s*[\w$]+\s*[,}=]",aft) and re.search(rb"[{,]$",bef): new="pattern or key"
    return new


def self_test():
    for text, wanted in [
        ("import { go as run } from './a'", "as"),
        ("export { go as default }", "as"),
        ("export = go;", "export ="),
        ("export default go;", "export default"),
        ("import x = t.go;", "import x ="),
        ("const y = go;", "assigned"),
        ("y = m.go;", "assigned"),
        ("const o = { k: go };", "value of a key"),
        ("const { go: p } = m", "pattern or key"),
        ("foo(go);", None),
        ("if (a == go) {}", None),
    ]:
        text = text.encode()
        m = re.search(rb"(?<![\w$])go(?![\w$])", text)
        found = new_name(text[: m.start()].rstrip(), text[m.end() :].lstrip())
        assert found == wanted, (text, found)
    kinds = lex(b"a /* go */ 'go' `go ${go}` // go")
    assert [chr(kinds[m.start()]) for m in re.finditer(rb"go", b"a /* go */ 'go' `go ${go}` // go")] == list("css.c")


def main():
    p = argparse.ArgumentParser()
    p.add_argument("repo")
    p.add_argument("answers", help="written by the example `complete`")
    p.add_argument("edges", help="written by the example `edges`")
    p.add_argument("--scope", help="the paths asked about, with commas. Leave out for all")
    p.add_argument("--take", type=int, help="take so many complete answers by seed")
    p.add_argument("--sample", type=int, default=20, help="places to print for each group")
    p.add_argument("--seed", default="zexp-100-other-side-1")
    a = p.parse_args()
    self_test()
    scope = a.scope.split(",") if a.scope else [""]
    inside = lambda path: any(not s or path == s or path.startswith(s.rstrip("/") + "/") for s in scope)
    paths = subprocess.run(["git", "-C", a.repo, "ls-files", "-z"], capture_output=True, check=True)
    paths = [f for f in paths.stdout.decode().split("\0") if re.search(r"\.[cm]?tsx?$", f)]
    files = {f: open(f"{a.repo}/{f}", "rb").read() for f in paths}
    kinds = {f: lex(t) for f, t in files.items()}
    records = collections.defaultdict(list)
    for line in open(a.edges):
        at, kind, evidence, to = line.rsplit(" ", 3)
        records[at].append(f"{kind} {to}")
    answers = sorted((x for x in map(json.loads, open(a.answers)) if x["complete"]), key=lambda x: x["name"])
    rnd = random.Random(a.seed)
    if a.take is not None and a.take < len(answers):
        answers = sorted(rnd.sample(answers, a.take), key=lambda x: x["name"])
    groups, names, total, used = collections.defaultdict(list), [], 0, 0
    for y in answers:
        name, subject = y["name"], y["answer"]["subjects"][0]
        place = lambda c, at: f"{c['path']}:{at['line']}:{at['column']}"
        known = {place(x["citation"], x["at"]) for x in y["answer"]["sites"]}
        known.add(place(subject["citation"], subject["name_at"]))
        symbol = f"{subject['kind']} {subject['qualified_name']}"
        for f, t in files.items():
            for m in re.finditer(rb"(?<![\w$])%s(?![\w$])" % re.escape(name.encode()), t):
                start = t.rfind(b"\n", 0, m.start()) + 1
                end = t.find(b"\n", m.start())
                end = len(t) if end < 0 else end
                at = f"{f}:{t.count(b'\n', 0, start) + 1}:{m.start() - start + 1}"
                text = t[start:end].decode(errors="replace").strip()[:130]
                kind = chr(kinds[f][m.start()])
                if kind == ".":
                    before = t[max(0, m.start() - 200) : m.start()].rstrip()
                    new = new_name(before, t[m.end() : m.end() + 200].lstrip())
                    if new:
                        names.append((new, "inside" if inside(f) else "OUTSIDE", symbol, at, text))
                if not inside(f):
                    continue
                total += 1
                if at in known:
                    used += 1
                    continue
                record = ", ".join(sorted(set(records[at]))) or "none"
                group = {"c": "comment", "s": "string", "r": "regular expression"}
                groups[group.get(kind) or f"code, record: {record}"].append((symbol, at, text))
    others = sum(map(len, groups.values()))
    print(f"{len(answers)} complete answers, {total} places: {used} definition or use, {others} others")
    for group, places in sorted(groups.items(), key=lambda g: -len(g[1])):
        print(f"\n## {group}: {len(places)}")
        for place in rnd.sample(places, min(a.sample, len(places))):
            print("  ", " | ".join(place))
    print(f"\n## New names in the whole repository: {len(names)}")
    for place in names:
        print("  ", " | ".join(place))


main()
