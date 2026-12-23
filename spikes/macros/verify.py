import sys,re,os; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
import macros
P=re.compile(r'pin_project|\btracing\w*::|\b(trace|debug|info|warn|error|span|info_span)!|tokio::(test|main)\b|\bserde|Serialize|thiserror|\bclap|json!|bail!|ensure!|criterion_|quote!|proptest|select!|lazy_static|include!|wasm_bindgen')
for top in sys.argv[1:]:
    r,files,bad=macros.survey(top); hits={}
    for f in files:
        if f.path in bad: continue
        src=open(os.path.join(top,f.path),encoding="utf-8").read()
        h=[(n,l.strip()[:90]) for n,l in enumerate(src.split("\n"),1) if P.search(re.sub(r'"(?:\\.|[^"\\])*"','""',l.split("//")[0]))]
        if h: hits[f.path]=h
    print("==",os.path.basename(top),"free",len(files)-len(bad),"with a suspicious line",len(hits))
    for p,h in list(hits.items())[:14]: print("  ",p,h[:2])
    print("  odd:",[(f.path,a) for f in files for a in f.attrs if a in("unix","all","any") or a.startswith("which")][:12], "files blocked only by them:",[p for p,b in bad.items() if all(w=="attr" and (x in("unix","all","any") or x.startswith("which")) for w,x,_ in b)])
