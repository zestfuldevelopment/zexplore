#!/bin/sh
# What the hardened rust-analyzer mode gives up: calls to items that exist only
# through a proc macro or a build-script cfg, next to a macro_rules control.
# Generates a synthetic crate in <work-dir> and scores both modes. Needs the
# zexp13-ra image and a release build of the spike.
set -eu
here=$(cd "$(dirname "$0")/.." && pwd) work=$(mkdir -p "$1" && cd "$1" && pwd)
src=$work/crate
mkdir -p "$src/src" "$src/mac/src"
cat > "$src/Cargo.toml" <<'T'
[package]
name = "gen"
version = "0.0.0"
edition = "2021"
[dependencies]
mac = { path = "mac" }
[workspace]
members = ["mac"]
T
cat > "$src/build.rs" <<'T'
fn main() {
    println!("cargo::rustc-check-cfg=cfg(gated)");
    println!("cargo::rustc-cfg=gated");
}
T
cat > "$src/mac/Cargo.toml" <<'T'
[package]
name = "mac"
version = "0.0.0"
edition = "2021"
[lib]
proc-macro = true
T
cat > "$src/mac/src/lib.rs" <<'T'
use proc_macro::{TokenStream, TokenTree, Group, Delimiter, Ident, Span};
#[proc_macro]
pub fn make(input: TokenStream) -> TokenStream {
    let name = input.into_iter().next().unwrap();
    let kw = |s| TokenTree::Ident(Ident::new(s, Span::call_site()));
    [kw("pub"), kw("fn"), name,
     TokenTree::Group(Group::new(Delimiter::Parenthesis, TokenStream::new())),
     TokenTree::Group(Group::new(Delimiter::Brace, TokenStream::new()))].into_iter().collect()
}
T
cat > "$src/src/lib.rs" <<'T'
mac::make!(from_proc);
#[cfg(gated)]
pub fn from_cfg() {}
macro_rules! rules { ($n:ident) => { pub fn $n() {} }; }
rules!(from_rules);
pub fn caller() {
    from_proc();
    from_cfg();
    from_rules();
}
T
python3 -I - "$work/labels.json" <<'T'
import json, sys
def at(line, column): return {"file": "src/lib.rs", "line": line, "column": column}
def symbol(name, line, column): return {"id": "src/lib.rs#" + name, "kind": "function", **at(line, column)}
def call(n, name, line): return {"id": f"e{n}", "kind": "calls", "from": "src/lib.rs#caller", "site": at(line, 5),
    "resolution": "exact", "to": "src/lib.rs#" + name, "requires": "syntax" if name == "from_cfg" else "expansion"}
json.dump({"corpus": "generated-code", "labelling": "selected",
    "symbols": [symbol("from_proc", 1, 12), symbol("from_cfg", 3, 8), symbol("from_rules", 5, 8), symbol("caller", 6, 8)],
    "edges": [call(1, "from_proc", 7), call(2, "from_cfg", 8), call(3, "from_rules", 9)],
    "text_matches": []}, open(sys.argv[1], "w"), indent=1)
T
for mode in rust rust-hardened; do
  "$here/producers/index.sh" $mode "$src" "$work/$mode"
  "$here/target/release/zx-parser-spike" score "$work/labels.json" "$src" "$work/$mode/index.scip" > "$work/$mode.json"
  printf '%s\t' $mode
  python3 -I -c 'import json,sys
r=json.load(open(sys.argv[1]))
def result(tool):
    c=r[tool]["edges"]["calls"]
    missed=[{"e1":"from_proc","e2":"from_cfg","e3":"from_rules"}[m["edge"]] for m in c["misses"]]
    return " ".join([tool, "resolved", str(c["true_positive"]), "of", str(c["expected"]), "missed", ",".join(missed) or "-"])
print("; ".join(map(result,("tree_sitter_scoped","scip_with_syntax_call_sites"))))' "$work/$mode.json"
done
