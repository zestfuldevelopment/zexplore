#!/bin/sh
# How each producer behaves on damaged or incomplete synthetic input, offline in
# containers. Usage: failures.sh <work-dir>. Prints one TSV line per case:
# producer, case, exit status, index bytes, documents, definitions.
set -u
here=$(cd "$(dirname "$0")/.." && pwd) work=$(mkdir -p "$1" && cd "$1" && pwd)
(cd "$here" && cargo build -j 6 --release --locked -q) || exit 1
. "$here/probes/sources.sh"

damage() { # <lang> <case> <dir>
  case $2-$1 in
    baseline-*) ;;
    syntax-error-rust) put "$3/src/a.rs" 'pub fn callee() {}\npub fn broken( {\n' ;;
    syntax-error-typescript) put "$3/src/a.ts" 'export function callee() {}\nexport function broken( {\n' ;;
    syntax-error-python) put "$3/a.py" 'def callee():\n    pass\n\ndef broken(:\n' ;;
    missing-dependency-rust) printf '[dependencies]\nserde = "1"\n' >> "$3/Cargo.toml" ;;
    missing-dependency-typescript) put "$3/src/b.ts" 'import pad from "left-pad";\nexport const x = pad("a", 3);\n' ;;
    missing-dependency-python) put "$3/b.py" 'import requests\n\nrequests.get("x")\n' ;;
    no-manifest-rust) rm "$3/Cargo.toml" ;;
    no-manifest-typescript) rm "$3/package.json" "$3/tsconfig.json" ;;
    no-manifest-python) ;;
    empty-*) rm -r "$3" && mkdir "$3" ;;
  esac
}

printf 'producer\tcase\texit\tindex_bytes\tdocuments\tdefinitions\n'
for lang in rust typescript python; do
  for case in baseline syntax-error missing-dependency no-manifest empty; do
    [ "$lang-$case" = python-no-manifest ] && continue # the baseline has none
    src=$work/$lang-$case/src-tree out=$work/$lang-$case/out
    mkdir -p "$src"
    sources $lang "$src"
    damage $lang $case "$src"
    "$here/producers/index.sh" $lang "$src" "$out" >/dev/null 2>&1
    status=$?
    bytes=- docs=- defs=-
    if [ -f "$out/index.scip" ]; then
      bytes=$(wc -c < "$out/index.scip" | tr -d ' ')
      info=$("$here/target/release/zx-parser-spike" scip-info "$out/index.scip" "$src" 2>/dev/null)
      docs=$(printf '%s' "$info" | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["documents"])')
      defs=$(printf '%s' "$info" | python3 -I -c 'import json,sys; print(json.load(sys.stdin)["definitions"])')
    fi
    printf '%s\t%s\t%s\t%s\t%s\t%s\n' $lang $case "$status" "$bytes" "$docs" "$defs"
  done
done
