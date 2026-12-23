"""Names that a standard macro uses without $crate and without getting them from its caller."""
import sys,os,re,glob; sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
import macros
L=sys.argv[1]; paths=[p for d in("core/src","alloc/src","std/src") for p in glob.glob(f"{L}/{d}/**/*.rs",recursive=True) if "/tests" not in p]
found={}
for p in paths:
    top=macros.parser.parse(open(p,"rb").read()).root_node; todo=[top]
    while todo:
        n=todo.pop(); todo.extend(n.children)
        if n.type!="macro_definition": continue
        name=macros.text(n.child_by_field_name("name"))
        if name not in macros.STD|{"addr_of","addr_of_mut","pin","ready","join","offset_of"}: continue
        out=set()
        for rule in n.children:
            if rule.type!="macro_rule": continue
            body=rule.child_by_field_name("right"); st=[(body,)]
            def walk(t):
                k=t.children
                for i,c in enumerate(k):
                    if c.type in("identifier","type_identifier","field_identifier"):
                        j=i; 
                        while j>=2 and k[j-1].type=="::": j-=2
                        rooted=macros.text(k[j]) in("$crate","std","core","alloc") 
                        prev=k[i-1] if i else None
                        if not rooted: out.add(("." if prev is not None and prev.type=="." else "")+macros.text(c))
                    walk(c)
            if body is not None: walk(body)
        found.setdefault(name,set()).update(out)
missing=sorted(macros.STD-set(found)); print("no macro_rules body found:",missing)
for k,v in sorted(found.items()): print(k,sorted(v))
